# 语法

[English](../en/02-syntax.md) | 中文

这一页讲“代码长什么样”。不追求形式化定义，只讲写程序时真正会用到的部分。

## 1. 文件里有什么

普通 `.subl` 文件的顶层只能放声明：

- `struct`
- `type`
- `trait`
- `fun`
- `@theorem fun`
- `axiom`

普通语句不能直接出现在顶层。想让一串语句成为程序，把它们放进 `main` 的函数体，或者使用脚本文件 `.subs`。

`.subs` 会把顶层语句自动包成一个 `main`：

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

用 `.subs` 时，编译入口仍然传项目目录或这个脚本文件。

## 2. 注释

```subl
// 单行注释

/* 块注释
   可以跨行 */
```

块注释不嵌套。

## 3. 字面量

```subl
42          // Nat
3.5         // Rat
"hello"     // Str
True        // Bool
False
```

几个容易踩的点：

- **没有一元负号。** `-7` 不是合法表达式；写 `0 - 7`。
- **没有 `%` 运算符。** 取模用 `stdlib::modNat`。
- **`Null` 是类型，不是常用字面量。** 空块或返回 `IO[Null]` 的动作会产生 `Null` 值。
- 字符串用双引号，支持 `\n`、`\t`、`\r`、`\"`、`\\`、`\$`。没有字符串插值；拼接用 `stdlib::strConcat` 或 `toStr`。
- 小数必须写成 `0.5`，不能写 `.5`。

## 4. 变量

```subl
var x = 1
var y: Nat = 2
```

- `var` 只绑定一次，没有赋值。
- 类型标注通常可以省略，编译器会推断。
- 同一作用域可以重新绑定同名变量，新绑定遮蔽旧绑定：

```subl
var x = 1
var x = "now a string"
```

- `_` 可以用来丢弃一个值：

```subl
var _ = 99
```

解构：

```subl
var pair = (1, "one")
var (n, s) = pair

struct Point(x: Nat, y: Nat)
var p = Point(3, 4)
var (a, b) = p
```

解构时可以在整个模式后面写类型，但**不能**给单个组件写类型：

```subl
var (a, b): (Nat, Nat) = (1, 2)   // 可以
// var (a: Nat, b: Nat) = ...     // E-DESTRUCTURE-TYPE
```

## 5. 函数

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

规则：

- 参数必须写类型。
- 返回类型必须写。
- 函数体可以是 `=` 后面的表达式，也可以是块。
- 块的值是最后一个表达式；空块的值是 `Null`。

```subl
fun clampToTen(n: Nat): Nat {
    var capped = if (n > 10) 10 else n
    capped
}
```

入口：

```subl
fun main(): IO[Null] = do {
    print("hello")
}
```

`main` 必须返回 `IO[Null]`。

## 6. 表达式和运算符

常见表达式：

```subl
1 + 2 * 3
if (x > 0) x else 0 - x
when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(h, t) -> 1 + length(t)
}
f(1, 2)
items.map({ x => x + 1 })
```

优先级从低到高：

| 优先级 | 运算符 | 说明 |
|---|---|---|
| 1 | `\|\|` | 逻辑或 |
| 2 | `&&` | 逻辑与 |
| 3 | `==` `!=` | 相等 |
| 4 | `<` `<=` `>` `>=` `is` `..` | 比较、类型测试、范围 |
| 5 | `+` `-` | 加减 |
| 6 | `*` `/` | 乘除 |
| 最高 | 调用、字段、方法 | `f(x)`、`p.x`、`xs.map(...)` |

例子：

```subl
1 + 2 * 3       // 7
(1 + 2) * 3     // 9
1 + 1..3 * 2    // 2..6
```

`1 + 1..3 * 2` 的两个端点分别是 `1 + 1` 和 `3 * 2`，结果是 `[2, 3, 4, 5, 6]`。

没有一元 `-`，所以负数写成 `0 - n`。`0 - 7` 会推断成 `Int`。

## 7. `if`

```subl
if (cond) thenExpr else elseExpr
```

分支可以是表达式或块：

```subl
fun sign(n: Int): Str =
    if (n > 0) "positive"
    else if (n < 0) "negative"
    else "zero"
```

没有 `else` 时，结果类型必须是 `Null`：

```subl
if (n > 0) { var _ = n }
```

`if` 条件里可以用 `is` 绑定变量：

```subl
if (x is stdlib::Cons(head, tail)) {
    print(toStr(head))
}
```

绑定只在 `then` 分支里可见。

## 8. `when`

```subl
when(value) {
    0 -> "zero"
    is stdlib::Cons(head, tail) -> "cons"
    _ -> "other"
}
```

模式可以是：

- 字面量：`0`、`"ok"`、`True`
- 构造子：`is stdlib::Cons(h, t)`、`stdlib::Nil`、`None`
- 解构：`is Point(x, y)`
- 元组：`is (a, b)` 或 `is (a: Nat, b: Str)`
- 绑定/通配：`x`、`_`
- 守卫：`x if x > 0 -> ...`
- `else`：等价于兜底分支

分支体写在同一行，或者用 `:>` 块：

```subl
when(x) {
    0 :> {
        print("zero")
        0
    }
    _ -> 1
}
```

对 Bool 和简单联合，编译器会检查穷尽性。少了分支会报 `E-NOT-EXHAUSTIVE`。

## 9. `->` 和 `:>`

- `->` 后面是一个表达式。
- `:>` 后面是一个语句块。

```subl
when(x) {
    0 :> {
        var y = 1
        y + 1
    }
    _ -> 0
}
```

如果你写：

```subl
0 -> {
    1
}
```

`{ 1 }` 会被解析成零参 lambda，通常会得到类型错误；同时给出 `W-ARROW-BLOCK` 警告，提示改用 `:>`。

## 10. 范围

```subl
1..10        // [1, 2, ..., 10]
1..1         // [1]
5..1         // []
1 + 1..3 * 2 // [2, 3, 4, 5, 6]
```

规则：

- 两端都是 `Nat`，包含端点。
- `start > end` 时得到空列表。
- 结果是 `stdlib::List[Nat]`，不是惰性序列。
- 会降级成 `stdlib::range(start, end)`，所以必须挂载标准库。

## 11. 元组和 lambda

```subl
var p = (1, "one")
var (n, s) = p

var inc = { x => x + 1 }
var add = { a, b => a + b }
var zero = { 7 }
```

- 元组至少两个元素。
- lambda 参数类型通常可以省略，由上下文推断。
- 期望类型是一元函数时，`$` 表示隐式参数：

```subl
stdlib::listMap(1..3, { $ + 1 })
```

在普通函数契约里，`$` 表示返回值；两者的区分看上下文。

### 尾随 lambda

如果最后一个参数是函数，可以把 lambda 写在小括号后面：

```subl
var nonzero = xs.filter { $ != 0 }
var doubled = xs.map { x: Nat => x * 2 }
var filtered = stdlib::listFilter(xs) { x: Nat => x != 0 }
```

规则：

- `f { ... }` 等价于 `f({ ... })`，适用于只有一个 lambda 参数的情况。
- `f(args) { ... }` 把 lambda 作为最后一个参数。
- `receiver.method { ... }` 和 `receiver.method(args) { ... }` 同理。
- 花括号必须和调用在同一逻辑行；换行后的大括号仍按普通块/语句处理。
- `with(x) { ... }`、`x.run { ... }`、`x.apply { ... }` 是另外的专用语法，不是通用尾随 lambda。

## 12. 调用、字段、方法

```subl
add(1, 2)
point.x
items.map({ x => x + 1 })
```

模块限定用 `::`：

```subl
stdlib::listLength(xs)
tool::math::double(3)
```

`.` 用于字段和方法，`::` 用于模块。写成 `stdlib.listLength` 会报 `E-QUALIFIED-DOT`。

## 13. 尾随逗号和换行

这些位置允许尾随逗号：

```subl
fun f(
    a: Nat,
    b: Nat,
): Nat = a + b

struct Point(
    x: Nat,
    y: Nat,
)

var xs = stdlib::Cons(1, stdlib::Cons(2, stdlib::Nil),)
```

语句通常用换行分隔，也可以用 `;`。`when` 的分支之间必须有换行或 `;`。`->` 后不能直接换行；要么写在同一行，要么用 `:>`。

## 14. 常见语法坑

| 现象 | 原因 | 修复 |
|---|---|---|
| `E-PARSE-EXPECTED-EXPR` | `->` 后换了行 | 写在同一行，或改用 `:>` |
| `E-PARSE-EXPECTED-SEPARATOR` | `when` 分支之间没有换行/`;` | 补换行或 `;` |
| `E-PARSE-EXPECTED-IDENT` | 参数表少了/多了逗号 | 检查参数表 |
| `W-ARROW-BLOCK` | 把 `-> { ... }` 当语句块 | 改成 `:> { ... }` |
| `E-QUALIFIED-DOT` | 写了 `stdlib.foo` | 改成 `stdlib::foo` |
| `E-PARSE-EXPECTED-EXPR` | 写了 `-7` | 改成 `0 - 7` |
| `E-PARSE-EXPECTED-RPAREN` | 写了 `7 % 2` | 用 `stdlib::modNat(7, 2)` |