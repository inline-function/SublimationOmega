# 语言通往证明器的道路

> 状态：术语和 Proof IR 目标已定稿；当前已修复局部 `var` facts 的项标识问题，并在 v2
> 中为 Skolem 项生成类型事实。完整的 `Fact/Obligation/Companion` 显式 IR 仍是后续
> 重构目标；当前 lowering 仍以带作用域的 facts 向量承载这些信息。

## 1. 分工

```text
计划二（本文）：源码/HIR → 自然命题 → 内联替换 → 伴生桥 → ProofTask
计划一：ProofTask → 子句化 → 前向/反向/归结 → ProofOutcome
```

核心不变量：

1. 每个 fact 有来源、作用域、span。
2. 每个 obligation 有唯一 ID、目标、假设集、span、kind。
3. `$`、`$n`、`self` 在进入证明器前全部完成替换。
4. 伴生命题不进入证明器内核；它只是普通谓词和蕴含。
5. 证明器只看到 `Prop`/`Term`，不看到 surface 语法。
6. 局部变量、shadowing、alpha-renaming 不改变证明上下文中的项标识。

## 2. Proof IR

### Fact

```text
Fact {
  id: FactId,
  prop: Prop,
  origin: FactOrigin,
  scope: ScopeId,
  span: Span,
}
```

`FactOrigin`：

```text
NaturalBinding      // var name = 0 生成 name = 0
NaturalType         // name : Nat, 0 : Nat
NaturalEquality     // f(args) = body
NaturalNarrowing    // is / when 分支
Companion           // f<args>
Axiom
Precondition
Postcondition
Theorem
StructConstraint
```

### Obligation

```text
Obligation {
  id: ObligationId,
  goal: Prop,
  assumptions: Vec<FactId>,
  kind: ObligationKind,
  scope: ScopeId,
  span: Span,
  strategy: Option<Strategy>,
}
```

`ObligationKind`：

```text
FunctionPrecondition
FunctionPostcondition
CallPrecondition
StructConstraint
TraitMemberPre
TraitMemberPost
Theorem
ProofStep
Strategy
Witness
FunctionValueContract
```

### Companion

```text
Companion {
  id: CompanionId,
  callee: CompanionKey,
  args: Vec<Term>,
  postconditions: Vec<Prop>,
  bridges: Vec<Prop>,
  origin: CompanionOrigin,
  span: Span,
}
```

`CompanionOrigin`：

```text
DeclaredFunction
Lambda
Parameter
Field
Alias
Return
TraitMember
```

### ProofTask

```text
ProofTask {
  context: ProofContext,
  goal: Prop,
  kind: ObligationKind,
  span: Span,
}
```

`ProofContext`：

```text
ProofContext {
  facts: Vec<Fact>,
  definitions: DefinitionTable,
  companions: CompanionTable,
  types: TypeTable,
  self_term: Option<Term>,
  scope: ScopeId,
}
```

## 3. 自然命题

自然命题是编译器根据表达式和绑定自动生成的事实，不是用户写的逻辑公式。

例如：

```subl
var name = 0
```

生成：

```text
name = 0
name : Nat
0 : Nat
```

生成规则：

| 源码/HIR | 自然命题 |
|---|---|
| `var x = e` | `x = e` |
| `var x = e` | `x : T` |
| 任意表达式 `e : T` | `e : T` |
| 函数定义 | `f(args) = body` |
| 函数调用 `f(a)` | `f<a>` |
| 函数调用 `f(a)` | `f<a> → post[a,$:=f(a)]` |
| `is C(a)` 分支 | `a : fieldType`、构造子事实 |
| `if (x is T)` | 分支内 `x : T` |
| struct 约束 | 构造时 obligation，成功后 fact |
| `axiom P` | `P`，来源 TrustedAxiom |
| `∴ P` | obligation；成功后 fact |
| `∵ P,Q ∴ R` | obligation；成功后 fact |
| `#strategy[P]` | strategy obligation；成功后 fact |
| `∃x = t . P` | witness obligation；成功后 existential fact |

自然命题需要 HIR term interning、作用域和去重，避免递归展开定义导致无限增长。

## 4. 伴生命题

伴生命题是特殊的自然命题，名字和函数同名。

```subl
fun f(): Nat<$ = 0> = 0
```

调用 `f()` 后：

```text
f<>                     // 伴生命题
f<> → f() = 0           // 伴生桥
f() = 0                 // modus ponens
```

带参数：

```subl
fun f(n: Nat): <$1 = 1> { ... }
```

调用 `f(a)` 后：

```text
f<a> → a = 1
```

伴生桥在调用点生成，并通过调用的实际参数、接收者和结果项实例化。

### 命名

```text
CompanionKey =
  Declared(DefId, arity)
  Lambda(CallSiteId, parameter_type, index)
  Local(ScopeId, name)
```

声明函数使用稳定 DefId；lambda 使用调用点生成的 `$method` 名称并加唯一后缀。

## 5. 内联标识

三个内联标识：

- `$`：函数返回值
- `$n`：第 n 个参数
- `self`：接收者

它们不是普通局部变量，而是调用点替换占位符。

### InlineCtx

```text
InlineCtx {
  result: Option<Term>,       // $
  params: Vec<Term>,          // $1, $2, ...
  receiver: Option<Term>,     // self
}
```

- 函数定义内部：`result` 是结果占位符，`params` 是形参变量。
- 调用点：`result` 是调用表达式本身，`params` 是实际参数，
  `receiver` 是实际接收者。

### 替换规则

```text
inline_prop(prop, ctx):
  $    → ctx.result
  $n   → ctx.params[n-1]
  self → ctx.receiver
```

要求 capture-avoiding；先替换再送 ProofTask；`$0` 非法；`$n` 越界报
`E-PARAM-REF-ARITY`；`self` 只在接收者上下文里使用。

### pre vs post

- `$n` 出现在前置条件：调用点产生 obligation。
- `$n` 出现在后置条件：调用后产生 fact。
- `$` 出现在后置条件：调用后结果等于调用项。
- `self` 在扩展函数中对应实际接收者；`self` 是位置参数 `$1`。

## 6. 契约与伴生的上下文化

### 函数声明

```subl
fun f(args)<Pre>: Ret<Post>
```

生成：

- 函数入口：`Pre` 为 `Fact(Precondition)`；
- 函数出口：`Post` 为 `Obligation(FunctionPostcondition)`；
- 调用点：`Pre[args]` 为 `Obligation(CallPrecondition)`；
- 调用后：`Post[args, result]` 为 `Fact(Postcondition)`。

### 结构体约束

```subl
struct Positive(n: Int)<n > 0>
```

- 构造：`n > 0` 是 `Obligation(StructConstraint)`；
- 构造成功后：`n > 0` 是 fact。

### trait

- 声明保存 pre/post；
- 实现必须证明 trait post；
- 调用使用 trait 声明的 pre/post。

### 函数值

`type Checked = (Nat)<$1 > 0> => Nat<$ > 0>`：

- 赋值检查契约兼容；
- 别名/字段/参数/返回传播契约；
- 调用按函数值类型生成 pre obligation 和 post fact。

## 7. 内联证明指令

| 源码 | 生成 |
|---|---|
| `axiom P` | `Fact(P, TrustedAxiom)` |
| `∴ P` | `Obligation(P, ProofStep)`；成功后 fact |
| `∵ P, Q ∴ R` | `Obligation(R, assumptions={P,Q})` |
| `#strategy[P]` | strategy obligation；成功后 fact |
| `if [P] { ... } else { ... }` | 分支加入 `P` / `¬P`；合并公共结论 |
| `when [P] { ... }` | 分支加入对应前提；合并公共结论 |
| `∃x = t . P` | witness obligation；成功后 existential fact |
| `is C(a, b)` | 分支 narrowing facts |
| `@theorem fun ...` | theorem obligation；成功后注册 |
| `@root` | trusted runtime function，不产生证明 obligation |
| `@list` | 当前未实现，标记 unsupported |

## 8. Obligation Graph

```text
Node = FunctionContract | StructConstraint | Theorem | ProofStep
Edge = call / companion / theorem-use / field-contract
```

调度顺序：

1. 类型/结构体约束；
2. 被调用函数前件；
3. 当前函数后件；
4. 局部 `∴` / `∵` / `#strategy`；
5. 定理注册；
6. trait 成员契约。

递归函数按 SCC 处理；定理只能引用已证明定理。

## 9. 与 Prover v2 的接口

计划二只发出：

```text
ProofTask { context, goal, kind, span }
```

计划一返回：

```text
Proved(trace) | Failed(failure) | Unknown(limit)
```

计划二负责映射为成功、`E-CANNOT-PROVE`、trace 和缓存。

## 10. 诊断与缓存

- `E-CANNOT-PROVE` 使用 obligation span；
- note 显示目标、关键 facts、缺失 companion、局部变量问题、资源上限；
- 缓存 key：模块 hash、函数契约 hash、依赖 hash、类型表 hash；
- LSP 增量只重跑受影响 obligation。

## 11. 可信边界

- `axiom`：用户可信假设；
- `@root`：运行时可信；
- `#strategy`：受信策略，最好返回证书；
- `@theorem`：证明成功后才注册；
- companion bridge：编译器生成，必须 sound；
- `$`/`self` 替换：capture-avoiding。

## 12. 迁移阶段

- L0：NaturalFact 与项标识，修复局部 `var`。
- L1：InlineCtx 与 `$`/`$n`/`self`。
- L2：Companion key、bridge、传播。
- L3：Obligation graph、内联指令。
- L4：接 Prover v2，保留旧证明器 fallback。
- L5：缓存、诊断、LSP 增量。
- L6：删除隐式 facts 副作用和旧特判。

## 13. 验收标准

- 局部 `var` 和函数参数一致；
- 所有 contract/companion/theorem 用例通过；
- `$`、`$n`、`self` 不进入 prover；
- 伴生只以普通谓词+蕴含出现；
- `@theorem` 无循环；
- 每个 obligation 有 span 和来源；
- 新旧证明器差分测试无未解释差异。