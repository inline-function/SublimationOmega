# 语言基础

[English version](../../en/language/basics.md) · [类型](types.md) · [函数](functions.md)

## 注释

两种注释，和很多语言一样：

```subl
// 一行注释
/* 块注释
   可以跨多行 */
```

块注释不闭合是词法错误（`E-LEX-UNTERMINATED-COMMENT`）。

## 入口

`.subl` 程序从 `main` 进入。`.subs` 脚本文件则不同：顶层语句按顺序
执行（见[快速入门](../getting-started.md)）。

```subl
fun main(): IO[Null] = print("hello")
```

`main` 必须返回一个 IO 动作；为什么见[效果](effects.md)。

## 值与字面量

| 类别 | 例子 | 说明 |
|---|---|---|
| `Nat` | `0`、`42` | 自然数（0、1、2……），任意精度 |
| `Int` | `0 - 7` | 整数；负数写成 `0 - 7` 这样的表达式 |
| `Rat` | `3 / 2`、`1.5` | 精确有理数；`toStr(3 / 2)` 是 `"3/2"`，`toStr(1.5 + 0.5)` 是 `"2"` |
| `Str` | `"hello"` | 文本；拼接用标准库的 `strConcat` |
| `Bool` | `True`、`False` | 首字母大写——把它们当成两个小值 |
| `Null` | `Null` | 「没有值」，类似 `()` |
| 元组 | `(1, "a", True)` | 固定大小的值的包 |

运算符：算术 `+ - * /`，比较 `== != < <= > >=`，逻辑 `&&` `||` `!`。
命题符号 `∧ ∨ ¬ → ∈` 出现在契约与证明里（见[证明](proofs.md)）。

一个特别之处：`/` 的含义依赖上下文。没人期望类型时它是 `Rat`
（`3 / 2` 就是 `3/2`）；在期望 `Int` 或 `Nat` 的位置它做整除：

```subl
fun idiv(a: Int, b: Int): Int = a / b

fun blockInteger(): Nat { 3 / 2 }
fun blockRational(): Rat { 3 / 2 }
```

`idiv(3, 2)` 是 `1`，`blockInteger()` 是 `1`，`blockRational()` 是 `3/2`。

## `var` 绑定与 `do` 块

`var 名字 = 表达式` 引入一个局部绑定。绑定是不可变的——没有赋值
运算符——但可以*遮蔽*（shadow）：再声明一次同名变量，新绑定在它的
作用域里生效：

```subl
fun main(): IO[Null] = do {
    var x = 1
    var x = x + 1
    print(toStr(x))
}
```

```text
2
```

`do { ... }` 块按顺序执行语句，块的值是最后一个表达式。不写类型时
`var` 会自动推断：

```subl
fun main(): IO[Null] = do {
    // 一行注释
    var x = 40 + 2
    var y: Nat = x
    print(toStr(y))
    print(if (y == 42) "yes" else "no")
    print(toStr(3 / 2))
}
```

```text
42
yes
3/2
```

注意：

- `var _ = 值` 合法，表示「绑定了但以后用不到」。
- 元组解构：`var (n, s) = (3, "z")` 同时绑定 `n` 和 `s`。
- 在 `do` 块里，光秃秃的表达式语句通常是 IO 动作（如 `print(...)`），
  按顺序执行。普通纯值放在这里会被丢弃——没事，只是别指望它产生效果。

## `if` 表达式

```subl
if (条件) 值A else 值B
```

两条分支应产出相容类型的值。没有 `else` 时，`if` 是语句式的，分支
必须是 `Null`：

```subl
if (b is True) {
    print("yes")
} else {
    print("no")
}
```

## 打印

第一天要认识的两个内置：

- `print(s: Str): IO[Null]`——只接受文本，返回 IO 动作。
- `toStr(x): Str`——纯函数，把任何值转成文本。

`print` 不是立刻打印：它只是*描述*了打印这件事。运行时之所以执行，
是因为它（最终）从 `main` 里流出来、在 `do` 块中执行。试着在纯 helper
里调用 `print` 并把结果传来传去——类型检查器会拦住你：`print` 的结果
只能用在期望 `IO[Null]` 的地方。

## 范围 `1..10`

`1..10` 是两端都包含的范围，产出 `List[Nat]`（`1, 2, …, 10`）；
`5..1` 是空的。它降级到标准库的 `range`，所以必须挂载标准库——
见[模块](modules.md)与[标准库导览](../guides/standard-library.md)。

## 易踩的坑

- **字符串不能用 `+` 拼接。** 用挂载后的标准库 `strConcat`：
  `stdlib::strConcat("hi ", name)`。
- **`var` 不是可变变量。** 重新声明是遮蔽；能看到旧绑定的代码看到的
  仍是旧值。
- **布尔值是 `True`/`False`**，首字母大写。小写 `true` 只是一个
  （未绑定的）名字。

## 绑定语法总览

上面零散出现的写法，这一节集中说明。所有绑定都是**不可变**的：
名字只绑定一次，没有赋值；"改值"其实就是新绑定遮蔽旧名字。

| 写法 | 含义 | 例子 |
|---|---|---|
| `var x = e` | 普通绑定，类型自动推断 | `var x = 40 + 2` |
| `var x: T = e` | 带类型注解的绑定 | `var y: Nat = x` |
| `var _ = e` | 丢弃绑定（之后不能引用） | `var _ = 5` |
| `var (a, b) = e` | 元组解构 | `var (n, s) = (3, "z")` |
| `var x <- io` | IO bind：立刻执行动作并绑定结果 | `var line <- stdlib::readLine()` |
| `is Ctor(a, b)` | 模式绑定（只在 `if`/`when` 分支内） | `is Cons(h, t) -> h` |
| `{ a = 1, b = 2 => body }` | 块内顺序绑定（BindBlock） | `{ a = 1, b = 2 => a + b }` |
| `∃ a = 1 . P` | 存在见证语句 | `∃ x = 1 . x > 0` |

### `var` 绑定与遮蔽

```subl
fun main(): IO[Null] = do {
    var x = 1
    var x = x + 1
    print(toStr(x))
}
```

输出 `2`：第二个 `x` 是新绑定，只从它之后可见。

### 解构绑定

元组可以一次拆开：

```subl
var (n, s) = (3, "z")
```

模式匹配里的绑定（`is Cons(h, t)`、`is Point(x, y)`）是分支局部的：

```subl
fun firstOf(xs: List[Nat]): Nat = when(xs) {
    Nil -> 0
    is Cons(h, _) -> h
}
```

`_` 表示"匹配但不绑定"。绑定只在 `if (...)` 的条件里可用；写在条件外会报
`E-IS-BINDINGS-OUTSIDE-IF`。

### IO bind `<-`

`var x <- action` 要求 `action` 是 `IO[T]`（否则 `E-IO-EXPECTED`），
执行它并把 `T` 绑到 `x`。对比：

```subl
var line <- stdlib::readLine()   // 绑定读到的字符串
var action = stdlib::readLine()  // 绑定的是"动作"本身，还没执行
```

### 块内绑定（BindBlock）

在块里可以写 `{ a = 1, b = 2 => 表达式 }`：先依次绑定 `a`、`b`，再求表达式值：

```subl
fun useBindBlock(): Nat {
    { a = 1, b = 2 => a + b }
}
```

结果是 `3`。
