[English](../en/limitations.md) | 中文

# 限制与疑难排查

<a id="limitations-and-troubleshooting"></a>

本页列出有意设定的语言限制、当前实现缺口，以及新手最常遇到的错误。基调是实用的：每一节都会说明会发生什么、为什么，以及应该改写成什么。

## 语言模型限制

<a id="language-model-limits"></a>

Sublimation Omega 刻意保持小巧。

- **纯且总。** 每个用户函数都必须通过结构递归检查而停机。没有 `unchecked`，没有 `@impure`，也没有用户声明的效果。
- **不可变。** `var` 只绑定一次；没有赋值，没有可变记录，也没有 `@mut`。
- **没有提前返回。** 块的值是其末尾表达式。`return` 不属于 v1 语言。
- **没有异常/panic。** 失败是 `Result` 值。来自根原语的宿主失败表示在 `IO[Result[..., Str]]` 中。
- **没有重载或具名参数。** 调用按位置传参。语法草案中的字段/参数默认值尚未实现（参见下文的文档不一致）。
- **没有 `import`。** 模块是目录以及 `.settings` 挂载。
- **没有 HKT / rank-N / 非直谓的源码语法。** `F[_]`、显式 `forall` 类型语法、rank-2+ 和非直谓实例化都会以 `E-HKT-UNSUPPORTED` / `E-RANK-N-UNSUPPORTED` 被拒绝。prenex 泛型、`identity[Nat]` 和 rank-1 泛型 lambda 仍然保留。
- **用户不能写 `@root`。** 效果是受信 `stdlib` 模块中的宿主原语。
- **没有交互式证明器 / 引理声明。** 证明是自动完成的，另外可以复用 `axiom` 和 `@theorem`。
- **异步不是语言特性。** `IO` 动作由运行时异步执行；源码中没有 `async`/`await`。

### 已移除或被拒绝的特性

<a id="removed-or-rejected-features"></a>

早期设计草案中的若干特性被有意移除。写出它们会产生专门的诊断或解析错误：

- `@mut`、`@impure`、赋值、`unchecked`、`pure<f>` 和 `panic`；
- `MutableList` 与引用语义；
- `Some` 包装（v1 标准库使用 `SomeValue` / `Option`）；
- 显式的 `forall`/`∀` **类型**语法、rank-N 类型和非直谓类型
  （`E-RANK-N-UNSUPPORTED`）；
- 高阶类型构造子 `F[_]`（`E-HKT-UNSUPPORTED`）；
- `import`（模块即目录）；
- 提前 `return`。

理由参见 [`docs/spec/decisions.md`](../../docs/spec/decisions.md) 的 D-013 和 D-017。

## 范围语义与现状

<a id="range-semantics-and-status"></a>

闭区间范围运算符已实现：

```subl
1..10      // List[Nat] = [1, ..., 10]
10..1      // List[Nat] = []
```

语义：

- 仅支持 `Nat` 端点；
- 包含两端；
- 当 `start > end` 时为空；
- 结果是普通的 `List[Nat]`，可用于 `listSum`、`listLength`、`listMap` 等；
- 降级为 `stdlib::range(start, end)`，因此必须挂载 `stdlib`。

一致性用例 [`range-basic`](../../tests/conformance/cases/range-basic/main.subl) 覆盖长度、求和、空范围与单元素范围、表达式端点以及 `listMap`。不存在单独的范围类型；`1..n` 只是一个列表。

一个实际限制是：由于该运算符会降级为 `stdlib` 函数，未挂载 `stdlib` 的单文件程序不能使用 `..`（也不能使用 `stdlib::range`）。错误是 `E-NAME-UNKNOWN`，消息说明范围语法需要 `stdlib`。

## 证明器限制

<a id="prover-limits"></a>

证明器是可靠的，但不完备。它目前无法证明：

1. **非线性算术**，例如 `n <= n * n`。
2. **任意递归函数的性质**，除非递归已被展开，或由 `axiom`/`@theorem` 提供该事实。
3. **需要辅助引理的容器性质**，例如
   `listLength(listReverse(xs)) = listLength(xs)`（需要累加器引理）。
4. **没有归纳原理时的量化定义展开**。

成员关系 `∈` 是未解释的命题。标准库为容器成员关系提供公理；它没有内建的集合论语义。

v1 中没有可由内核检查的证明项，也没有交互式 tactic 语言。当证明器失败时，可选做法是：添加一个真事实，把目标改写到受支持的片段中，使用策略（`#linarith`、`#ring`、`#auto`），或有意识地使用 `axiom`。

参见 [prover](prover.md#known-limits) 和 [`docs/spec/PROVER.md`](../../docs/spec/PROVER.md)。

## 工具链缺口

<a id="tooling-gaps"></a>

- LSP 在编辑后会重新降级整个编译单元；解析结果按文件缓存，但没有按文件降级的 API。
- 除非 `@root` 内建出现在 IR 符号表中，否则悬停不会解析它们。
- 格式化只去除行尾空白并确保末尾换行；它不是 pretty-printer。
- 取消在 LSP 消息之间协作式生效，不会在编译中途取消。
- 类型层级尚未实现；调用层级已实现。
- JS 后端中的 `--sourcemap` 是保留项，目前会被忽略。

## 疑难排查

<a id="troubleshooting"></a>

### 解析器：`->` 后的换行

<a id="parser-newline-after-"></a>

在块内，换行会结束一个 `when` 分支。下面的写法**不**合法：

```subl
when(x) {
    Nil ->
        0
}
```

该分支在换行处就被解析为完整分支，接着 `0` 开始一条新语句；你会得到类似 `E-PARSE-EXPECTED-EXPR` 的解析错误，或稍后遇到意外 token。应写成：

```subl
when(x) {
    Nil -> 0
    is Cons(h, t) :> {
        h + 1
    }
}
```

同样的规则也适用于块内 `=` 之后：

```subl
var total =
    a + b        // may fail; keep a + b on the '=' line
```

把第一个 token 留在运算符所在行，或用括号/参数列表包住表达式——在这些位置换行只是空白。

### `:>` 与 `->`

<a id="versus"></a>

- `->` 接受**单个表达式**。
- `:>` 接受**块**，用于多语句分支。

```subl
when(x) {
    Nil -> 0
    is Cons(h, t) :> {
        var next = h + 1
        next
    }
}
```

`-> { ... }` 会被解析为零参数 lambda，而不是块。如果期望的是非函数类型，检查器会警告 `W-ARROW-BLOCK` 并建议使用 `:>`。在 `when` 分支中使用 `=>` 会得到 `E-PARSE-EXPECTED-ARROW`；`=>` 只用于函数类型和 lambda。

### 尾随逗号

<a id="trailing-commas"></a>

以下位置接受尾随逗号：

- struct 字段列表；
- 函数参数列表；
- 调用实参列表；
- 类型实参列表；
- 模式/绑定列表。

```subl
struct P(a: Nat, b: Nat,)
fun f(x: Nat, y: Nat,): Nat = x + y
var p = P(1, 2,)
```

它们**不是**语句分隔符。下面仍然需要换行或 `;`：

```subl
print("a") print("b")      // E-PARSE-EXPECTED-SEPARATOR
```

### `E-NOT-TERMINATING`

<a id="e-not-terminating"></a>

检查器要求每条递归边都有一个结构上递减的实参。

接受：

```subl
fun countdown(n: Nat): Nat = if (n == 0) 0 else countdown(n - 1)

fun total(xs: List): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> h + total(t)
}
```

拒绝：

```subl
fun loop(n: Nat): Nat = loop(n)              // same argument
fun f(n: Nat, m: Nat): Nat = f(m, n)         // swapped, no decrease
fun f(n: Nat): Nat = if (n == 0) 0 else g(n)
fun g(n: Nat): Nat = if (n == 0) 0 else f(n - 1)  // f -> g does not decrease
```

对于互递归，SCC 中的每条边都必须递减。如果递减的值仍然能到达递减的参数，那么重排参数是可以的。通过函数值进行的调用不被接受为递归递减。

### 除法陷阱

<a id="division-surprises"></a>

`/` 默认是 Rat：

```subl
print(toStr(3 / 2))       // 3/2
print(toStr(idiv(3, 2)))  // 1, if idiv returns Int
```

要强制整除，请给表达式一个整数期望类型：

```subl
fun average(a: Nat, b: Nat): Nat = (a + b) / 2
var q: Int = 7 / 2
```

在 `Nat`/`Int` 上下文中，整数操作数按整数相除。如果任一操作数是 `Rat`，运算保持有理数。`toStr` 会把整数值的 `Rat` 打印为 `2`，而不是 `2/1`。

没有 `%` 运算符。请使用：

```subl
stdlib::modNat(a, 2)
a - (a / 2) * 2
```

### `is` 收窄陷阱

<a id="is-narrowing-surprises"></a>

对数字而言，`is` 是值感知的：

```subl
3.0 is Int   // True
3.0 is Nat   // True
3.5 is Int   // False
```

数字分支请从具体到一般排序：

```subl
when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

`is Ctor(a, b)` 的绑定只在 `if` 条件中有意义：

```subl
if (value is Cons(h, t)) { ... }   // binds h, t
var ok = value is Cons(h, t)       // E-IS-BINDINGS-OUTSIDE-IF
```

在 `when` 中，把 `is Cons(h, t)` 用作模式。普通的 `x is T` 表达式不会绑定名称；需要收窄后的值和字段时，请使用 `if`/`when`。

### `E-CANNOT-PROVE`

<a id="e-cannot-prove"></a>

一个证明义务失败了。常见情形：

- 调用方无法建立前置条件；
- 函数体无法建立其后置条件；
- 结构体构造无法建立其约束；
- 事实不能蕴含某个 `∴` 断言；
- 定理的前提或结论不匹配。

修复方法：

```subl
// Add the missing fact at the call site:
axiom b != 0
safeDiv(10, b)

// Or push the obligation into a precondition:
fun call(b: Int)<b != 0>: Int = safeDiv(10, b)

// Or strengthen the body/proof with a fact or strategy:
#linarith[...]
#auto[...]
```

除非你确实打算信任某个目标，否则不要用 `axiom` 来消音。

### `E-STRATEGY-FAIL` / `E-STRATEGY-UNKNOWN`

<a id="e-strategy-fail--e-strategy-unknown"></a>

- `E-STRATEGY-FAIL`：命名策略无法证明目标。`#simp` 只化简封闭项；`#linarith` 需要线性算术目标；`#ring` 是半环归一化；`#auto` 使用完整证明器。
- `E-STRATEGY-UNKNOWN`：`#` 后的名称不是 `simp`、`ring`、`linarith`、`auto`、`peano` 之一。

先尝试 `#auto[...]`，再使用更具体的策略以获得更清晰的失败信息。

### `E-TRAIT-NOT-SATISFIED`

<a id="e-trait-not-satisfied"></a>

该类型没有为每个 trait 成员提供可见扩展。

```subl
trait Show { fun show(): Str }
struct Dog(name: Str)
fun render[T: Show](x: T): Str = x.show()

render(Dog("dog"))   // E-TRAIT-NOT-SATISFIED until Dog.show exists
```

添加一个可见扩展：

```subl
fun Dog.show(): Str = self.name
```

记住，满足关系是词法的；局部扩展只在其作用域内有用。存在歧义的候选会产生 `E-AMBIGUOUS-EXTENSION`。

### `E-WITNESS-CONTRACT`

<a id="e-witness-contract"></a>

见证的扩展契约与 trait 成员契约不兼容。成员前置条件必须蕴含扩展前置条件，扩展后置条件必须蕴含成员后置条件。请对齐契约，或适当地减弱/加强它们。

### `E-NOT-EXHAUSTIVE`

<a id="e-not-exhaustive"></a>

`when` 没有覆盖每个构造子/类型分支。添加缺失的分支或通配符：

```subl
when(x) {
    is A -> ...
    is B -> ...
    _ -> ...
}
```

对于 `Bool`，要覆盖 `True` 和 `False`。对于联合，要覆盖每个构造子，或使用 `_`/`else`。

### `E-LAMBDA-PARAM-TYPE` / `E-CANNOT-INFER`

<a id="e-lambda-param-type--e-cannot-infer"></a>

lambda 参数既没有期望类型，也没有类型标注：

```subl
var f = { x => x + 1 }        // cannot infer x's type
var f: (Nat) => Nat = { x => x + 1 }   // OK
```

对于作为值使用的受约束泛型函数，请提供类型实参或期望的函数类型：

```subl
var f = render[User]
var g: (User) => Str = render
```

否则会报 `E-CANNOT-INFER`。

### `E-QUALIFIED-DOT`

<a id="e-qualified-dot"></a>

模块限定使用 `::`：

```subl
stdlib::listLength(xs)   // correct
stdlib.listLength(xs)    // E-QUALIFIED-DOT
```

### `W-UNUSED-IO` / `E-IO-EXPECTED`

<a id="w-unused-io--e-io-expected"></a>

普通块末尾表达式之前的裸 `IO` 表达式不会执行，并警告 `W-UNUSED-IO`：

```subl
fun main(): IO[Null] {
    print("not run")   // W-UNUSED-IO
    print("run")
}
```

使用 `do { ... }` 来串行：

```subl
fun main(): IO[Null] = do {
    print("run")
    print("also run")
}
```

`var x <- action` 要求 `action : IO[T]`；否则报 `E-IO-EXPECTED`。在 `<-` 中解构会报 `E-DESTRUCTURE-BIND`。

### 负数

<a id="negative-numbers"></a>

表达式语法没有一元负号。请写成 `0 - n`：

```subl
var neg: Int = 0 - 7
```

在命题内部，`-1` 作为语法糖被接受，因此后置条件可以使用 `x = -1`。不要把这种写法照搬到普通表达式中。

### 缺少入口点

<a id="missing-entry-point"></a>

`.subl` 程序需要：

```subl
fun main(): IO[Null] = ...
```

`.subs` 脚本会自动获得包装。没有 `main` 的库模块仍然可以被检查，并可由拥有 `main` 的项目引用。

## 文档状态

<a id="documentation-status"></a>

`docs/spec` 的早期草案在少数地方落后于实现。这些不一致已经修正；保留此列表作为历史地图。

1. **`print` 是内建，不是 `@root`。** `docs/spec/README.md` 现在把
   `print`/`toStr` 列为编译器内建，仅把 `readLine`/`readFile`/
   `writeFile`/`now`/`rand` 列为 `@root`。
2. **解构类型标注。** 规范现在使用
   `var (a, b) = e` 和 `{ (a, b) => ... }`；组件类型标注会以
   `E-DESTRUCTURE-TYPE` 被拒绝，只允许出现在诸如 `is (a: T, b: U)` 的元组 `is`
   模式中。参见
   [`destructure-var-types-rejected`](../../tests/conformance/cases/destructure-var-types-rejected/main.subl)
   和 [`destructure-lambda-types-rejected`](../../tests/conformance/cases/destructure-lambda-types-rejected/main.subl)。
3. **`Optional` 与 `Option`。** D-003 是历史记录；`docs/spec/decisions.md`
   现在记录 v1 标准库提供
   `Option[T] = NoValue | SomeValue[T]`。
4. **策略列表。** `docs/spec/README.md` 现在在
   `#simp`/`#linarith`/`#auto`/`#peano` 之外也包含 `#ring`。
5. **`listRange` 与 `range`。** `listRange(n)` 是较早的降序辅助函数；
   `range(start, end)` 是 `start..end` 使用的升序闭区间版本。
   标准库 API 页面记录了二者。
6. **语法默认值槽位。** 字段/参数的默认值尚未实现，
   `docs/spec/grammar.ebnf` 也不再宣称支持它们。

如果你发现其他不一致，请先检查源码和一致性用例，然后报告它，而不是把这种不一致写进新的文档。