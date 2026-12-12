# 单表达式语法修改计划（Single-Expression Rewrite）

> 状态：**已拍板，待实施**（2026-12-12）
> 目标：删除多语句 `Block(Vec<StmtAst>)` 与语句终止符，统一为单表达式语法；
> 同步收敛证明语句、`∵` 三段式、类型表达式与证明策略面。
> 本文是规范性计划：与 `grammar.ebnf` 冲突时，以本文已拍板条目为准，
> 实施完成后再回写 `grammar.ebnf` / `README.md`。

优先级：本文 > `docs/spec/README.md` > `decisions.md` > 旧文档。

---

## 1. 总原则

1. **一切皆表达式**：`var` 绑定、证明语句、局部函数全部成为表达式节点，
   不再有 `StmtAst` 语句层。事实流只沿「序列脊柱」线程化（见 §5）。
2. **`{}` 只有一个直觉**：表达式位置的 `{` 一律是 lambda / 绑定块 / 证明块
   的花括号表达式（§4），函数体与分支位置的多语句一律用 `do` 糖。
3. **消歧靠一次深度扫描，不靠猜**：花括号种类、命题边界全部由确定性规则判定，
   不保留「先试一种、失败回退」式的隐含猜测（`∵` 两段式的猜测逻辑废除）。
4. **兼容优先迁移**：parser 先把旧块语法 desugar 成新表达式，conformance 全绿
   后再机械改写语料，最后删除旧路径。分阶段验收，不做大爆炸切换。
5. **策略名即能力**：策略的表面命名必须与实际引擎一致（见 §9），
   不允许别名伪装成独立策略。

非目标：不引入 tactic 栈（`intro/apply/exact` 之外的目标树机制）、
不引入 record 字面量、不改 trait/witness 模型、不改 `.sir` 容器格式
（HIR 变更经 schema 指纹自然版本化）。

---

## 2. 决议总表（已拍板）

| # | 决议 | 状态 |
|---|---|---|
| D-S1 | `if` 标准语法 `if (bool) e1 else e2`；`{}` 一律 lambda，块语义用 `do {}` 或括号 `(e1)` | 已定 |
| D-S2 | 绑定块 `{ a = 1, b = 2 => a + b }`；必须 `=> body`，多行用 `do` | 已定 |
| D-S3 | Kotlin 式 lambda `{ a, b => a + b }` 与现有显式/隐式 lambda 兼容 | 已定 |
| D-S4 | 局部函数组 `{ n = 0, f(n : Nat) : Nat = n + 1 => f(n) }`，整组 letrec | 已定（消歧见 §4.3） |
| D-S5 | 证明表达式 `{ prop by { … } => body }`（用户原语法，消歧由实现负责，见 §4.2） | 已定 |
| D-S6 | `∵` 强制三段：`∵ 形式 \| 前提… ∴ 结论`；两段式废除、强制迁移 | 已定（§6） |
| D-S7 | 空前提全称式不写 `∵…∴`：`∀ x. p<x>` 由证明器目标驱动自动实例化 | 已定（§6.3） |
| D-S8 | `do` 块保留多行语句，外加为糖；内部语句表统一（`x = e`、`x <- a`、证明语句、裸表达式） | 已定 |
| D-S9 | 存在消去改 `{ ∃x, y . 左段命题 => 目标命题 }`，支持多见证；合取用 `∧` | 已定（§7） |
| D-S10 | 类型层支持联合 `A \| B`（注解/返回/声明 RHS 同一文法） | 已定（§8） |
| D-S11 | 函数类型支持接收者与合同：`T.(A)<B> => C<D>`；不支持泛型函数类型 | 已定（§8） |
| D-S12 | 多接收者逗号形式 `fun A, B, C.f(d : D)`，废弃带括号 `(A,B,C).f`（括号读法恒为元组） | 已定（§8.3） |
| D-S13 | 空类型即 `Null`，不引入 `Unit`；`()` 在类型位置报错并提示 | 已定 |
| D-S14 | 策略：保留 12 个；修 `#omega/#induction/#apply`；新增 4 个（§9） | 已定（`#omega` 真 Presburger） |

待拍板（不阻塞写文档，实施前定死）：

| # | 问题 | 推荐 |
|---|---|---|
| O-1 | 函数类型参数是否恒括（单参也括） | 恒括，与语料现状一致、无歧义 |
| O-2 | 多接收者时体内名：`self = $1`，其余 `$2..`？ | 是：`self` 别名 `$1`，与现单接收者实现一致 |
| O-3 | `by` 是否保留字 | `by` 在花括号头位置是保留字；其他位置的变量名 `by` 报错提示 |
| O-4 | `∵ F \| ∴ C` 空前提三段是否合法 | 合法（形式直接导出结论时显式写）；无形式的普通证明用裸 `∴` |

---

## 3. 语言分层：expr 与序列脊柱

语法上分两个非终结符，事实流的健全性由此结构性成立：

- `expr`：任意位置可出现（实参、操作数、返回位等）。
- `body`（序列脊柱）：`Let`、`LetBind`、`Seq`、`LetRec` 与全部证明表达式
  **只许出现在 `body` 位置**（绑定块/`do`/`by` 的语句位置与各 `Seq` 两端），
  不许出现在普通调用实参中——禁止 `f(axiom p, x)` 这类事实泄漏范围无定义的写法。

事实线程规则（与现 `lower_block` 顺序注入等价，但无「末尾即值」位置约定）：

- `Let(pat = e, body)`：e 在进入时事实集求值；pat 绑定进入 `body`；
  注入自然事实 `x = e`、`x : T` 只对 `body` 可见。
- `Seq(a, b)`：a 的证明语句证成后事实进入 b；a 的值丢弃。
- 证明表达式证成后，其命题进入**后续脊柱**的事实集（`axiom`、`∴`、策略、
  三段链同此），实现上即 HIR 现有 `Axiom/Assert/Prove/Strategy` 节点语义。

## 4. 花括号消歧（核心）

进入 `{` 时自当前 token 起做深度计数扫描（ brace/paren/bracket 三深只在
depth==1 时判定），首个顶层符号决定种类。优先级固定：

| 判定（brace depth=1 的首个顶层记号） | 种类 | 例 |
|---|---|---|
| `∃`（块首 token） | 存在消去块（§7） | `{ ∃x . P => Q }` |
| `by`（命题完整解析停靠后） | 证明块（§7.2） | `{ n ≥ 0 by { … } => … }` |
| `=`（顶层；`==` 等比较 token 不算） | 绑定块 | `{ a = 1, b = 2 => a + b }` |
| `=>` | lambda | `{ a, b => a + b }` |
| 以上皆无 | 隐式 lambda `{ expr }`（现有 Kotlin 隐式 `$` 形式） | `{ $ != 0 }` |
| 立即 `}` | 空 lambda（现有） | `{ }` |

规则细节：

1. `by` 的识别：先按 prop 解析，`parse_prop` 停靠点若为 `by` 且左侧非空命题，
   判证明块。规范语义：`by` 只在命题结束位识别为关键字（O-3）。
2. 绑定块最后一项后必须 `=> body`；`{ a = 1 }` 报专用错误并提示多行用 `do`。
3. 局部函数组（D-S4）是绑定块的扩展项：绑定项中出现签名形
   `ident "(" params ")" [ ":" type ] "=" expr` 判为函数声明项；
   无 `:`/`=` 的 `ident "(" … ")" "=>"` 判为 lambda 参数（与现有
   `{ (a, b) => e }` 解构形式无冲突）。重复绑定名、函数名与变量名撞名
   沿用现有诊断（`E-DEF-NAME-CLASH` 等）。
4. 函数体与 `if` 分支位置：`{` 在这些**位置**的块读法废除。
   `fun f() = { … }` 的 `{` 按上表判定（基本是 lambda）；
   多语句函数体写 `fun f() = do { … }`，分支写
   `if (c) do { … } else do { … }` 或 `if (c) ({ a = 1 => … }) else (e)`。
5. `when` 分支：统一 `-> expr`；废弃 `:>` 块形式（D-002 旧记号随之删除）。

## 5. 新核心表达式（AST 层）

Hir/Ast 目标形态（在现有 `ExprKindAst` 上增删，不新造平行体系）：

- **绑定**：`Let { pattern, bind_io: bool, value, body }`
  （合并现 `VarDeclAst` 的 `bind` 标志；`bind_io` 为 `x <- action`，
  或 parser desugar 成 `Bind`——实施时二选一并记录 ADR）。
- **序列**：`Seq(Box, Box)`，替代 `Block(Vec<StmtAst>)`；
  `do { … }` 解析为 `Seq/Let/LetBind` 链的糖，普通块的
  「裸 IO 丢弃 + `W-UNUSED-IO`」语义在 `Seq` 的 lowering 中保留。
- **局部函数组**：`LetRec { funs: Vec<FunAst>, body }`，替代 `lower_block`
  的整块 hoist 循环（现 lower.rs:9656）；顶层互递归语义不变。
- **证明表达式**（返回 `Null`，细节见 §7）：
  `AxiomProp`、`AssertProp`（`∴`）、`ProveChain`（`∵ | ∴` 三段）、
  `StrategyCall { name, prop, occurrence }`、`ProofIf`（`if [p]`）、
  `ProofWhen`（`when [p]`）、`WitnessExists`（`∃ a = 1 . P`）、
  `ObtainExists`（`{ ∃… => … }`）、`ByBlock`（`prop by { … }`）。
  HIR 层对应节点大多已存在，仅 Witness/Obtain/By 需新增。
- **删除**：`StmtAst`（11 变体整体）、`Block(Vec<StmtAst>)`、
  `parse_statements` / `parse_one_statement` / `eat_separator` 与语句终止诊断、
  `if`/`when` 的 `bracket_statement_ahead` 前瞻猜测、`term_of_natural_block`
  手搭 term 环境（`Let` 的 term 直接是替换）。
- **脚本模式**：`.subs` 顶层语句序列 desugar 成 `main = Seq…`（保留 do 串行）。

公开接口纪律：parser/lower 的公共签名（`lower()` 8 参、`Ast`、`FunAst`、
`StmtAst` 删除）在同一提交内同步全部消费者（**含 LSP**）。
历史上 LSP 因接口漂移无法编译（8 错误），本次以 `cargo build --workspace`
为每阶段门禁，杜绝重演。

## 6. `∵` 三段式

### 6.1 文法

```
proveStmt = "∵" prop "|" [ prop { "," prop } ] "∴" prop ;
```

- 第一段「形式」必须是可匹配的定理 / 公理 / 蕴含式（alpha 等价匹配），
  不再猜测其角色；
- `|` 是唯一分隔符，**只吃一次、只在顶层**；前提用逗号列表（可空，O-4）；
- 第二个 `|` 在前提内部出现 → 专用错误码。
- `|` 在类型层是联合运算符（§8）、在 defset 是集合分隔符，三处同形不同层，
  靠上下文（命题层/类型层）区分，互不冲突（命题解析器不消费 `|`）。
- `∵` 后无 `|` 的写法废除：`∵ p ∴ q` 两段式强制迁移（语料 105 处）。

### 6.2 迁移映射

| 旧形态 | 新形态 |
|---|---|
| `∵ ∀…, p1, p2 ∴ q`（真三段，2 处） | `∵ ∀… \| p1, p2 ∴ q` |
| `∵ p ∴ q`（p 为全称/定理形式） | 删除 `∵` 行，仅 `∴ q`（证明器自动实例化） |
| `∵ p ∴ q`（p 为原子/蕴含事实） | `axiom p` 或 `have` 命名后 `∴ q`；或显式三段 `∵ p \| p ∴ q` |

注：形如 `∵ ∀ p. (p : Int) → p > 0 → p + p > 0, p : Int, p > 0 ∴ p + p > 0`
（context-tour:174）改写为
`∵ ∀ p. (p : Int) → p > 0 → p + p > 0 | p : Int, p > 0 ∴ p + p > 0`
或直接删除该行、保留 `∴ p + p > 0`。

### 6.3 空前提全称式

`∀ x. p<x>` 一类**不需要**写 `∵…∴` 实例化：证明器在 `∴` 目标处理中
已做目标驱动的量词实例化（`inst_prove` / `match_fact_instantiation`）。
`∵` 三段只在需要显式指定「形式 + 前提」时使用。

## 7. 证明语句清单（8 种，迁移后形态）

| # | 旧语句 | 新形态 | 事实流 |
|---|---|---|---|
| 1 | `axiom p` | 证明表达式 `AxiomProp(p)` | p 入后续脊柱事实集 |
| 2 | `∴ p` | `AssertProp(p)` | 证成后 p 入事实集（含 `assertion_facts`） |
| 3 | `∵ F, … ∴ q` | §6 三段 `ProveChain` | 逐前提义务、结论 alpha 匹配形式后导出 |
| 4 | `#name[p]` / `#rw[p]@n` | `StrategyCall`（策略面见 §9） | 证成后 p 入事实集 |
| 5 | `if [p] {…} else {…}` | `ProofIf`（体为单表达式） | 共同命题合并回外层 |
| 6 | `when [p\|q] {…}` | `ProofWhen` | 同上 |
| 7 | `∃ a = 1 . P` | `WitnessExists`（语句位保留） | 断言以见证成立 P |
| 8 | `obtain x from P proving Q with {…}` | **废除**，改下 | 见 7.1 |

### 7.1 存在消去新语法（D-S9）

```
{ ∃ x, y . 左段命题 => 目标命题 }
```

- 左段是完整 `∃` 命题（多见证多绑定名）；按 `(x : T) ∧ P(x)` 形状逐见证
  拆分类型合取作见证类型，非此形报错（专用诊断）。
- 引入的新鲜见证在目标命题中不可出现（旧语义保留）；
  目标证成后，目标命题作为事实导出到后续脊柱。
- `∃` 在块首是判定标志（§4），与 Witness 的 `∃ a = e . P` 区分：
  后者无 `=>` 且绑定带 `=` 见证项。
- 合取使用既有 `∧` 符号（不引入中文别名）。
- 废除 `from/proving/with` 关键字链及其「贪吃行尾」限制（花括号定界）。
- 迁移面实测：20 处（`foundations/recur.subl` 15 + conformance 5），
  全部为单见证 + 类型合取形，机械改写：
  `obtain h from (∃… ) proving (Q) with { B }` →
  `{ ∃h . … => Q }` 内含原 B 的证明语句。

### 7.2 `by` 证明块（D-S5）

`{ prop by { 证明语句序列 } => body }`：左段命题在 `by` 块（证明语句表：
`axiom/∴/∵/#策略/if[/when[/obtain/∃ 见证/have 命名`）内证明，
证成后命题与 body 在同一脊柱上下文继续。块内可出现局部绑定 `x = e`
（其自然事实进入块内）。`by` 块**返回 `Null`**（与证明语句一致），
需要值用普通块。

`have h := prop by { … }` 的命名形式列二期（先以绑定块
`{ h = (prop by { … }) => … }` 表达同等语义）。

### 7.3 契约与定理（不变）

`<pre>/<post>`、`$`/`$n`、伴生命题、`@theorem` 声明级语义全部保留；
`:` 关系（TypeOf）与标注语法的位置区分保留（§8.4）。

## 8. 类型表达式

### 8.1 文法

```
typeExpr    = unionType ;
unionType   = funType { "|" funType } ;
funType     = "(" [ typeList ] ")" [ "<" prop ">" ] "=>" typeExpr [ "<" prop ">" ]
            | receiverList "." "(" [ typeList ] ")" [ "<" prop ">" ]
                  "=>" typeExpr [ "<" prop ">" ] ;
typeAtom    = primType
            | qualifiedIdent [ "[" typeList "]" ]
            | "(" typeExpr ")" ;
primType    = "Nat" | "Int" | "Rat" | "Str" | "Bool" | "Null" | "Any" | "Nothing" ;
```

- 联合 `|` 提升为类型层运算符：`type X = A | B`、注解 `x : Nat | Str`、
  返回类型与命题 `e : Nat | Str`（见 8.4）使用同一文法；联合成员可判别性
  检查（现 `E-UNION-MEMBER`）保留在 resolve 阶段。
- `T.(A)<B> => C<D>`：接收者 T、参数 A、前件 B、返回 C、后件 D；
  desugar 为 `(T, A)<B> => C<D>`，合同 intern 规则不变（`Type::Contract`）。
- 函数类型**不支持泛型**：`forall[T] …` 继续解析期拒绝
  （`E-RANK-N-UNSUPPORTED`），HKT `F[_]` 继续拒绝（`E-HKT-UNSUPPORTED`）。
- `IO[T]` 表面即普通泛型应用 `Named("IO", [T])`；IR 层归一化为 `Type::Io`
  （后端零改动）；parser 现 `name == "IO"` 特判删除。
- 空类型恒用 `Null`（D-S13）；`()` 在类型位报错提示「用 `Null`」。
- precedence：联合绑定最松、函数类型右结合；`=>` 的处理见 O-1
  （推荐参数表恒括，`(A | B) => C | D` 返回段不含联合需括号）。
  本节待 O-1 拍板后定稿 EBNF 注释。

### 8.2 接收者

- 单接收者：`fun List[T].filter[T](…)` 不变（接收者可带类型实参）；
- 多接收者（D-S12）：`fun A, B, C.f(d : D) : R = …`，接收者为类型原子列表
  （每个可带类型实参），不加括号；`(A, B, C).f` 的括号读法恒为元组类型，
  接收者语义废除（语料实测 0 处，无迁移成本）。
- `is_receiver_ahead` 规则扩展：逗号列表后跟 `. ident (` → 接收者列表。
- 体内命名（O-2 推荐）：`self` = `$1` 的别名，`$2..$n` 顺延为接收者，
  其后为普通参数；契约 `$n` 计数规则随之扩展。扩展函数作为值的
  接收者类型合成与现单接收者路径一致。

### 8.3 废弃项

- `parse_type` 对 `forall` 的「解析后报废」保留（拒绝语义不变）；
- grammar.ebnf:54 的 `type "." "(" …` 旧接收者函数类型写法以新文法取代；
- `TypeKindAst::Forall` 的 resolve 路径保留（引擎需要），仅表面拒绝。

### 8.4 命题 TypeOf 与 `#T`

- `e : T` 的 `:` 保持 TypeOf 关系语义（稳定类型限制不变，D-014）；
  其类型段即新 `typeExpr`，故 `x : Nat | Str` 可写。
- `e : #T` 类型码（`PropAst::HasCode`）保留；`#List[Nat]` 泛型实参
  允许与否单独立项（现 `E-TYPE-CODE-COMPLEX`），不阻塞本次。

## 9. 证明策略面

### 9.1 保留 12 个，修 3 个，增 4 个

| 策略 | 层 | 处置 | 说明 |
|---|---|---|---|
| `#simp` | primitive | 保留 | 字面计算 + 定义展开 |
| `#rw[p]@n` | primitive | 保留 | 定向等式重写 + occurrence |
| `#ring` | decision | 保留 | 半环归一化 |
| `#linarith` | decision | 保留 | 线性算术 + Farkas |
| `#omega` | decision | **修**：真 Presburger（D-S14） | 现为 `#linarith` 复制品；补 Nat/Int 减法取整与整除推理（Cooper 消元或整数证书扩展），完成后与 `#linarith` 分工：`#omega` 限 Nat/Int 离散，`#linarith` 限 Rat/实数稠密 |
| `#decide` | decision | 保留 | kernel 引擎隔离已实现；非 kernel 回退通用证明器行为在规范中标注 |
| `#cases` | primitive | 保留（修泛型） | `cases_prove` 支持泛型 `List[T]`（按期望类型实例化），见 §10 |
| `#induction` | primitive | **修** | 删除 `\|\| verify_goal` 回退，失败即 `E-STRATEGY-FAIL`，保证「归纳成功」可信；ADT 分类走 `UnionDef` 枚举构造子 + IH 注入 |
| `#inst` | search | 保留 | 保持健全模式；`SUBL_UNSOUND_INST_FALLBACK` 兼容开关删除 |
| `#apply` | search | **修** | 现等于 `#auto`；改为显式事实匹配（接现有 `match_fact_instantiation`），失败不静默升级为全量搜索 |
| `#auto` | search | 保留 | 理论→前向→后向→归结固定顺序 |
| `#blast` | search | 保留 | Resolution→Forward→Backward |
| `#contradiction` ⭐ | decision | **新增** | 目标 `False` 或事实集矛盾（`p=True ∧ p=False`、`p ∧ ¬p`）直接闭合，替代手工爆炸模式 |
| `#split` ⭐ | primitive | **新增** | 目标 `p ∧ q` 或构造子应用时拆子目标 |
| `#intro` ⭐ | primitive | **新增** | 目标 `p → q` 时引入 p 为假设再证 q（与 `by` 块配套） |
| `#exact` ⭐ | primitive | **新增** | 用一条已有事实/定理 alpha 等价闭合目标，比 `#apply` 更精确 |

kernel profile：新增 4 个均为无搜索策略，进入 kernel 白名单；
`profiles` 审计同步扩展。策略注册表（`strategy.rs`）以本表为准回写。

### 9.2 测试要求（替换平凡用例）

现有 conformance 策略用例多为 `1+1=2`、`True→True` 类平凡目标，
能力差异不可测。本节起：**每个策略补一个正例（仅它可过）+ 一个负例**
（同目标在语义不符的策略下必须失败），放入 `strategy-*` 分组；
`#omega` vs `#linarith` 以「Nat 减法/整除」目标区分，
`#induction` 以「必须归纳、回退不可达」区分。

## 10. 证明器配套修复（策略修项依赖）

1. **ADT 归纳**：`cases_prove` 从 `TypeTable::union_def` 枚举构造子分情况；
   `induct_prove` 为递归构造子注入归纳假设；`case_values` 支持泛型 `List[T]`
   （期望类型实例化）——三者是 `#induction`/`#cases` 与 List 16 条体内 axiom
   改真证明的前置条件（见 HANDOFF §5）。
2. **`∈ Nil` 类型推断回退**：`Nil` 类型参数不可推断的诊断路径补回退
   （`E-CANNOT-INFER` 现象），与泛型容器目标一并处理。
3. **尾部 `∀` 匹配器**：`ENABLE_TRAILING_FORALL` 在事实索引 + 硬截止下重启，
   补子集消去类定理入库（`subsetTrans` 等）；重启前置条件是 §9.2 的区分性测试。
4. **`axioms` 审计扩展**：覆盖函数体内 `axiom` 语句（现仅顶层），
   List 的 16 条 UNPROVEN 计数可见，消除审计数字误导。

## 11. 迁移计划与验收门禁

分三阶段，每阶段以 §11.2 全部门禁绿灯为准入下一阶段。

### 阶段一：兼容层落地
- parser：新花括号判定、`∵` 三段、`{∃… => …}`、绑定块、联合类型、
  多接收者、函数类型接收者 + 合同进文法；旧块语法 desugar 为 `Let/Seq`。
- lower：`Let/Seq/LetRec` 结构言替换 `lower_block` 循环；
  证明表达式全量迁移；策略修 3 增 4（`#omega` 真实现可独立成文单独验收）。
- HIR：新增 `Let/Seq/LetRec/ProveChain/Obtain/By` 节点，删 `Block.stmts` 旧形；
  schema 指纹随之更新；LSP 同步（硬门禁）。

### 阶段二：语料机械迁移
按下列映射表批量改写（脚本 + 人工抽查），改写后跑 conformance 与 examples 全量：

| 旧写法 | 新写法 | 实测面 |
|---|---|---|
| `if (c) { S } else { … }`（47 处） | `if (c) do { S } else do { … }` | lexer 集中 |
| 块体 `fun f() { S; v }` | `fun f() = do { S; v }` | 全仓 |
| `∵` 两段/三段混写（105 处） | §6.2 三表 | 103 两段、2 三段 |
| `obtain … from … proving … with {…}`（20 处） | `{ ∃… => … }`（§7.1） | recur 15 + 用例 5 |
| `:>` 块分支 | `-> do { … }` | eval 等 |
| `var x = e`（binding 位） | `x = e`（do、`by` 表内） | `var` 退位（过渡期可作别名，最终删除） |
| `fun (A,B).f` | `fun A, B.f` | 0 处，零成本 |

### 阶段三：删除旧路径
- 删 `StmtAst` 旧解析路径、`bracket_statement_ahead`、语句终止符诊断、
  块位置读法、两段式 `∵`、带括号多接收者、`:>`。
- 回写 `grammar.ebnf`、`docs/spec/README.md` 阅读顺序与索引、
  `docs/spec/PROVER.md`。STRATEGIES.md 以 §9 为准更新。

### 11.2 门禁（每阶段必过）

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p subl-backend-js --test conformance   # 378 例
./target/release/subl-frontend.exe check examples/proofs/context-tour examples/proofs/adt-induction examples/proofs/context-filter  # 当前红，须修复相关回归后纳入
./target/release/subl-frontend.exe profiles foundations   # 0 违规
./target/release/subl-frontend.exe axioms stdlib foundations
./target/release/subl-frontend.exe check tests/soundness/soundness-false-eq/main.subl  # 须 exit=1
```

另加纯增强判据：`tools/golden.ps1` 逐工程比较 exit/错误数/文件归因，
只允许改善。`#omega` 真实现单独以 Presburger 正负例列验收，不混入阶段汇总。

## 12. 风险与回退

- `lower.rs` 14.4k 行与 `prove2.rs` 9.9k 行耦合是最大风险；
  建议在阶段一同步按职责拆分 lower（types/traits/contracts/策略分发），
  并本地建立「改 parser 签名 → 全 workspace 编译」的机械门禁（即 11.2 首三项）。
- 语料迁移以 foundations（4,442 行）为主，`recur.subl` 五重嵌套 obtain +
  三段式 `∵` 混杂区须逐文件人工核；conformance 先于 examples 改。
- 工作区现约 120 项未提交改动（含整个 `foundations/`）：**实施前先提交**，
  否则本计划的迁移基线不可复现。

## 13. 开放决策汇总（实施前拍板）

O-1 函数类型参数恒括；O-2 多接收者体内命名；O-3 `by` 保留字范围；
O-4 `∵ F | ∴ C` 空前提合法性；`#List[Nat]` 类型码泛型化（单独立项）。
