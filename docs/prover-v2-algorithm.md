# 自动证明器 v2：算法与实现

> 状态：v2 已在 `crates/subl-frontend/src/prove2.rs` 与
> `crates/subl-frontend/src/prove2/engines.rs` 实现三个独立证明引擎：
> 前向链、后向链、归结，以及 `Auto` 调度器。
> `SUBL_PROVER=forward`、`SUBL_PROVER=backward`、`SUBL_PROVER=resolution`
> 和默认路径均通过完整 conformance；v2 不再调用旧证明器。
>
> v2 原生规则覆盖：
>
> - 纯命题：NNF / Skolem / CNF / 归结 / 因子分解；
> - 前向链：unit propagation、hyperresolution、事实闭包；
> - 后向链：目标栈、Horn 规则匹配、回溯、memo、存在见证；
> - 算术：Farkas、`#ring`、`#simp`；
> - 类型：字面量类型、`TypeOf` 事实、子类型；
> - 定义等式：函数定义展开、`match` / `if` / 比较求值、符号条件分支；
> - 量词：`∀` 新常量/归纳、`∃` 见证搜索；
> - 结构规则：`∧` / `∨` / `→`；
> - 归纳：Nat 归纳、ADT 构造子归纳、不等式归纳假设实例化与项保护；
> - companion：companion 桥接、函数值 lambda 实例化、`filter` 成员关系桥。
>
> `SUBL_PROVER=legacy` 仅作为显式差分测试入口保留；v2 路径已无旧引擎调用。

## 1. 目标

- 用类型化一阶证明器替换当前 `prove_with_types` 的内部证明搜索。
- **前向链、后向链、归结是三个独立实现、独立入口、独立可测试的引擎**；
  算术、类型、定义展开、归纳、companion 是辅助理论与规则层，不是三者中任何一个的替代品。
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
理论快路径：算术 / 类型 / 定义展开 / 量词 / 归纳 / companion
        │  未证明
        ▼
NNF → Skolem → CNF
        │
        ▼
ClauseSet
  ├── fact clauses
  └── negated-goal clauses (SOS)
        │
        ▼
Strategy 调度器
  ├── forward_engine   前向闭包：unit propagation + hyperresolution
  ├── backward_engine  目标栈：Horn 规则匹配 + 回溯 + memo
  └── resolution_engine 目标侧二元归结 + 因子分解
        │
        ▼
Empty clause → Proved
Saturation / limit → Failed / Unknown
```

证明统一采用反证：

```text
prove(ctx, goal) = refute(ctx.facts ∪ { ¬goal })
```

`Auto` 的固定顺序是：理论快路径 → 前向链 → 后向链 → 归结。
前三个引擎只返回 `proved = true` 时才终止；因此组合调度不会削弱正确性。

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
  source: Fact | NegatedGoal | Derived,
}
```

`span` 保留在 `Literal::atom.span` 上。`Clause::new` 会去重文字并删除恒真子句。

### Substitution

```text
Subst = Map<Var, Term>
unify(t1, t2, subst) -> bool
```

要求：类型感知、occurs check、不跨不兼容 sort、结果确定。

### 引擎状态

三个引擎不共享一个万能 `ClauseSet`，而是各自维护最小状态：

```text
forward_engine:    closure, units, seen, worklist
backward_engine:   rules, structured_rules, unit_facts, negative_units, memo, in_progress
resolution_engine: active, queue, seen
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

## 5. 三个引擎

### 5.1 调度层

```text
enum Strategy { Auto, Forward, Backward, Resolution }

Auto:
    theory_pass(facts, goal) || forward_engine(...) || backward_engine(...) || resolution_engine(...)

Forward:    theory_pass || forward_engine
Backward:   theory_pass || backward_engine
Resolution: theory_pass || resolution_engine
```

每个引擎返回 `EngineReport { proved, inferences, steps }`。
`inferences` 是实际发生的推理次数，`steps` 是消耗的预算步数；
测试直接断言这两个值，而不是只看最终布尔结果。

### 5.2 前向链：`engines::forward_engine`

实现位置：`crates/subl-frontend/src/prove2/engines.rs:forward_engine`。

```text
closure = dedup(fact clauses)
units   = closure 中的单文字子句
worklist = closure 全部下标

while worklist 非空 and 未超预算:
    current = closure[pop(worklist)]
    for unit in units:
        closure += resolve(current, unit)        # unit propagation
    closure += hyperresolve(current, units)      # 一次消去所有负文字
    新 unit 出现时重放闭包中的旧子句

for goal_clause in negated_goal_clauses:
    hyperresolve(goal_clause, units)             # 目标侧反驳
    resolve(goal_clause, unit)
    resolve(goal_clause, closure clause)
```

关键点：

- unit propagation 和 hyperresolution 都是前向推理，方向是“事实 → 新事实”；
- 目标侧检查只负责判断闭包能否反驳否定目标；
- 新增 unit 会触发重扫，避免“先被扫描的规则错过后到的 unit”；
- 预算耗尽后仍执行一次目标侧检查，因此短证明不会被闭包扫描顺序挡住。

### 5.3 后向链：`engines::backward_engine`

实现位置：`crates/subl-frontend/src/prove2/engines.rs:backward_engine`。

```text
目标栈（递归实现）
  ├── And(a, b)      先证 a，再带着绑定证 b
  ├── Or(a, b)       先试 a，失败回溯到 b
  ├── Implies(a, b)  把 a 加入临时事实集，再证 b（演绎定理）
  ├── Iff(a, b)      两个方向分别证
  ├── Forall(x, P)   用刚性新常量证 P[c/x]（不能把 c 绑定成 0）
  ├── Exists(x, P)   从事实/目标收集见证项，逐一尝试 P[t/x]
  ├── Not(P)         只在有匹配的负单位事实时成功
  └── 原子目标
        ├── 单位事实匹配
        ├── Horn 规则：head 统一后证 body
        ├── 结构化规则：从蕴含式直接提取，支持负前提
        └── 辅助判定：TypeOf / 算术 / ring / simp / Farkas
```

关键点：

- 规则有两个来源：
  - CNF 后恰好一个正文字的子句；
  - 从原始蕴含结构提取的 `head :- body`，因此
    `∀x. (x : Real) → ¬Rational<x> → Irrational<x>`
    会变成 `Irrational(x) :- TypeOf(x, Real), ¬Rational(x)`，而不是被
    CNF 展平成非 Horn 子句后丢弃。
- `Forall` 使用刚性常量而不是可统一变量；否则 `P(0)` 会错误证明 `∀x. P(x)`。
- 对 ground 目标做成功后 memo；`in_progress` 集合阻止 ground 依赖环。
- 所有分支都受 `max_steps` / `max_depth` 限制，失败会回溯而不是抛出。

### 5.4 归结：`engines::resolution_engine`

实现位置：`crates/subl-frontend/src/prove2/engines.rs:resolution_engine`。

```text
active = dedup(fact clauses)
queue  = negated_goal_clauses

for step in 0..max_steps:
    clause = queue.pop()
    for other in active:
        queue += resolve(clause, other)
    queue += factor(clause)
    active += clause
```

这是 set-of-support 归结：每个新子句都至少与目标侧相关。
它负责非 Horn、需要一般归结的用例，也是 `Auto` 的最后兜底。

## 6. 推理规则

已实现：

- 二元归结；
- 因子分解；
- 单元归结 / 超归结；
- 定向 rewrite / demodulation；
- tautology 删除；
- unit propagation；
- 重复子句去重。

未实现：

- paramodulation / superposition；
- 一般 subsumption（当前只做完全相同的子句去重）。

## 7. 理论层

理论层是一组目标/子目标判定函数，不是统一的 `trait Theory`：

```text
arithmetic_prove(facts, goal, self_term)
type_prove(types, facts, goal)
definitional_prove(facts, goal)
quantifier_prove(types, facts, goal, ...)
structural_prove(types, facts, goal, ...)
nat_induction(...) / adt_induction(...)
```

`prove_theory` 按固定顺序调用它们；任一成功即返回 `true`。
这些规则在三个引擎之前运行，也可以在引擎内部作为叶子判定使用。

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
- 本轮未实现 paramodulation/superposition。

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
- 简单 companion 桥接由 v2 的引擎和定义展开处理；
- 高阶 companion、lambda 实参与 `filter`/`map` 后置条件的组合由定义展开与结构化后向规则处理；
- 不在引擎里硬编码 companion 名称。

## 8. 证明结果

对外接口仍是 `bool`，与 `E-CANNOT-PROVE` 保持一致。
每个引擎内部返回：

```text
EngineReport {
  proved: bool,
  inferences: usize,   // 实际推理次数
  steps: usize,        // 消耗的预算步数
}
```

设置 `SUBL_PROOF_TRACE=1` 时，引擎输出：

```text
[forward]    derived ...
[forward]    exhausted closure=... units=... inferences=... steps=...
[backward]   goal=... depth=...
[backward]   proved=... steps=... rules=... memo=...
[resolution] exhausted active=... queue=... inferences=... steps=...
```

尚未实现独立的 `ProofTrace` / `FailureInfo` 数据结构；当前的可观测性来自
`EngineReport` 和上述 trace。这是后续工作，不应在文档里说成已存在。

## 9. 与现有 Omega 的接口

```text
prove_with_types(types, facts, goal, self_term, nat_ty) -> bool
```

内部根据策略调用 `prove_with_strategy`：

```text
Strategy::Auto       理论快路径 → forward → backward → resolution
Strategy::Forward    理论快路径 → forward
Strategy::Backward   理论快路径 → backward
Strategy::Resolution 理论快路径 → resolution
```

源码策略语句：

```text
#simp     → theory::simp
#ring     → theory::ring
#linarith → theory::linarith
#auto     → Strategy::Auto
#peano    → Nat/ADT 归纳 + Strategy::Auto
```

迁移期保留旧引擎供差分测试：

```text
SUBL_PROVER=forward      仅运行前向链引擎
SUBL_PROVER=backward     仅运行后向链引擎
SUBL_PROVER=resolution   仅运行归结引擎
SUBL_PROVER=legacy       仅用于显式差分测试的旧引擎
默认                       Strategy::Auto
```

v2 路径不再回退或委托旧引擎。`SUBL_PROVER=legacy` 保留到差分测试不再需要为止。

## 10. 迁移阶段

- Phase 0：事实与上下文审计，修复局部 `var` term identity。
- Phase 1：Clause kernel（Term/Literal/Clause/Subst/Unifier/CNF）。
- Phase 2：一阶量词、set-of-support、proof trace。
- Phase 3：等式、算术理论。
- Phase 4：归纳、companion、契约。
- Phase 5：差分测试、切换默认、删除旧实现。

当前进度：

- Phase 1–4 完成：命题归结、算术、类型、定义展开、量词、Nat/ADT 归纳、
  不等式归纳假设、companion/函数值/filter 成员桥接；
- 三个引擎完成：`forward_engine`、`backward_engine`、`resolution_engine`
  各自有独立入口、预算、trace 和单元测试；
- 默认 `Strategy::Auto` 组合三者，并按前向 → 后向 → 归结的顺序调度；
- Phase 5：v2 已成为默认路径且无旧引擎调用；`SUBL_PROVER=legacy` 仅保留作差分测试；
- 性能保护：定义展开按目标可达的函数头过滤规则，并限制归一化步数与项大小，
  避免递归函数失败用例的展开爆炸；前向/后向引擎使用更紧的 Auto 预算。

## 11. 验收标准

- 所有 conformance、examples、workspace tests 通过；
- `SUBL_PROVER=forward|backward|resolution` 与默认路径下 conformance 通过；
  v2 无旧引擎调用；
- 三个引擎各有独立单元测试，覆盖成功、失败、预算和健全性边界：
  - 前向：unit 链、全称实例化、无关目标拒绝、紧预算对比；
  - 后向：规则体分解、合取、全称事实、`P(0)` 不得证明 `∀x.P(x)`；
  - 归结：modus ponens、合取/析取目标、无关目标拒绝、推理计数；
- 非 Horn 用例由归结证明，前向/后向不误报，调度器正确回退；
- 不产生假阳性；
- `E-CANNOT-PROVE` 定位正确；
- 策略失败可解释；
- 算术、归纳、companion 不回退；
- 资源上限下可终止；
- 同一输入重复运行结果一致；
- 删除旧引擎前差分测试无未解释差异。