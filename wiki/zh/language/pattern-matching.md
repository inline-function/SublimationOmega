# 模式匹配

[English](../../en/language/pattern-matching.md) · [类型](types.md)

模式匹配用来回答「这个值是哪一种、里面装了什么」。有两个工具：
`when`（分支）和 `is`（测试 + 收窄）。

## `when`——对联合分支

```subl
fun classify(b: Bool): Str = when(b) {
    True -> "yes"
    False -> "no"
}
```

每条分支是 `模式 -> 表达式`。模式可以是：

| 模式 | 含义 |
|---|---|
| `True`、`Nil`、`OptNone` | 无字段的构造子 |
| `is Cons(h, t)` | 带字段的构造子，字段绑到 `h`、`t` |
| `is User(n)` | 绑定第一个字段 `n` |
| `_` | 通配符：匹配任何值（兜底分支） |
| 变量名 | 把整个值绑到该名字 |

```subl
fun listLength[T](xs: List[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> 1 + listLength(t)
}
```

**穷尽性是强制的。** 如果某个 `when` 存在没分支覆盖的值，编译会失败：
`E-NOT-EXHAUSTIVE`：

```subl
struct A
struct B
type AB = A | B

fun f(x: AB): Nat = when(x) { A -> 1 }   // 错误：缺 B
```

补上 `B` 分支，或加 `_` 兜底。

## 分支内的流式收窄

在 `is` 分支内部，编译器会*收窄*类型：对 `Shape` 匹配 `is Circle(r)`
之后，被判别的对象已知是 `Circle`，所以能取它的字段：

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> s.radius * s.radius * 3
    is Rect(w, h) -> s.width * s.height
}
```

（这个例子在 conformance 用例 `flow-narrowing` 中验证过。）

## `if (x is ...)`——测试并绑定

`is` 也能当测试用，带 if 式绑定：

```subl
fun main(): IO[Null] = do {
    var p: Any = P(1, 2)
    if (p is P(a, b)) {
        print(toStr(a + b))
    } else {
        print("no")
    }
}
```

`is` 的目标可以是：

- 构造子模式：`p is P(a, b)`、`t is (n: Nat, s: Str)`（元组）
- 类型名：`v is Nat`——收窄数字（注意 `Nat <: Int <: Rat`：
  `3.0 is Int` 为真，`3.5 is Int` 为假）
- trait 名：`s is Show`——运行时检查 witness 是否存在

`is` 引入的绑定**只能在 `if` 内部用**（否则 `E-IS-BINDINGS-OUTSIDE-IF`）。

## 对布尔和比较结果分支

`==` 的结果是 `Bool`，所以也可以对一个测试结果分支：

```subl
fun eqZero(x: Nat): Str = when(x == 0) {
    True -> "zero"
    False -> "nonzero"
}
```

## 带限定名的模式

构造子在别的模块里时，模式可以带模块限定：`stdlib::Cons(h, t)`。

## 易踩的坑

- **同一模式里绑定两次**：`E-DUPLICATE-PATTERN-BINDING`。
- **模式字段数不对**：`E-PATTERN-ARITY`。
- **模式类型不对**：`E-PATTERN-TYPE`。
- **不透明类型**没有模式：`E-OPAQUE-NO-PATTERN`。
- `if` 里 `is` 的绑定不会逃出 `if` 块。
