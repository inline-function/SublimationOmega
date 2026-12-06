# 类型

[English](../en/03-types.md) | 中文

Sublimation Omega 的类型系统很小，但有几个设计会直接影响你写代码的方式，尤其是数值和 `is`。

## 1. 基础类型

| 类型 | 含义 | 运行时表示 |
|---|---|---|
| `Nat` | 非负整数 | BigInt |
| `Int` | 有符号整数 | BigInt |
| `Rat` | 精确有理数 | 整数值为 BigInt，否则为分数 |
| `Str` | 字符串 | JavaScript string |
| `Bool` | 布尔 | boolean |
| `Null` | “没有有用值” | null |
| `Any` | 顶类型 | 任意值 |
| `Nothing` | 底类型 | 没有值 |

子类型关系：

```text
Nothing <: Nat <: Int <: Rat <: Any
Nothing <: Str <: Any
Nothing <: Bool <: Any
```

实际写代码时最常用的是：

- `Nat` 可以当 `Int` 用。
- `Int` 可以当 `Rat` 用。
- 所有类型都可以当 `Any` 用。
- `Nothing` 可以流向任何类型，但你构造不出它的值。

## 2. 数值和除法

先记住一句话：

> 没有整数期望时，`/` 返回 `Rat`；在期望 `Int` / `Nat` 的地方，`/` 是整除。

```subl
print(toStr(3 / 2))        // 3/2
print(toStr(3.0 / 2.0))    // 3/2
print(toStr(4.0 / 2.0))    // 2

fun idiv(a: Int, b: Int): Int = a / b
fun ndiv(a: Nat, b: Nat): Nat = a / b

print(toStr(idiv(3, 2)))   // 1
print(toStr(ndiv(3, 2)))   // 1
```

块体也遵守返回类型的期望：

```subl
fun integer(): Nat { 3 / 2 }   // 1
fun rational(): Rat { 3 / 2 }  // 3/2
```

这样设计的原因是：`3 / 2` 单独看最自然是 `3/2`，但在 `fun f(a: Int, b: Int): Int = a / b` 里，用户明确要整数结果，整除更符合预期。语言不为两种除法发明两个符号，而由期望类型决定。

`Rat` 是精确有理数，不是浮点数：

```subl
print(toStr(1.5 + 0.5))   // 2
print(toStr(1.5 * 0.5))   // 3/4
```

`toStr` 对有理数的输出是分数形式；整数值会省略分母。

## 3. `is` 是值感知的

对数值，`is` 不只看静态类型，还看运行时的值：

```subl
var whole: Rat = 3.0
var frac: Rat = 3.5
var pos: Int = 7
var neg: Int = 0 - 7

whole is Nat    // True
whole is Int    // True
frac is Int     // False
pos is Nat      // True
neg is Nat      // False
```

规则：

- 整数值的 `Rat` 可以 `is Int`。
- 非负的 `Int` 或整数值的 `Rat` 可以 `is Nat`。
- 非整数 `Rat` 只能是 `Rat`。

在 `if` / `when` 分支里，`is` 会把值收窄到目标类型：

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

顺序很重要：`Nat` 要写在 `Int` 前面；否则非负整数会先命中 `Int`。

## 4. 一个容易忽略的边界

`Nat` 是**静态类型**，不是每次减法后的运行时断言。

```subl
var n: Nat = 0
print(toStr(n - 1))   // 运行时会打印 -1
```

类型检查器不会为每个减法插入“结果必须非负”的运行时检查。写递归、范围或索引时，要自己保证 `n > 0`，或者用前件把这个假设写出来：

```subl
fun pred(n: Nat)<n > 0>: Nat = n - 1
```

这不是建议你依赖负数；相反，应该把 `Nat` 当接口约束，把真正的边界写进契约。

## 5. 元组

```subl
var pair = (1, "one")
var (n, s) = pair
```

类型写作：

```subl
(Nat, Str)
(Nat, Str, Bool)
```

元组至少两个元素。`()` 不是元组。

解构可以给整体写类型：

```subl
var (a, b): (Nat, Nat) = (1, 2)
```

不能给单个组件写类型。只有 `is` 元组模式允许组件标注：

```subl
when(pair) {
    is (n: Nat, s: Str) -> n
}
```

## 6. `struct` 是名义类型

```subl
struct Point(x: Nat, y: Nat)

var p = Point(1, 2)
print(toStr(p.x))
```

- `Point` 和另一个字段相同的 struct 不是同一个类型。
- 字段类型必须写。
- 构造用位置参数，没有具名参数。
- 字段访问用 `.`。

## 7. 联合

```subl
struct Circle(r: Nat)
struct Rect(w: Nat, h: Nat)
type Shape = Circle | Rect
```

`Shape` 的值要么是 `Circle`，要么是 `Rect`。使用时要 `when` 或 `is`：

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> 3 * r * r
    is Rect(w, h) -> w * h
}
```

联合可以递归：

```subl
struct Node(value: Nat, next: Tree)
struct Leaf
type Tree = Node | Leaf
```

联合也可以包含基础类型：

```subl
struct A(x: Nat)
type Value = A | Nat | Str
```

匹配时用 `is Nat`、`is Str` 或兜底。

## 8. 泛型

```subl
struct Box[T](value: T)

fun unbox[T](box: Box[T]): T = box.value
```

常用泛型类型：

```subl
stdlib::List[T]
stdlib::Option[T]
stdlib::Result[T, E]
stdlib::Map[K, V]
stdlib::Pair[A, B]
```

类型别名：

```subl
type IntList = stdlib::List[Int]
type Handler = (Nat) => Nat
```

类型参数通常可以从参数或期望返回类型推断：

```subl
var b = Box(42)                 // Box[Nat]
var c: Box[Str] = Box("hi")
```

空泛型容器没有足够信息，必须写类型：

```subl
var empty: stdlib::List[Nat] = stdlib::Nil
var none: stdlib::Option[Str] = stdlib::none()
```

第二个例子仍然显式写出了 `Option[Str]`，因为 `none()` 自己不知道 `T`。

## 9. `trait` 是接口

```subl
trait Show {
    fun show(): Str
}

struct User(name: Str)
fun User.show(): Str = self.name

fun printIt(x: Show): IO[Null] = print(x.show())
```

值可以上转成 trait 类型：

```subl
var x: Show = User("alice")
print(x.show())
```

trait 值在运行时携带 witness（成员函数表）。它不是继承，也没有子类。详见[函数与 trait](04-functions.md)。

## 10. 类型推断的边界

推断通常能处理：

- `var x = ...`
- 有期望函数类型的 lambda 参数
- 泛型函数和构造子的常见情况
- `Ok(...)`、`Cons(...)`、`Box(...)`

推断不能处理或容易失败：

- 空泛型容器：`none()` 没有上下文时不知道 `T`
- 递归函数的返回类型：必须显式写
- 复杂高阶函数：建议写 lambda 参数类型
- 没有类型信息的构造子：写显式类型实参

遇到 `E-CANNOT-INFER` 或 `E-TYPE-MISMATCH`，先补**最小**类型标注，不要一次补满。

## 11. 常见类型错误

| 错误 | 典型原因 |
|---|---|
| `E-TYPE-MISMATCH` | 返回类型、参数或分支类型不一致 |
| `E-CANNOT-INFER` | 泛型没有足够信息 |
| `E-NOT-EXHAUSTIVE` | `when` 少了构造子或兜底 |
| `E-PATTERN-TYPE` | 构造子不属于被匹配的联合 |
| `E-DESTRUCTURE-TYPE` | 解构组件写了类型 |
| `E-QUALIFIED-DOT` | 模块限定用了 `.` |
| `E-HKT-UNSUPPORTED` | 写了高阶类型构造子 `F[_]` |
| `E-RANK-N-UNSUPPORTED` | 在类型里写了 `forall` |