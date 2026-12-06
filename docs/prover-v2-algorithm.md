# 自动证明器 v2：算法计划

> 状态：v2 归结内核已落地在 `crates/subl-frontend/src/prove2.rs`。
> `SUBL_PROVER=resolution` 已通过完整 conformance；默认路径不再在失败后回退到旧引擎。
>
> v2 原生规则现已覆盖：
>
> - 纯命题：NNF / Skolem / CNF / 归结 / 因子分解；
> - 算术：Farkas、`#ring`、`#simp`；
> - 类型：字面量类型、`TypeOf` 事实、子类型；
> - 定义等式：函数定义展开、`match` / `if` / 比较求值；
> - 量词：`∀` 新常量/归纳、`∃` 见证搜索；
> - 结构规则：`∧` / `∨` / `→`；
> - 归纳：Nat 归纳与 ADT 构造子归纳。
>
> 仍通过显式 theory backend 调用旧实现的剩余类别：高阶 companion/filter 后置条件
> （`companion-function-value`）、带 `filter` 谓词的不等式归纳（`prover-container-induction`）。
> 设置 `SUBL_THEORY_BACKEND=none` 可关闭旧实现并运行 v2-only 诊断；当前 conformance
> 还有 2 个用例失败，均属于上述遗留类别。`SUBL_PROVER=legacy` 仍保留用于差分测试。

## 1. 目标

- 用类型化一阶归结内核替换当前 `prove_with_types` 的内部证明搜索。
- 统一以前向链、反向链和归结；前向/反向只是调度，不是三个独立引擎。
- 保留以下能力：
  - 契约前置/后置条件
  - companion 命题
  - `TypeOf`、子类型、ADT
  - 线性算术与 Farkas 证书
  - `#ring` / `#linarith` / `#simp`
  - Nat/ADT 归纳
- 健全、确定性、有资源上限、可生成 proof trace。

## 2. 总体流水线

```text
Prop / Term / TypeTable
        │
        ▼
NNF → Skolem → CNF
        │
        ▼
ClauseSet
  ├── fact clauses
  └── negated-goal clauses (SOS)
        │
        ▼
Resolution kernel
  ├── forward scheduling
  ├── backward scheduling
  ├── factoring
  ├── subsumption
  └── equality / theory rules
        │
        ▼
Empty clause → Proved
Saturation / limit → Failed / Unknown
```

证明统一采用反证：

```text
prove(ctx, goal) = refute(ctx.facts ∪ { ¬goal })
```

## 3. 数据结构

### Term

```text
Term =
  Var(name, sort)
  Const(name, sort)
  App(fn, args, sort)
  Skolem(name, args, sort)
```

第一版可直接复用 `subl_ir::Term`，在其外层维护 sort 约束和 Skolem 元数据。

### Literal / Atom

```text
Atom =
  Pred(name, args)
  Eq(lhs, rhs)
  TypeOf(term, ty)
  Rel(op, lhs, rhs)

Literal = positive Atom | negative Atom
```

`Custom`、`Companion`、`TypeOf` 均编译成原子；证明内核不直接识别 surface 语法。

### Clause

```text
Clause {
  literals: Vec<Literal>,
  span: Span,
  origin: Fact | NegatedGoal | Resolution | Theory | Induction,
}
```

### Substitution

```text
Subst = Map<Var, Term>
unify(t1, t2, subst) -> Option<Subst>
```

要求：类型感知、occurs check、不跨不兼容 sort、结果确定。

### ClauseSet

```text
ClauseSet {
  facts: Vec<Clause>,
  sos: Vec<Clause>,
  active: Vec<Clause>,
  passive: PriorityQueue<Clause>,
  index: PredicateIndex,
  empty: Option<Proof>,
}
```

## 4. 子句化

- `A ↔ B` 展开为双向蕴含；
- `A → B` 展开为 `¬A ∨ B`；
- 否定下推（NNF）；
- `∀` 事实保留变量；`∃` 事实 Skolem 化；
- `∀` 目标取反后变成 `∃`，Skolem 化；
- `∃` 目标取反后变成 `∀`，保留变量；
- 分配律得到 CNF；
- 删除恒真子句；
- 等式、`TypeOf`、算术原子不作为普通谓词展开。

## 5. 主搜索循环

```text
fn prove(ctx, goal):
    if quick_theory_check(ctx, goal): return Proved

    state = ClauseSet(
        facts = cnf(ctx.facts),
        sos = cnf(negate(goal))
    )

    for step in 0..limits.max_steps:
        if state.empty: return Proved

        clause = state.select()
        if clause is None: return Failed(saturated)

        clause = normalize_and_simplify(clause)
        if tautology(clause) or subsumed(clause): continue
        state.activate(clause)

        new = []
        new += forward_inferences(clause, state)
        new += backward_inferences(clause, state)
        new = simplify_with_theories(new)
        new = remove_tautologies_and_subsumed(new)

        state.add(new)

    return Unknown(limit)
```

### 选择策略

1. 来自否定目标的 SOS 子句；
2. 含目标相关谓词的子句；
3. 文字少、项小的子句；
4. ground 子句；
5. 稳定排序。

### 前向链

- unit propagation；
- hyperresolution；
- ground facts 的前向闭包；
- 生成中间引理。

### 反向链

- 对目标侧子句选一个文字；
- 用索引找可归结的事实/定义/companion；
- 生成 resolvent；
- 本质上是 set-of-support 归结，不是独立 SLD 引擎。

## 6. 推理规则

- 二元归结；
- 因子分解；
- 单元归结 / 超归结；
- 等式：先 rewrite/demodulation，再 paramodulation/superposition；
- subsumption；
- tautology 删除；
- unit propagation；
- 重复子句去重。

## 7. 理论层

```text
trait Theory {
    fn simplify_clause(&mut self, clause: &Clause) -> SimplifyResult;
    fn propagate(&mut self, units: &[Literal]) -> Vec<Clause>;
    fn check_ground(&mut self, clause: &Clause) -> TheoryResult;
}
```

### 算术

- 线性算术：`linarith_prove` / `farkas_certificates`；
- `#ring`：`ring_prove`；
- `#simp`：`simp_prove`；
- 只在 ground 或可线性化的子句上判定；
- 成功时返回证书或 theory lemma。

### 等式

- 定向 rewrite / demodulation；
- 函数定义展开；
- 交换律/结合律交给 `#ring`；
- 后续加入 paramodulation。

### 类型

- `TypeOf` 原子；
- 子类型闭包；
- 构造子不相交；
- 类型统一失败时不能归结。

### 归纳

归纳不靠纯归结自动发现，作为专门规则：

```text
induce(Nat, x, P(x)):
  prove P(0)
  assume P(k)
  prove P(k + 1)
```

ADT：

```text
induce(T, x, P(x)):
  for each constructor C:
    assume P on recursive fields
    prove P(C(...))
```

触发条件：目标是 `Forall`，domain 是 Nat 或 ADT，普通归结无进展，或显式 `#peano`。

### Companion

- lowering 已生成 companion facts 和 postcondition implication；
- 简单 companion 桥接由 v2 的归结内核和定义展开处理；
- 高阶 companion、lambda 实参与 `filter`/`map` 后置条件的组合仍在 theory backend；
- 不在内核里硬编码 companion。

## 8. 证明结果

```text
ProofResult =
  Proved(ProofTrace)
  Failed(FailureInfo)
  Unknown(ResourceLimit)
```

`ProofTrace` 记录：初始 facts/negated goal、归结步骤、theory lemma、空子句来源。

`FailureInfo` 记录：饱和子句数、最后目标子句、未匹配谓词、是否超限。

## 9. 与现有 Omega 的接口

```text
prove_with_types(types, facts, goal, self_term, nat_ty) -> bool
```

内部改为 `ProverV2::new(...).prove(goal)`。

策略入口：

```text
#simp     → theory::simp
#ring     → theory::ring
#linarith → theory::linarith
#auto     → default resolution
#peano    → induction + resolution
```

迁移期保留旧引擎供差分测试：

```text
SUBL_PROVER=resolution        v2 入口；未迁移的 theory 目标使用显式兼容后端
SUBL_PROVER=legacy            旧引擎
SUBL_THEORY_BACKEND=none      v2-only 诊断；禁止任何旧引擎调用
```

`SUBL_THEORY_BACKEND=none` 是迁移验收开关：只有它通过完整 conformance 后，
才能删除旧实现和 `SUBL_PROVER=legacy`。

## 10. 迁移阶段

- Phase 0：事实与上下文审计，修复局部 `var` term identity。
- Phase 1：Clause kernel（Term/Literal/Clause/Subst/Unifier/CNF）。
- Phase 2：一阶量词、set-of-support、proof trace。
- Phase 3：等式、算术理论。
- Phase 4：归纳、companion、契约。
- Phase 5：差分测试、切换默认、删除旧实现。

当前进度：

- Phase 1–3 完成；
- Phase 4 已迁入 Nat/ADT 归纳、`append`/`reverseOnto` 归纳、简单 companion、
  `match`/`filter` 定义展开与分支情形分析；
- 剩余：`filter` 谓词不等式归纳 1 例、高阶 companion/filter 后置条件 1 例；
- Phase 5 的开关已就位（`SUBL_THEORY_BACKEND=none`），但在剩余 2 例清零前不删除旧实现。
- 性能保护：定义展开按目标可达的函数头过滤规则，并限制归一化步数与项大小，
  避免递归函数失败用例的展开爆炸。

## 11. 验收标准

- 所有 conformance、examples、workspace tests 通过；
- `SUBL_THEORY_BACKEND=none` 下 conformance 通过（当前剩余 2 例，见第 10 节）；
- 不产生假阳性；
- `E-CANNOT-PROVE` 定位正确；
- 策略失败可解释；
- 算术、归纳、companion 不回退；
- 资源上限下可终止；
- 同一输入重复运行结果一致；
- 删除旧引擎前差分测试无未解释差异。