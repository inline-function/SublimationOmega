# 语法

[English](../en/syntax.md) | 中文

本页描述表面语法：词法单元、表达式、块、模式、lambda，以及最常让新手感到意外的换行规则。
语法草稿是 [`docs/spec/grammar.ebnf`](../../docs/spec/grammar.ebnf)；本页用示例解释它，并注明实现比草稿更严格的地方。

## 词法结构

### 注释

```subl
// line comment
/* block comment */
```

块注释**不**嵌套。未终止的块注释是 `E-LEX-UNTERMINATED-COMMENT`。

### 标识符

标识符是 Unicode XID 序列，可以以 `_` 开头。仓库中的示例既使用 ASCII，也使用中文标识符：

```subl
var 名字 = "小明"
```

单独的 `_` 是通配符。它可以被声明为丢弃绑定，但把 `_` 当作表达式使用是 `E-WILDCARD-MISUSE`。

### 关键字

词法器识别：

```text
fun struct type trait axiom theorem root impure mut var if else when do is
with apply run return by forall exists True False Null
```

其中若干在 v1 中被有意设为不可用：`impure`、`mut`、`unchecked`、`return` 和 `by`
要么是已移除的特性，要么是保留的诊断。参见[局限](limitations.md#removed-or-rejected-features)。

`forall` 和 `exists` 是命题中 `∀` 和 `∃` 的 ASCII 拼写。`∀`/`∃` 是惯用形式。

### 字面量

| 字面量 | 示例 | 说明 |
|---|---|---|
| `Nat` | `0`、`42` | 十进制、非负，运行时为任意精度（BigInt） |
| `Rat` | `1.5`、`0.25` | 小数点后至少一位数字 |
| `Str` | `"hello"`、`"line\n"` | 转义：`\n`、`\t`、`\r`、`\"`、`\\`、`\$` |
| `Bool` | `True`、`False` | `Bool` 的表面定义是 `type Bool = True \| False` |
| `Null` | `Null` | 类单元的值与类型 |

表达式语法中**没有一元负号**。负整数表达式写成从零相减：

```subl
var neg: Int = 0 - 7
```

在*命题*内部，解析器接受 `-1` 作为 `0 - 1` 的语法糖（用于 `x = -1` 之类的一致性用例）。
不要在普通表达式中依赖这一点。

### 运算符与优先级

从最紧到最松：

| 级别 | 运算符 | 结合性 |
|---|---|---|
| 6 | `*`、`/` | 左 |
| 5 | `+`、`-` | 左 |
| 4 | `<`、`<=`、`>`、`>=`、`is`、`..` | 左 |
| 3 | `==`、`!=` | 左 |
| 2 | `&&` | 左 |
| 1 | `\|\|` | 左 |

比较与 `is` 产生 `Bool`。算术要求数值操作数。`&&`/`||` 要求 `Bool`。
表达式层面没有 `!`；请写 `x == False`、用 `!=` 比较，或使用 `if`。

范围运算符 `..` 在[下文](#ranges)讨论。

## 表达式

表达式是以下之一：

- 字面量、变量、字段访问、调用或方法调用；
- `if (...) ... else ...`；
- `when (...) { ... }`；
- `do { ... }`；
- lambda `{ ... }`；
- 块 `{ ... }`；
- `var` 绑定（在块内）；
- 元组 `(e1, e2, ...)`；
- 证明链 `∵ ... ∴ ...`；
- 二元表达式。

### 调用与后缀链

```subl
f(1, 2)
identity[Nat](3)
xs.length()
tool::deep::triple(3)
p.first
```

三种括号是不同的：

| 语法 | 含义 |
|---|---|
| `f(x, y)` | 值实参 |
| `f[T]` | 类型实参 / 显式实例化 |
| `f<p>` | 证据/命题（用于契约与命题） |
| `.name` / `.name(args)` | 字段访问 / 方法调用 |

模块限定使用 `::`，绝不用 `.`：

```subl
stdlib::listLength(xs)   // correct
stdlib.listLength(xs)    // E-QUALIFIED-DOT
```

### `if`

```subl
if (x == 0) "zero" else "nonzero"

if (ready) {
    print("go")
}
```

`if` 是表达式。没有 `else` 时，then 分支的类型必须是 `Null`。条件可以绑定构造子字段，
但只能出现在 `if` 条件中：

```subl
if (value is Cons(head, tail)) {
    print(toStr(head))
}
```

这会在 then 分支中绑定 `head` 和 `tail`，并把 `value` 收窄为 `Cons`。在 `if` 条件之外使用
`is Ctor(...)` 绑定是 `E-IS-BINDINGS-OUTSIDE-IF`。

<a id="when-and-patterns"></a>

### `when` 与模式

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

`when` 分支是：

```text
pattern [if guard] ("->" expression | ":>" block)
```

模式：

| 模式 | 示例 | 含义 |
|---|---|---|
| 构造子 | `Nil`、`Leaf` | 匹配零元构造子 |
| 带字段的构造子 | `is Cons(h, t)` | 测试并绑定字段 |
| 元组 | `is (a, b)` 或 `(a, b)` | 解构元组 |
| 字面量 | `0`、`"ok"`、`True` | 匹配字面量值 |
| 通配符 | `_` 或 `else` | 匹配任意值 |
| 绑定 | `x` | 绑定整个被检查值（当 `x` 不是构造子时） |
| 守卫 | `is Cons(h, t) if h > 0` | 匹配加一个布尔条件 |

第一个匹配的分支生效。`when` 必须穷尽：

- 对于联合，覆盖每个构造子（或使用 `_`/`else`）；
- 对于 `Bool`，覆盖 `True` 和 `False`；
- 对于数值类型或 trait 类型，覆盖相关类型分支，或使用 `_`；
- 否则检查器报告 `E-NOT-EXHAUSTIVE`。

块分支使用 `:>`：

```subl
fun printList(xs: stdlib::List[Nat]): IO[Null] = when(xs) {
    stdlib::Nil -> print("end")
    is stdlib::Cons(h, t) :> {
        do {
            print(toStr(h))
            printList(t)
        }
    }
}
```

当你想表达一个块时，使用 `:>`。`-> { ... }` 会被解析为 **lambda 值**，而不是块；
如果期望类型不是函数，检查器会警告 `W-ARROW-BLOCK` 并建议使用 `:>`。

### 块、`var` 与值

```subl
fun main(): IO[Null] {
    var x = 2
    var y: Nat = x + 3
    print(toStr(y))
}
```

- 块是 `{ statement* expression? }`。
- 语句由换行或 `;` 分隔。
- 块的值是其最后一个表达式；如果没有最后的表达式，值为 `Null`。
- 没有赋值，也没有提前 `return`。`var` 只绑定一次；允许遮蔽名称，并会创建一个不同的绑定。

语句可以是：

```text
var x = expr
var x: T = expr
var (a, b) = expr
var x <- ioAction
fun local(...): T = expr
axiom prop
∵ prop, ... ∴ prop
∴ prop
if [prop] { ... } else { ... }
when [prop] { ... }
#strategy[prop]
∃ x = value . prop
expr
```

`do { ... }` 是显式的 IO 排序作用域；参见 [IO](io.md)。

### 元组与解构

元组值至少需要两个元素：

```subl
var t = (1, "a", True)
var (n, s, b) = t
```

元组类型写作 `(Nat, Str, Bool)`。`(T)` 是分组，不是单元素元组。

解构可用于 `var` 和 lambda 参数：

```subl
var (a, b) = pair
var f = { (x, y) => x + y }
```

`var` 或 lambda 解构中不允许组件类型注解（`E-DESTRUCTURE-TYPE`）；它们在元组 `is` 模式中允许：

```subl
if (t is (n: Nat, s: Str)) { ... }
```

### `is` 表达式

`x is T` 是布尔表达式。它执行运行时测试，并在 `if`/`when` 分支中收窄：

```subl
if (x is Nat) "nat" else "not nat"
var ok = value is (Nat, Str)
```

对数值类型，`is` 是值感知的：

- 整数值的 `Rat` 是 `Int`；
- 非负的 `Int` 或整数值的 `Rat` 是 `Nat`。

因此 `3.0 is Int` 是 `True`，`3.0 is Nat` 是 `True`，而 `3.5 is Int` 是
`False`。参见[类型](types.md#value-aware-is)。

### Lambda

```subl
var inc: (Nat) => Nat = { x => x + 1 }
var add: (Nat, Nat) => Nat = { x, y => x + y }
var swap = { (a, b) => (b, a) }
var zero: () => Nat = { 7 }
var nothing = { }
```

形式：

| 形式 | 含义 |
|---|---|
| `{ x => e }` | 一个参数 |
| `{ x, y => e }` | 两个参数 |
| `{ (a, b) => e }` | 一个解构的元组参数 |
| `{ e }` | 当期望类型是 `() => T` 时为零参数；如果期望类型是一元函数，`$` 是隐式参数 |
| `{ }` | 零参数，值为 `Null`；可作为 `IO[Null]` 包裹 |
| `{ [T] (x: T) => x }` | rank-1 泛型 lambda |

在隐式单参数 lambda 内部，`$` 是参数，类似 Kotlin 的 `it`：

```subl
xs.filter({ $ != 0 })
```

在函数契约中，`$` 则表示返回值。这两种用法是上下文相关的；参见[契约](contracts.md#dollar-and-n)。

<a id="ranges"></a>

### 范围

当前工作树加入了包含端点的范围：

```subl
var xs = 1..10        // List[Nat] = [1, 2, ..., 10]
var empty = 10..1     // List[Nat] = []
```

语义：

- 两个端点都必须是 `Nat`；
- 结果是 `List[Nat]`；
- 范围**包含**两个端点；
- 如果 `start > end`，结果为空列表；
- 它就是普通的 `List[Nat]`，因此列表函数可以接受它：

```subl
print(toStr(stdlib::listSum(1..10)))       // 55
print(toStr(stdlib::listLength(1..10)))    // 10
```

该语法降为 `stdlib::range(start, end)`，因此需要挂载 `stdlib`。一致性用例
[`range-basic`](../../tests/conformance/cases/range-basic/main.subl) 检查包含端点、
空范围、单元素范围、表达式端点以及与 `listMap` 的配合。范围运算符具有比较运算符的
优先级（第 4 级）；拿不准时，请给混合表达式加括号：

```subl
var a = 1 + 1..3 * 2       // 2..6
var b = stdlib::listMap(1..3, { x: Nat => x * x })
```

### 尾随逗号

逗号分隔的列表接受尾随逗号，包括结构体字段、参数、调用实参、类型实参与模式：

```subl
struct Pair3[A, B, C](
    first: A,
    second: B,
    third: C,
)

fun sum3(
    a: Nat,
    b: Nat,
    c: Nat,
): Nat = a + b + c

var p = Pair3(1, 2, 3,)
print(toStr(sum3(p.first, p.second, p.third,)))
```

尾随逗号**不是**语句分隔符。语句与 `when` 分支之间仍然需要换行或 `;`
（`E-PARSE-EXPECTED-SEPARATOR`）。

## 换行与语句终止

词法器发出 `Newline` 词法单元。它们的含义取决于上下文：

- 在顶层（`in_block == 0`），换行是琐碎空白。
- 在由调用/类型/实参列表打开的圆括号、方括号和花括号内，换行是琐碎空白
  （解析器跟踪嵌套）。
- 在 `{ ... }` 块内，换行或 `;` 结束一条语句或一个 `when` 分支。

后果：

1. **让 `when` 分支体的第一个词法单元与 `->` 或 `:>` 位于同一行。** 这是合法的：

   ```subl
   when(x) {
       Nil -> 0
       is Cons(h, t) :> {
           h + 1
       }
   }
   ```

   下面这样会因解析错误失败，因为换行在表达式开始之前就结束了该分支：

   ```subl
   when(x) {
       Nil ->
           0
   }
   ```

   多行分支体请使用 `:> { ... }`，或把表达式放在箭头所在行。

2. 同样的规则适用于块内的 `var x =`：把初始化器的第一个词法单元放在 `=` 所在行，
   或用圆括号包裹表达式。

3. 长表达式可以在圆括号或实参列表内跨行：

   ```subl
   var total = stdlib::listSum(
       stdlib::listMap(xs, { x: Nat => x * 2 }),
   )
   ```

## 常见语法错误

| 诊断 | 典型原因 | 修复 |
|---|---|---|
| `->` 之后的 `E-PARSE-EXPECTED-EXPR` | 分支体从下一行开始 | 将其放到箭头行，或使用 `:> { ... }` |
| `E-PARSE-EXPECTED-ARROW` | 在 `when` 分支中使用了 `=>` | `when` 分支使用 `->` 或 `:>`；`=>` 只用于函数类型与 lambda |
| `E-PARSE-EXPECTED-SEPARATOR` | 一行中有两条语句/分支而没有 `;` | 插入 `;` 或换行 |
| `E-PARSE-EXPECTED-FATARROW` | lambda 参数后缺少 `=>` | 写成 `{ x => ... }` |
| `E-LAMBDA-EMPTY-ARROW` | `{ x => }` | 给 lambda 一个体，或去掉箭头 |
| `E-UNBOUND-NAME` | 拼写错误或名称超出作用域 | 绑定它或限定它 |
| `E-QUALIFIED-DOT` | `stdlib.List` | 使用 `stdlib::List` |
| `W-ARROW-BLOCK` | `-> { ... }` | 块分支请使用 `:>` |

更多运行时/类型/证明错误见[局限](limitations.md#troubleshooting)。