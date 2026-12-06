[English](../en/examples.md) | 中文

# 示例

<a id="examples"></a>

[`examples/`](../../examples/) 下的每个程序都由 [`scripts/run-examples.ps1`](../../scripts/run-examples.ps1) 编译，并与各自的 `expected.txt` 比较。示例是这门语言最好的端到端文档：它们小到可以通读，又足以演练类型检查器、证明器和 IO 运行时。

运行一个示例：

```powershell
cargo run -p subl-frontend -- check examples/calculator
cargo run -p subl-frontend -- emit examples/calculator -o demo.sir
cargo run -p subl-backend-js -- build demo.sir -o dist
node dist/main.mjs
```

运行全部：

```powershell
./scripts/run-examples.ps1
```

## 概览

<a id="overview"></a>

| 示例 | 亮点 | 输出 |
|---|---|---|
| [`hello.subl`](../../examples/hello.subl) | 最小的完整流水线：`main`、`print` | `hello` |
| [`calculator/`](../../examples/calculator/main.subl) | ADT、递归求值器、`Result`、`$n` 契约 | `13`、`error`、`5` |
| [`inventory/`](../../examples/inventory/main.subl) | 记录、`List`、高阶函数、`Show` | 见下文 |
| [`sorting/`](../../examples/sorting/main.subl) | 比较器作为值、`listSort`/`listFilter`/`listMap` | 见下文 |
| [`traits/`](../../examples/traits/main.subl) | trait 值、见证、隐式上转 | `24`、`10` |
| [`mutual/`](../../examples/mutual/main.subl) | 互递归 + 尺寸变化停机检查 | `3`、`odd`、`even` |
| [`text-io/`](../../examples/text-io/main.subl) | `IO`、`do`、`<-`、文件根原语 | `HELLO OMEGA` |
| [`proofs/`](../../examples/proofs/) | 命题、量词、算术与归纳证明 | `ok` |
| [`large-interpreter/`](../../examples/large-interpreter/main.subl) | 多模块的词法/语法分析器与求值器、泛型、trait、契约 | 一段长输出记录 |

每个示例目录（当它使用 `stdlib` 时）都有一个 `.settings` 文件：

```text
mount stdlib ../../stdlib
```

## `hello.subl`

<a id="hellosubl"></a>

```subl
fun main(): IO[Null] = print("hello")
```

这是最小的完整程序。它只使用 `print` 内建，因此可以作为单个文件编译。

## `calculator`

<a id="calculator"></a>

[`calculator/main.subl`](../../examples/calculator/main.subl) 定义了一个表达式 ADT：

```subl
struct Lit(value: Int)
struct Add(lhs: Expr, rhs: Expr)
struct Sub(lhs: Expr, rhs: Expr)
struct Mul(lhs: Expr, rhs: Expr)
struct Div(lhs: Expr, rhs: Expr)
type Expr = Lit | Add | Sub | Mul | Div
```

求值器返回 `stdlib::Result[Int, Str]`，因此除零是一个值：

```subl
fun eval(e: Expr): stdlib::Result[Int, Str] = when(e) {
    is Lit(v) -> stdlib::Ok(v)
    is Add(a, b) -> when(eval(a)) {
        is stdlib::Ok(x) -> when(eval(b)) {
            is stdlib::Ok(y) -> stdlib::Ok(x + y)
            is stdlib::Err(msg) -> stdlib::Err(msg)
        }
        is stdlib::Err(msg) -> stdlib::Err(msg)
    }
    // ...
}
```

契约示例使用 `$2`：

```subl
// The divisor must be provably non-zero at the call site.
fun safeDiv(a: Int, b: Int)<$2 != 0>: Int = a / b
```

`main` 构造 `Add(Lit(1), Mul(Lit(2), Sub(Lit(10), Lit(4))))`，对其求值，检查一个错误情形，并调用 `safeDiv(10, 2)`。输出：

```text
13
error
5
```

该示例演练了嵌套 `when`、`Result` 传播、`$n` 以及调用点的前置条件检查。

## `inventory`

<a id="inventory"></a>

[`inventory/main.subl`](../../examples/inventory/main.subl) 对物品建模，并使用高阶列表函数：

```subl
struct Item(sku: Str, price: Nat, qty: Nat)

fun Item.show(): Str = self.sku

fun itemTotal(it: Item): Nat = it.price * it.qty

fun joinSkus(acc: Str, it: Item): Str =
    stdlib::strConcat(acc, stdlib::strConcat(it.sku, ";"))
```

它构造一个 `stdlib::List[Item]`，对 `price * qty` 求和，筛选便宜的物品，用比较器 lambda 按价格排序，折叠名称，并把一个 `Item` 上转为 `stdlib::Show`：

```subl
var shown: stdlib::Show = Item("apple", 3, 2)
print(shown.show())
```

输出：

```text
25
2
kiwi;apple;pear;
apple
```

## `sorting`

<a id="sorting"></a>

[`sorting/main.subl`](../../examples/sorting/main.subl) 是比较器示例：

```subl
var byAge = stdlib::listSort(people, { a, b => a.age < b.age })
print(stdlib::listFold(byAge, "", joinNames))

var older = stdlib::listFilter(people, { p => p.age > 28 })
print(stdlib::listFold(older, "", joinNames))

print(toStr(stdlib::listSum(stdlib::listMap(people, { p => p.age }))))
```

输出：

```text
alice,bob,carol
bob,carol
90
```

它展示了函数作为值、显式 lambda 参数类型，以及 `listSort`/`listFilter`/`listMap` 家族。

## `traits`

<a id="traits"></a>

[`traits/main.subl`](../../examples/traits/main.subl) 定义了一个接口和两个实现：

```subl
trait Area { fun area(): Nat }

struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

struct Rect(w: Nat, h: Nat)
fun Rect.area(): Nat = self.w * self.h

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

`main` 调用 `total(Circle(2), Rect(3, 4))`，并把一个 `Rect` 上转为 `Area`：

```subl
var shape: Area = Rect(2, 5)
print(toStr(shape.area()))
```

输出：

```text
24
10
```

这是对结构化满足、见证构造和字典分派的最短演示。

## `mutual`

<a id="mutual"></a>

[`mutual/main.subl`](../../examples/mutual/main.subl) 使用一棵树和两个互递归谓词：

```subl
struct Node(value: Nat, next: Tree)
struct Leaf
type Tree = Node | Leaf

fun evenDepth(t: Tree): Bool = when(t) {
    Leaf -> True
    is Node(_, n) -> oddDepth(n)
}

fun oddDepth(t: Tree): Bool = when(t) {
    Leaf -> False
    is Node(_, n) -> evenDepth(n)
}
```

每条递归边都下降到 `n`（`next` 字段），因此尺寸变化检查器接受这个 SCC。输出：

```text
3
odd
even
```

## `text-io`

<a id="text-io"></a>

[`text-io/main.subl`](../../examples/text-io/main.subl)：

```subl
fun main(): IO[Null] = do {
    stdlib::writeFile("note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

输出：

```text
HELLO OMEGA
```

它演示了 `do`、`<-` 以及真实的文件系统根原语。文件写在生成程序的进程工作目录中。

## 证明示例

<a id="proof-examples"></a>

大多数证明示例输出 `ok`；重点在于它们能够**编译**。`context-filter` 是例外：它还会打印计算出的列表长度（`1`）。

### `proofs/propositional`

<a id="proofspropositional"></a>

[`propositional/main.subl`](../../examples/proofs/propositional/main.subl) 覆盖蕴含链、合取消去、算术推论和策略：

```subl
axiom p
axiom p → q
axiom q → r
∵ p ∴ r

axiom a ∧ b
∴ a

axiom x : Nat
axiom x > 3
∴ x > 0

#simp[3 * 2 + 6 = 12]
#linarith[1 + 1 = 2]
#auto[p]
```

### `proofs/quantifiers`

<a id="proofsquantifiers"></a>

[`quantifiers/main.subl`](../../examples/proofs/quantifiers/main.subl) 使用无类型绑定变量、域前置条件和见证搜索：

```subl
axiom ∀ n. (n : Nat) → n >= 0

fun hasWitness()<∃ k. (k : Nat) ∧ k + 1 = 2>: Null {
    axiom True
}
```

`main` 证明 `∴ ∃ k. (k : Nat) ∧ k + 1 = 2`，并调用带量化后置条件的函数。

### `proofs/linear-arithmetic`

<a id="proofslinear-arithmetic"></a>

[`linear-arithmetic/main.subl`](../../examples/proofs/linear-arithmetic/main.subl) 展示反对称性、Farkas 风格的非负性、严格间隙和有理线性算术：

```subl
axiom a : Int
axiom b : Int
axiom a <= b
axiom b <= a
∴ a = b

axiom r : Rat
axiom r > 0
axiom r < 1
∴ r + r < 2
```

### `proofs/nat-induction`

<a id="proofsnat-induction"></a>

[`nat-induction/main.subl`](../../examples/proofs/nat-induction/main.subl) 陈述量化的 Nat 目标：

```subl
fun doubleNonneg()<∀ n. (n : Nat) → 2 * n >= n>: Null { axiom True }
fun successorBigger()<∀ n. (n : Nat) → n < n + 1>: Null { axiom True }
fun zeroIdentity()<∀ n. (n : Nat) → n + 0 = n>: Null { axiom True }
```

### `proofs/adt-induction`

<a id="proofsadt-induction"></a>

[`adt-induction/main.subl`](../../examples/proofs/adt-induction/main.subl) 证明 append/length 同态以及符号化的 `nlist` 展开：

```subl
∴ ∀ xs. (xs : stdlib::List[Nat]) →
     ∀ ys. (ys : stdlib::List[Nat]) →
     stdlib::listLength(stdlib::listAppend(xs, ys))
       = stdlib::listLength(xs) + stdlib::listLength(ys)
```

### 其他证明示例

<a id="other-proof-examples"></a>

- [`theorem-library`](../../examples/proofs/theorem-library/main.subl) ——
  `@theorem` 注册与复用。
- [`strategies`](../../examples/proofs/strategies/main.subl) —— `#simp`、
  `#linarith`、`#auto`。
- [`proof-if`](../../examples/proofs/proof-if/main.subl) —— `if[p]` 公共事实。
- [`case-analysis`](../../examples/proofs/case-analysis/main.subl) —— `when[p ∨ q]`。
- [`irrational-power`](../../examples/proofs/irrational-power/main.subl) ——
  使用未解释的 `Pow`/`Rational`/`Irrational` 进行非构造性存在性证明。
- [`context-filter`](../../examples/proofs/context-filter/main.subl) ——
  `$filter` 伴生命题示例；输出 `1`。

## `large-interpreter`

<a id="large-interpreter"></a>

[`large-interpreter/`](../../examples/large-interpreter/README.md) 是多模块展示。它实现了一门迷你语言：

```text
expr ::= number | true | false | ident
       | expr (+|-|*|/|==|!=|<|<=|>|>=) expr
       | expr && expr | expr || expr
       | -expr | (expr)
       | if (expr) then expr else expr
       | let ident = expr in expr
       | ident ( expr, ... )
```

模块：

| 模块 | 职责 |
|---|---|
| `syntax` | 词法单元联合、表达式 AST、名称、优先级 |
| `lexer` | 针对 JSON 编码源字符串的字符扫描器 |
| `parser` | 递归下降 + `Result` 错误 |
| `eval` | `Int` 求值器、环境、内建 |
| `pretty` | 感知优先级的渲染器 |
| `data` | 泛型 `Stack[T]`、`Queue[T]`、Nat 列表工具、`Render` |
| `laws` | 后置条件、`#ring`、前置条件、列表契约 |
| `main` | 程序套件与演示 |

驱动程序演示了 ADT、泛型容器、trait、契约、`do`、`print` 以及基于 fuel 的停机。它的 [`expected.txt`](../../examples/large-interpreter/expected.txt) 是一段很长的输出记录；运行它即可看到完整输出。

## 示例阅读顺序

<a id="reading-order-for-examples"></a>

如果你在学习这门语言，请按以下顺序阅读：

1. `hello.subl`
2. `calculator`（ADT 与 `Result`）
3. `traits`（接口与见证）
4. `sorting` 与 `inventory`（高阶列表代码）
5. `mutual`（停机）
6. `text-io`（效果）
7. `proofs/propositional` → `proofs/quantifiers` → `proofs/linear-arithmetic`
8. `proofs/nat-induction` 与 `proofs/adt-induction`
9. `large-interpreter`（把所有内容放在一起）

[缺失特性](limitations.md) 页面解释了这些程序刻意避开了什么。