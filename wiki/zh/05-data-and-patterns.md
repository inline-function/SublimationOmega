# 数据与模式

[English](../en/05-data-and-patterns.md) | 中文

这一页讲怎么用 `struct`、联合和模式匹配来建模数据。语言没有继承，也没有可变的记录；数据一旦构造就不可变。

## 1. `struct`：有名字的记录

```subl
struct User(name: Str, age: Nat)

var u = User("alice", 30)
print(u.name)
```

- `struct` 是名义类型：字段相同的两个 struct 仍然是不同类型。
- 字段类型必须写。
- 构造用位置参数。
- 字段访问用 `.`。

没有字段的构造子：

```subl
struct Empty
var e = Empty()
```

## 2. 联合：几个构造子之一

```subl
struct Circle(r: Nat)
struct Rect(w: Nat, h: Nat)
type Shape = Circle | Rect
```

`Shape` 的值一定是 `Circle` 或 `Rect`，不会是别的。

联合可以带泛型：

```subl
struct NoValue
struct SomeValue[T](value: T)
type Option[T] = NoValue | SomeValue[T]
```

标准库的 `List`、`Option`、`Result` 都是这种形状。

联合可以递归：

```subl
struct Node(value: Nat, next: Tree)
struct Leaf
type Tree = Node | Leaf
```

字段可以引用后面才定义的类型；类型名会先统一注册。

联合也可以混合基础类型：

```subl
struct A(x: Nat)
type Value = A | Nat | Str
```

## 3. 用 `when` 拆开

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> 3 * r * r
    is Rect(w, h) -> w * h
}
```

- `is Ctor(...)` 匹配构造子并绑定字段。
- 字段按声明顺序绑定。
- 没有字段的构造子可以直接写名字，例如 `Nil`、`None`、`Leaf`。
- `_` 是通配。
- `else` 也是兜底。

嵌套：

```subl
struct Lit(value: Int)
struct Add(lhs: Expr, rhs: Expr)
struct Mul(lhs: Expr, rhs: Expr)
type Expr = Lit | Add | Mul

fun eval(e: Expr): Int = when(e) {
    is Lit(v) -> v
    is Add(a, b) -> eval(a) + eval(b)
    is Mul(a, b) -> eval(a) * eval(b)
}
```

## 4. 守卫

```subl
fun classify(n: Nat): Str = when(n) {
    0 -> "zero"
    x if x < 10 -> "small"
    _ -> "large"
}
```

守卫是额外条件。只有模式匹配并且守卫为真，才进入分支。

守卫里的绑定只在分支内可见。

## 5. 嵌套模式和元组模式

```subl
fun first(pair: (Nat, Str)): Nat = when(pair) {
    is (n, _) -> n
}
```

嵌套构造子：

```subl
when(x) {
    is stdlib::Cons(stdlib::SomeValue(v), _) -> v
    _ -> 0
}
```

元组也支持带组件类型的 `is` 模式：

```subl
var t = (3, "z")
when(t) {
    is (n: Nat, s: Str) -> print(s)
}
```

注意：组件类型只允许出现在 `is (a: T, b: U)` 这种元组模式里；`var` 解构、lambda 解构和 struct 的 `is` 模式不允许给组件写类型。

## 6. `is` 收窄

`if` 条件里的 `is` 会把变量收窄：

```subl
fun getName(x: Any): Str =
    if (x is User) x.name else "anonymous"
```

`when` 的分支里也会收窄：

```subl
fun asUser(x: Any): Str = when(x) {
    is User -> x.name
    _ -> "anonymous"
}
```

这对联合字段访问很有用：

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> s.r * s.r * 3
    is Rect(w, h) -> s.w * s.h
}
```

在 `Circle` 分支里，`s` 被收窄成 `Circle`，所以可以写 `s.r`。

`is` 也可以直接作为 Bool 表达式：

```subl
var b = x is User
```

但绑定形式（`x is User(name)`）只在 `if` 条件里有意义；在别处用会报 `E-IS-BINDINGS-OUTSIDE-IF`。

## 7. 穷尽性

对有限联合和 Bool，编译器要求 `when` 覆盖所有情况：

```subl
fun safeHead(xs: stdlib::List[Nat]): Nat = when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(h, _) -> h
}
```

少了构造子：

```subl
fun bad(xs: stdlib::List[Nat]): Nat = when(xs) {
    stdlib::Nil -> 0
}
```

报 `E-NOT-EXHAUSTIVE`。

Bool：

```subl
fun yesNo(b: Bool): Str = when(b) {
    True -> "yes"
    False -> "no"
}
```

`Nat`、`Int`、`Rat` 不是有限联合，通常需要 `_` 或 `else`：

```subl
fun label(n: Nat): Str = when(n) {
    0 -> "zero"
    1 -> "one"
    else -> "many"
}
```

带守卫的通配不算穷尽：

```subl
when(x) {
    _ if x > 0 -> 1
}
```

仍然可能报 `E-NOT-EXHAUSTIVE`，因为 `x <= 0` 没有覆盖。

## 8. `:>` 和 `->` 的区别

- `->` 后面是表达式。
- `:>` 后面是语句块。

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

`{ 1 }` 会被当成零参 lambda，通常会得到类型错误；同时会给出 `W-ARROW-BLOCK` 警告，提示你改用 `:>`。

## 9. 结构体约束

`struct` 可以在构造时要求一个命题：

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)
    ∴ n > 0
    print("ok")
}
```

构造 `Positive(n)` 时，编译器必须能证明 `n > 0`。不能证明就报 `E-CANNOT-PROVE`。

这让“合法值”在构造点就被检查，而不是等到使用时才发现。

## 10. trait 模式

trait 也可以作为 `is` 的目标。只有携带 witness 的值才会匹配：

```subl
trait Show { fun show(): Str }

struct User(name: Str)
fun User.show(): Str = self.name

fun describe(x: Any): Str = when(x) {
    is Show -> "show"
    else -> "no"
}
```

如果把 `User("a")` 显式上转成 `Show` 再传进来，会匹配；直接以 `Any` 传入的裸 `User` 没有 witness，不会匹配。这个区别在写通用容器时要留意。

## 11. 设计建议

- 用联合表示“几种可能”，不要用一堆 Bool 标志。
- 让非法状态无法构造：能写进 `struct` 约束的条件就写进去。
- 把递归位置放在构造子字段里，停机检查更容易通过。
- 给构造子起有意义的名字。
- 列表、选项、结果优先用标准库类型。
- `when` 分支尽量覆盖完整，不要依赖默认值。

## 12. 常见错误

| 错误 | 原因 |
|---|---|
| `E-PATTERN-TYPE` | 构造子不属于被匹配的联合 |
| `E-PATTERN-ARITY` | 构造子字段数量不对 |
| `E-NOT-EXHAUSTIVE` | 少分支，或守卫导致不覆盖 |
| `E-DUPLICATE-PATTERN-BINDING` | 同一模式重复绑定 |
| `E-DESTRUCTURE-ARITY` | 解构组件数量不对 |
| `E-DESTRUCTURE-TYPE` | 解构组件写了类型，或类型不允许 |
| `E-IS-BINDINGS-OUTSIDE-IF` | 在 `if` 条件外使用带绑定的 `is` |
| `E-CANNOT-PROVE` | 构造 struct 时约束无法证明 |