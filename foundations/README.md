# Sublimation Omega 基础库导读

写给**没接触过定理证明器的开发者**——尤其是写 Kotlin 的人。

这份文档回答四个问题：

1. 这个语言长什么样？（基本语法）
2. 证明器到底怎么判断"证完了"？（工作原理）
3. 证明时手里有哪些"已知条件"？（上下文系统）
4. `foundations/` 这一堆文件到底在干什么？（库的概述）

> 一句话版本：这是一个**把"命题"当作必须被验证的编译期断言**的语言。
> 函数可以声明"如果调用者满足 `<前置条件>`，我就保证 `Null<后置条件>`"，
> 而函数体必须说服证明器相信这一点；证明器只承认三类东西——
> **定义展开、公理、以及用策略从已有事实推出来的结论**。

---

## 目录

- [1. 30 秒心智模型（Kotlin 对照）](#1-30-秒心智模型kotlin-对照)
- [2. 基本语法](#2-基本语法)
- [3. 上下文系统：证明器"手里有什么"](#3-上下文系统证明器手里有什么)
- [4. 证明器是怎么工作的](#4-证明器是怎么工作的)
- [5. 策略（tactic）速查](#5-策略tactic速查)
- [6. 逐行读两个真实证明](#6-逐行读两个真实证明)
- [7. 这个库干了什么](#7-这个库干了什么)
- [8. 常见问题](#8-常见问题)
- [9. 自己跑一遍](#9-自己跑一遍)
- [10. 术语表](#10-术语表)

---

## 1. 30 秒心智模型（Kotlin 对照）

| Kotlin | 这里 | 说明 |
|---|---|---|
| `data class` / `sealed class` | `struct` / `type` | 数据定义，可模式匹配 |
| `fun f(x: Int): R` | `fun f(x: Set): R` | 函数；这里还能带**契约** |
| `require(p)`（运行期） | `<p>` 前置条件 | **编译期**要求调用方证明 `p` |
| `assert(q)`（运行期） | `Null<q>` 后置条件 | 函数体必须**证明** `q` |
| `check(cond)` | `#decide[cond]` | 让证明器把目标证掉 |
| `val known = ...`（值） | 事实（fact）= 一个已证命题 | 证明器的"已知条件集合" |
| `TODO()` | `axiom` | 直接假设，不证明（会被审计） |
| `typealias` | `def` | 给命题起名字 |
| 编译错误 | `E-CANNOT-PROVE` / `E-STRATEGY-FAIL` | 证明没过就是**编译失败** |

三个关键差异：

1. **类型检查之外还有证明检查。** 类型对了不代表过；每个后置条件、每个调用的前置条件都会变成一条**证明义务（obligation）**。
2. **证明器不是全自动的。** 它有一个 8 秒/条的预算，证不出来就报错。所以你会看到大量 `#inst[...]`、`#simp[...]` 这样的**策略提示**，相当于"用这条事实/这条定义去证"。
3. **计算是可信的，搜索是昂贵的。** 定义展开（`def` 展开、`Bool` 化简）永远允许；通用搜索在 `foundations/` 里被**禁止**（`profile kernel`），只能用局部、可预测的策略。

---

## 2. 基本语法

### 2.1 声明

```subl
// 抽象类型：没有构造器，只能通过公理认识它
@opaque type Set

// 抽象函数（只有签名，没有定义）
@opaque fun myMem(a: Set, b: Set): Bool

// 定义：有体，可以展开（δ-展开），证明器"知道"它等于什么
fun mySingleton(a: Set): Set = myPair(a, a)
fun mySucc(a: Set): Set = myUnion(myPair(a, mySingleton(a)))

// 公理：直接假设。整个基础库只有 75 条，且都能被机器审计
axiom ∀ x. (x : Set) → myMem(x, myEmpty()) = False

// 命题别名：给一条命题起名字（参数是项）
def mySelfEq(a: Set) = (a = a)

// 有界概括（集合分离）：{ x ∈ h | P }
// 真实用例：递归子的近似集（foundations/recur.subl）
defset myApproxRestrict(h: Set, n: Set) =
    { x ∈ h | (∃ m, v. (m : Set) ∧ (v : Set) ∧
        x = myOPair(m, v) ∧ myMem(m, mySuccSet(n)) = True) }
```

`@opaque` 和 `fun ... =` 的区别很重要：

- `@opaque`：证明器**只能靠公理**认识它；
- `fun ... =`：证明器可以**展开**它，这是"计算"的来源。

### 2.2 函数契约

```subl
fun succMember(n: Set, m: Set)
    <myMem<n, myUnion(myPair(m, mySingleton(m)))>>:      // 前置条件（调用方要证）
    Null<(myMem<n, m> ∨ n = m)>                          // 后置条件（函数体要证）
{
    ...
}
```

读法：

> 只要调用者能证明 `n ∈ ⋃{m, {m}}`，本函数就保证返回 `Null` 且 `n ∈ m ∨ n = m`。

- `<...>` 里的命题在函数体内**就是已知事实**；
- 在**调用点**，它们变成调用者的证明义务（证不出来就是 `E-CANNOT-PROVE: 无法证明函数的前件`）；
- `Null<Q>` 可以理解为 `Unit` 加上"并且 `Q` 成立"。

### 2.3 命题

命题（`prop`）就是"可以被证明的说法"：

```subl
x = y                        // 相等
myMem(x, a) = True           // Bool 谓词提升为命题
myMem<x, a>                  // 同一个东西的简写（见 2.4）
P ∧ Q     P ∨ Q     P → Q    ¬P
∀ x. (x : Set) → P           // 带域的量词：先假设 x : Set，再证 P
∃ x. (x : Set) ∧ P
True      False
```

**注意量词必须写域**：`∀ x. (x : Set) → P`，不能写 `∀ x : Set. P`（会报 `E-QUANTIFIER-TYPE`）。

### 2.4 `p<args>` 与 `p(args) = True`

`myMem` 这类谓词是 **`Bool` 值函数**（不是命题）。所以历史上所有地方都写成：

```subl
myMem(x, a) = True
```

这读起来很丑，于是有了糖：

```subl
myMem<x, a>          // 与 myMem(x, a) = True 完全等价
mySubset<a, b>       // 与 mySubset(a, b) = True 等价
```

规则（`lower.rs::PropAst::Custom`）：只有 **无前置/后置、单态、返回 `Bool`、实参个数匹配**的函数才这样脱糖；带契约的函数 `f<args>` 表示"结果满足契约"（伴生命题）；`def` 别名 `p<args>` 表示展开成别名命题。

限制：**`Null<p<args> = False>` 不合法**——`Null<...>` 的类型实参位置解析完 `p<args>` 就要求 `>`，接不上 `= False`。`= False` 请保持旧写法 `p(args) = False`。

### 2.5 语句（证明块里能写什么）

```subl
#inst[(∀ y. (y : Set) → myMem<y, a> → myMem<y, b>)]   // 策略：实例化一条公理
#apply[myMem<x, b>]                                  // 策略：拿事实/引理正面命中目标
#simp[mySucc(n) = myUnion(myPair(n, mySingleton(n)))] // 定义展开/重写
#decide[mySubset<a, a>]                              // 让决策过程证掉
#omega[...]  #ring[...]  #linarith[...]              // 算术
#cases[...]  #induction[...]                         // 分类讨论 / 归纳

succMember(k, n)         // 调用引理：它的后置条件会作为新事实进入上下文
∴ myMem<m, n>            // 断言：只要当前上下文能证，就把它记为事实
∃ x = n . (x : Set) ∧ P  // 存在见证：给出具体见证，证明实例
when[P] { P -> { ... }  Q -> { ... } }   // 按命题分支（每个分支假设其一）
```

`when` 是**分类讨论**：每个 `arm` 的前提进入该分支的上下文，分支里证出来的共同结论会回到外层。

---

## 3. 上下文系统：证明器"手里有什么"

这是整个系统最像编程、也最容易踩坑的地方。

### 3.1 上下文 = 一个命题集合

证明器维护一个 `facts: Vec<Prop>`（`lower.rs` 的 `self.facts`）。**它不做任何"背景推理"**——不在 `facts` 里的东西，它一概不知道。

`facts` 的来源：

| 来源 | 例子 |
|---|---|
| 函数前置条件（拆成合取项） | `<a ⊆ b>` → 事实 `mySubset<a, b>` |
| 前一条语句的结论 | 调用的引理后置条件、`∴ P`、成功策略的命题 |
| 已发布的 `@theorem` 事实 | `fun pairLeft(...)` 之后，后续定理可直接用 |
| `when` 分支的假设 | 分支条件进入该分支的上下文 |
| 全局公理事实 | `zfc.subl` 里的 20 条公理 |

### 3.2 三个必须记住的规则

**规则一：事实是"逐字"匹配的。**
事实 `myMem<x, a>` 和目标 `myMem<a, x>` 是**不同**的命题（参数顺序不同），证明器不会自动交换。`myMem<x, a>` 与 `myMem(x, a) = False` 也不是同一件事。

**规则二：定理调用加入的是"蕴含"，要提升成裸事实。**
调用 `f(...)` 后，上下文里多的是"前件 → 后件"。想直接用它，通常要再 `#inst[后件]` 提升一次。这是本库最频繁的写法：

```subl
succSelfMem(n)                      // 得到事实：… → myMem<n, mySucc(n)>
#inst[myMem<n, mySucc(n)>]          // 提升成裸事实
```

**规则三：`#decide` 的"证明"依赖上下文，不依赖直觉。**
`#decide[mySubset<a, a>]` 能过，是因为它内部会用子集引入公理并自己造出 `∀x. x∈a → x∈a`；但如果换成需要归纳或需要新事实的目标，它就会失败（`E-STRATEGY-FAIL`），而不是"猜"。

### 3.3 证明义务（obligation）

编译器把每个"必须成立"的点记成一条义务（`crates/subl-frontend/src/obligations.rs`）：

- 函数后置条件；
- 每个调用的前置条件；
- `@theorem` 的结论；
- 策略语句的命题。

每条义务都带依赖（用了哪些事实），失败时报告 `E-CANNOT-PROVE` 或 `E-STRATEGY-FAIL` 并给出行号。**证明就是"把每条义务都关掉"**。

---

## 4. 证明器是怎么工作的

`crates/subl-frontend/src/prove2.rs`（约 9k 行）是核心。它不是"一个"算法，而是一条**从便宜到昂贵**的流水线。

### 4.1 入口

```text
verify_goal(types, certificates, facts, goal)
  ├─ 目标拆合取：P ∧ Q 分别证
  ├─ 直接命中：facts 里有逐字相同的事实 → 成功（最便宜）
  ├─ ring / simp 的闭式检查
  └─ prove_with_strategy(...)
```

### 4.2 引擎（简化）

```text
prove_with_strategy
  ├─ LEM schema 实例化      ：∀@P. P ∨ ¬P 可用于任意目标 G（古典逻辑）
  ├─ schema 实例化          ：Separation / 归纳 schema
  ├─ def/别名（Custom）     ：展开别名定义
  ├─ ∃ 目标                 ：从上下文里挑见证项
  └─ prove_resolution_depth ：前向/后向/归结 + 合一（Prolog 式的目标驱动搜索）
        ├─ 后向：目标 ← 事实/公理的结论，递归证前件
        ├─ 前向：从事实推出新事实
        ├─ 合一：把 ∀ 绑定变量和目标的项对齐（`match_fact_instantiation`）
        ├─ δ-展开：`myZero()` → `myEmpty()` 这类定义替换
        └─ ex falso：上下文自相矛盾时直接成功
```

关键部件：

- **合一（unification）**：把公理 `∀ a, b, x. … → myMem(x, myPair(a, b))` 和目标 `myMem(n, myPair(n, n))` 对齐，得到 `a=n, b=n, x=n`，然后证前件。
- **δ-展开**：`def` 的定义替换。它被刻意限制层数（防重写循环），并且用于"同一个东西的两种写法"归一（例如 `x ∈ myZero()` 与 `x ∈ myEmpty()`）。
- **ex falso**：如果事实里同时有 `p = True` 和 `p = False`，任何目标都成立。

### 4.3 决策过程（不搜索，直接算）

| 组件 | 管什么 | 例子 |
|---|---|---|
| `simp` | 定义展开 + 重写 | `mySucc(n)` → `myUnion(myPair(n, mySingleton(n)))` |
| `ring` | 半环等式 | `(a + b) * c = a * c + b * c` |
| `linarith` | 线性有序域（Rat/Real） | `0 < r → r < 1 → r + r < 2` |
| `omega` | Nat/Int 的 Presburger | `2 * n + 1 > 2 * n` |
| `decide` | 可判定的具体目标 | `mySubset<a, a>`、`mySubset<myEmpty(), a>` |

### 4.4 归纳与分类讨论

- `#induction[∀ n. (n:Set) → n ∈ ω → P(n)]`：对 ω 做归纳，自动生成基例/步骤两条子义务；
- `#cases[∀ a. (a : T) → P(a)]`：按 `T` 的构造器/布尔字段枚举；
- `when[P] { ... }`：按命题分支（本库最常用，配合析取消去）。

### 4.5 预算与可信度

```text
每条义务 / 每条策略语句：8 秒 + 20 万步上限
（开发时可 SUBL_PROOF_BUDGET_MS=800 缩短，正式验证用默认值）
```

`profile kernel`（`foundations/.settings`）：

```text
允许：simp rw ring linarith omega decide cases induction inst apply
禁止：auto blast（= 通用搜索）
```

这是**信任边界**：基础库里的证明不允许"碰运气搜索"，只能用可解释的局部策略；应用代码（`profile default`）才可以用 `#auto/#blast`。

证明结果会写进 `target/.subl-proof-cache`，源码不变时第二次检查是亚秒级；改证明器要递增 `PROOF_CACHE_VERSION`（见 `lasatong/docs/spec/CACHE.md`）。

---

## 5. 策略（tactic）速查

| 策略 | 一句话 | 什么时候用 | 典型失败原因 |
|---|---|---|---|
| `#simp[P]` | 用定义/等式把目标化成更简单的形状 | 需要展开 `def`、化简嵌套构造 | 想让它"顺便"用量化事实（它不会） |
| `#rw[P]` | 定向重写（可 `@n` 选出现位置） | 想把某条等式替换进目标 | 方向反了、不存在该子项 |
| `#ring[P]` | 半环等式 | 纯 `+ *` 等式 | 目标里有不等式 |
| `#linarith[P]` | 线性算术（Rat/Real） | 线性不等式/等式 | Nat/Int 想用它（应用 `#omega`） |
| `#omega[P]` | Nat/Int 线性算术 | 带减法/整除的整数目标 | 目标非线性 |
| `#decide[P]` | 具体/可判定目标 | `mySubset<a,a>`、具体成员关系 | 需要归纳或需要新事实（不是"万能"） |
| `#cases[P]` | 按构造器/布尔分类 | ADT 或 Bool 穷举 | 目标不是带域量词 |
| `#induction[P]` | 结构/自然数归纳 | 递归定义的规律 | 归纳变量不在域里 |
| `#inst[P]` | 用一条（量化/蕴含/iff）事实正面命中目标 | **最常用**：把公理/引理实例化到目标 | 前件证不出来（上下文缺事实） |
| `#apply[P]` | 先试正面命中，失败再退回通用搜索 | 外部代码、复杂目标 | kernel 里失败时会更贵（等于跑一次完整搜索），优先 `#inst` |
| `#auto`/`#blast` | 通用搜索（kernel 禁用） | 应用层"尽力而为" | 搜索爆炸/预算耗尽 |

**选择顺序建议**：能 `#decide` 就先 `#decide` → 需要展开就 `#simp` → 需要某条公理就 `#inst` → 归纳才 `#induction`。

---

## 6. 逐行读两个真实证明

### 6.1 `succMember`：见证 + 分类讨论

文件：`foundations/set/lemmas.subl`（下面把 `myUnionWitness(myPair(m, mySingleton(m)), n)` 简记作 `s` 来讲解，真实代码里是全名）

```subl
@theorem
fun succMember(n: Set, m: Set)
    <myMem<n, myUnion(myPair(m, mySingleton(m)))>>:     // 前提：n ∈ ⋃{m, {m}}
    Null<(myMem<n, m> ∨ n = m)>                          // 结论：n ∈ m 或 n = m
{
    unionWitnessMem(myPair(m, mySingleton(m)), n)        // 事实：s ∈ {m, {m}}
    unionWitnessElem(myPair(m, mySingleton(m)), n)       // 事实：n ∈ s
    pairElim(m, mySingleton(m), s)                       // 事实：s = m ∨ s = {m}
    when[s = m ∨ s = mySingleton(m)] {
        s = m -> {
            #inst[myMem<n, m>]                           // 由 n ∈ s 与 s = m
            ∴ (myMem<n, m> ∨ n = m)                      // 左支
        }
        s = mySingleton(m) -> {
            #simp[mySingleton(m) = myPair(m, m)]
            #inst[myMem<n, mySingleton(m)>]
            #inst[myMem<n, myPair(m, m)>]
            pairElim(m, m, n)                            // n = m ∨ n = m
            #inst[(n = m ∨ n = m)]
            #inst[n = m]
            #apply[(myMem<n, m> ∨ n = m)]                // 右支
        }
    }
}
```

要点：

- 每条调用都在**加事实**；
- `when[...]` 的两个分支各自假设一个等式；
- 分支里 `∴` 把结论记成事实，所有分支都证出同一结论后，`when` 整体才"proven"。

### 6.2 `subsetUnionLeft`：造 ∀ 前提再用子集引入

文件：`foundations/set/common.subl`

```subl
@theorem
fun subsetUnionLeft(a: Set, b: Set)
    <(a : Set) ∧ (b : Set)>:
    Null<mySubset<a, myJoin(a, b)>>          // 目标：a ⊆ a ∪ b
{
    // 目标匹配不了公理的结论（公理结论是 ∀x …），先自己造出 ∀ 实例
    #inst[(∀ x. (x : Set) → myMem<x, a> → myMem<x, myJoin(a, b)>)]
    // 再用"子集引入"公理：(∀x. x∈a → x∈b) → a ⊆ b
    #inst[mySubset<a, myJoin(a, b)>]
}
```

这两行是本库的"标准套路"：

1. 公理/引理是**带量词的**，`#inst[∀…]` 先把它变成"对当前参数成立"的形式（此时它自己还要证明量词体，靠上下文里的事实与上面的公理）；
2. 目标 `a ⊆ b` 再交给"子集引入"公理，`#inst[目标]` 完成命中。

---

## 7. 这个库干了什么

### 7.1 分层

```text
logic/classical     古典逻辑：排中律作为 schema（全库唯一古典假设）
zfc                 ZFC 的第一片：Set、∈、空集、配对、并、幂集、子集、
                    Separation（集合编码 + schema）、Foundation
omega               ω（自然数集）、后继、归纳 schema
set/lemmas          成员关系基础引理（配对/并/后继/无自属/后继单射…）
set/common          常用集合定理（子集自反、并/交引入、空集、幂集…）
recur               函数集与迭代递归子（把 add/mul 从递归原理推出来）
omega/laws          ω 上的 PA 规律（加法/乘法）
omega/order         ω 上的序（von Neumann：n < m := n ∈ m）
int                 整数 = ω 元素的差对
rat                 有理数 = 整数商对
real/cuts           Dedekind 分割
real/pow            实数幂
parity              奇偶（√2 无理性的前置）
typecode            类型码：把"类型/项"编码成普通对象，避免 Type : Type
```

### 7.2 数字（当前快照）

```text
公理：75 条（subl-frontend axioms foundations）
定理：311 条（各模块 @theorem 计数）
```

公理集中在前四层（ZFC/ω/递归子/整数/有理数/实数），越往上越是定理。这就是"用 75 条假设撑起 311 条结论"的意思。

### 7.3 已验证 / 未验证（如实说）

已验证（默认健全证明器、`profile kernel`）：

```text
foundations/set/lemmas.subl      13 条，回归工程 target/mini2 中 0 错误
foundations/set/common.subl      14 条，0 错误（target/real1）
foundations/recur.subl（至 myNatTransStep）  0 错误
假命题门禁：假命题被拒绝（exit = 1）
```

尚未验证：

```text
完整 foundations（含 alias/restriction/recursor 之后的部分）没有一次跑完
int / rat / real / parity 没有在健全模式下完整验证
完整 conformance 套件未跑
```

`lasatong/docs/spec/STATUS.md` 记录了这个清单，以及当前唯一的能力缺口：
**"结论后面还挂着 ∀"的公理（典型：子集消去 `a ⊆ b → ∀x. x∈a → x∈b`）**
还没有便宜可靠的匹配路径，所以 `subsetMem / subsetTrans / interElim* / unionElim /
并交的幂等·交换·结合·分配律` 这批常用定理还没进库。

### 7.4 风格约定

- 命题优先用 `p<args>`（`p(args) = True` 的糖）；`= False` 保持旧写法。
- 定理前写**中英双语**注释（多行 `//`）。
- 基础库不使用 `#auto/#blast`；`subl-frontend profiles` 会审计。
- 公理必须可解释；新增公理会出现在 `subl-frontend axioms` 里，评审时逐条过。

---

## 8. 常见问题

**Q：为什么到处是 `p(a, b) = True`，不直接写 `p(a, b)`？**
因为 `p` 是 `Bool` 值函数（可计算），不是命题；命题层和项层是分开的，`= True` 是显式提升。`p<a,b>` 就是这条提升的语法糖。

**Q：为什么不干脆把所有命题都"算"出来？**
带量词的命题不可判定（`∀x. x∈a → x∈b`）；递归定义要求终止性；重写会循环。所以只有**闭项/可判定片段**交给计算，其余必须推理。

**Q：为什么证明器不自动帮我找事实？**
在 `profile kernel` 里刻意禁止通用搜索：基础库要的是**可解释、可复现**的证明，不是"碰巧过"。应用层可以用 `#auto/#blast`。

**Q：`#decide` 不是万能的吗？**
不是。它是"具体/可判定目标"的决策过程，内部仍然是有限的实例化，不归纳、不猜新事实。

**Q：为什么加一条注解/改一行注释也可能让证明变慢？**
证明缓存的键包含源码；改了源码整体失效，会重证（见 `lasatong/docs/spec/CACHE.md`）。另外失败搜索本身很贵——所以开发时用 `SUBL_PROOF_BUDGET_MS=800` 缩短预算。

**Q：`Null<P>` 里的 `Null` 是什么？**
`Null` 是"没有值"的类型（类似 `Unit`），`Null<P>` 额外携带一条必须成立的后置条件 `P`。所以 `fun f(): Null<P>` = "调用我之后，`P` 成立"。

---

## 9. 自己跑一遍

```powershell
cargo build -q --release -p subl-frontend

# 类型检查 + 证明检查（有错就非零退出）
.\target\release\subl-frontend.exe check foundations

# 只审计公理
.\target\release\subl-frontend.exe axioms foundations

# 策略 profile 审计（kernel 里不该出现 auto/blast）
.\target\release\subl-frontend.exe profiles foundations

# 开发时缩短证明预算，迭代更快
$env:SUBL_PROOF_BUDGET_MS = "800"
```

最小的实验工程：只放 `zfc.subl` + 你的定理文件 + `.settings`（内容 `profile kernel`），
然后 `check` 那个目录，几秒就能拿到结果。

---

## 10. 术语表

| 术语 | 含义 |
|---|---|
| 命题（prop） | 可以被证明的说法 |
| 事实（fact） | 上下文里已证的命题 |
| 证明义务（obligation） | 必须被关掉的证明目标 |
| 前置条件（precondition） | 调用方要证、函数体可用 |
| 后置条件（postcondition） | 函数体要证、调用方可用 |
| 定义展开（δ-reduction） | 用 `fun x = ...` 的定义替换 |
| 合一（unification） | 把 `∀` 变量和具体项对齐 |
| 策略（strategy/tactic） | `#decide` 之类的证明指令 |
| kernel profile | 基础库的受限策略集合（禁用通用搜索） |
| 公理（axiom） | 不证明的假设（会被审计） |
| 见证（witness） | 存在命题的具体例子 |
| schema | 对任意命题实例化的公理模式（如 LEM、归纳） |

---

想继续深入：

- `lasatong/docs/spec/grammar.ebnf` —— 完整语法
- `lasatong/docs/spec/PROVER.md` —— 证明器能证的形状清单
- `lasatong/docs/spec/STRATEGIES.md` —— 策略分层与 profile
- `lasatong/docs/spec/FOUNDATIONS.md` —— ZFC/类型码/ω 的设计取舍
- `lasatong/docs/spec/SOUNDNESS.md` —— 健全性修复记录（什么情况下**不能**信证明器）
- `lasatong/docs/spec/STATUS.md` —— 当前已验证/未验证清单