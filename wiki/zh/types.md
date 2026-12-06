# 类型

[English](../en/types.md) | 中文

Sublimation Omega 拥有一个小而稳定的类型系统：原始类型、名义结构体、联合、元组、函数类型、
trait 类型以及 `IO[T]`。类型检查与证明检查是一遍完成的：后置条件可以精化返回类型，分支条件
可以收窄被检查值。

## 原始类型

| 类型 | 值 | 运行时表示 |
|---|---|---|
| `Nat` | 非负整数 | BigInt |
| `Int` | 有符号整数 | BigInt |
| `Rat` | 精确有理数 | 整数值时为 BigInt，否则为精确分数对象 |
| `Str` | UTF-8 字符串 | JavaScript string |
| `Bool` | `True`、`False` | JavaScript boolean |
| `Null` | `Null` | `null` |
| `Any` | 所有值 | any |
| `Nothing` | 无值 | unreachable |

`Bool` 的表面定义是 `type Bool = True | False`。编译器将其保持为原始类型，但接受该表面声明
以及 `True` / `False` 模式。

`Any` 是顶类型。每个值都可以赋给 `Any`，但 `Any` 不暴露任何操作：使用前必须先收窄。
`Nothing` 是底类型：对每个 `T` 都有 `Nothing <: T`。

## 子类型

稳定的子类型关系是：

```text
Nat <: Int <: Rat
A <: A | B
S <: T                if S satisfies trait T in the current scope
Nothing <: T <: Any
```

子类型是稳定的：除[下文](#value-aware-is)描述的值感知数值测试外，它不依赖运行时值。
函数类型在参数上是逆变的，在结果上是协变的。`IO[T]` 是协变的。名义泛型类型从其字段推断变构：

- 当 `Box[T]` 只返回 `T` 时，`Box[Nat] <: Box[Int]`（协变）；
- 当 `Consumer[T]` 只接受 `T` 时，`Consumer[Int] <: Consumer[Nat]`（逆变）；
- 既接受又返回 `T` 的类型是不变的，实例化不匹配时会报告 `E-TYPE-MISMATCH`。

隐式上转发生在函数实参、`var` 绑定、返回值、`if`/`when` 分支以及 `var x <- action` 绑定处。
这包括联合成员与 trait 见证。

### 联合归一化

联合在声明时与替换时都会被归一化：

- 嵌套联合被展平；
- 重复项被移除；
- 稳定子类型被吸收：`Nat | Int` 变为 `Int`；
- `Any | T` 变为 `Any`；
- `Nothing | T` 变为 `T`；
- 空联合是 `Nothing`。

Trait 成员**不会**被吸收，因为 trait 满足关系依赖作用域：`Show | Eq` 保留两个成员。

<a id="numbers"></a>

## 数值

### 字面量与推断

数值字面量是 `Nat` 或 `Rat`：

```subl
var n = 42        // Nat
var r = 1.5       // Rat
var i: Int = 7    // Nat literal upcast to Int
```

没有单独的 `Int` 字面量语法。负表达式使用减法：

```subl
var neg: Int = 0 - 7
```

期望类型驱动字面量与运算的类型。例如，`Nat` 参数位置接受 `42`；`Int` 位置通过子类型也接受它。

### 除法 `/`

`/` 是**上下文相关**的：

- 没有整数期望时，它产生 `Rat` 并使用有理数除法：`3 / 2` 为 `3/2`（1.5）。
- 在期望 `Int` 或 `Nat` 的上下文中，整数操作数使用整除：`3 / 2` 为 `1`。

一致性用例 [`numeric-is-narrowing`](../../tests/conformance/cases/numeric-is-narrowing/main.subl)
同时检验了这两种情况：

```subl
fun idiv(a: Int, b: Int): Int = a / b
fun ndiv(a: Nat, b: Nat): Nat = a / b

fun blockInteger(): Nat { 3 / 2 }
fun blockRational(): Rat { 3 / 2 }

fun main(): IO[Null] = do {
    print(toStr(3 / 2))          // 3/2
    print(toStr(idiv(3, 2)))     // 1
    print(toStr(ndiv(3, 2)))     // 1
    print(toStr(blockInteger())) // 1
    print(toStr(blockRational()))// 3/2
}
```

当结果类型是 `Rat` 时，`Rat` 除法使用精确有理数语义：

```subl
print(toStr(3.0 / 2.0))  // 3/2
print(toStr(4.0 / 2.0))  // 2
```

整数值的 `Rat` 在运行时表示为 BigInt。这就是 `4.0 / 2.0` 打印 `2` 而不是 `2/1`，
而 `3.0 / 2.0` 打印 `3/2` 的原因。算术与比较的覆盖见
[`rat-ops`](../../tests/conformance/cases/rat-ops/main.subl)。

如果需要显式使用整除，请给函数 `Int` 或 `Nat` 返回类型（或注解一个 `var`）：

```subl
fun average(a: Nat, b: Nat): Nat = (a + b) / 2
```

### 精确算术

`Rat` 是精确的，不是浮点数。加法、减法、乘法、除法、比较与 `toStr` 都走有理数运行时。
这正是证明器能从 `0 < r < 1` 推理出 `r + r < 2` 的原因；参见
[线性算术](../../examples/proofs/linear-arithmetic/main.subl)。

<a id="value-aware-is"></a>

## 值感知的 `is`

对数值类型，`is` 是**值测试**，而不只是静态类型测试：

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

规则是：

- 整数值的 `Rat`（分母为 1）是 `Int`；
- 非负的 `Int` 或整数值的 `Rat` 是 `Nat`；
- 非整数值的 `Rat` 只是 `Rat`。

因此：

```subl
print(if (3.0 is Nat) "yes" else "no")   // yes
print(if (3.0 is Int) "yes" else "no")   // yes
print(if (3.5 is Int) "yes" else "no")   // no
print(if ((0 - 3) is Nat) "yes" else "no") // no
```

由于 `when` 采用第一个匹配的分支，请按从最具体到最宽泛的顺序排列数值分支：
先是 `is Nat`，然后是 `is Int`，最后是 `_` 或 `is Rat`。

`is` 还会对构造子、联合与 trait 执行运行时测试：

```subl
if (value is Cons(head, tail)) { ... }  // constructor test + field binding
if (x is Nat) { ... }                   // value test + narrowing
if (x is Show) { x.show() }             // witness test
var ok = x is (Nat, Str)                // tuple test
```

类型测试会在分支内收窄被检查值。例如，在 `if (x is Nat)` 中，then 分支看到 `x : Nat`；
在 `when` 分支 `is Cons(h, t)` 中，被检查值被收窄为 `Cons`。

## 结构体

```subl
struct User(name: Str, age: Nat)
struct Leaf
```

`struct` 声明一个同名的名义构造子。字段用 `.` 访问：

```subl
var u = User("ada", 36)
print(u.name)
print(toStr(u.age))
```

结构体是不可变的。方法不在结构体内部声明；它们是扩展函数：

```subl
fun User.greeting(): Str = stdlib::strConcat("hi ", self.name)
```

结构体可以携带在构造时检查的后置条件：

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)   // requires n > 0
    ∴ n > 0               // the fact is injected
    print("ok")
}
```

参见[契约](contracts.md#struct-constraints)。

<a id="unions"></a>

## 联合

```subl
struct Ok[T](value: T)
struct Err[E](error: E)
type Result[T, E] = Ok[T] | Err[E]
```

联合是一种名义类型，其成员是构造子或其他类型。使用成员特有的字段或方法之前，必须先收窄联合：

```subl
fun getOr[T, E](r: Result[T, E], d: T): T = when(r) {
    is Ok(v) -> v
    is Err(_) -> d
}
```

联合可以包含原始类型：

```subl
type Value = Nat | Str | Bool

fun kind(v: Value): Str = when(v) {
    is Nat -> "nat"
    is Str -> "str"
    is Bool -> "bool"
}
```

`when` 的穷尽性同时统计构造子分支与类型分支。匹配一个不是成员的类型是 `E-PATTERN-TYPE`。

### 泛型联合与别名

```subl
type Option[T] = NoValue | SomeValue[T]
type Pair[T] = Box[T]
```

别名是透明的，可以前向引用；别名环是 `E-ALIAS-CYCLE`。泛型类型参数从构造子实参与期望类型推断。

## 元组

元组类型至少需要两个组件：

```subl
var t: (Nat, Str) = (1, "a")
var (n, s) = t
```

元组是结构化的，可以在 `var`、lambda 参数与 `is` 模式中解构：

```subl
fun swap(t: (Nat, Str)): (Str, Nat) {
    var (n, s) = t
    (s, n)
}
```

`(T)` 是分组，不是单元素元组。元组测试写作 `x is (Nat, Str)`；解构测试是
`x is (n: Nat, s: Str)`。

## 函数与契约作为类型

函数类型使用 `=>`：

```subl
(Nat) => Nat
(Nat, Str) => Bool
() => Null
T.(A) => B          // receiver function type; equivalent to (T, A) => B
```

函数类型可以携带契约：

```subl
(Nat)<$1 > 0> => Nat<$ > 0>
```

具有相同契约的函数值可以赋给这样的类型。契约兼容性按位置检查，不匹配是
`E-TYPE-MISMATCH`。参见[契约](contracts.md#function-type-contracts)。

`IO[T]` 是内置类型构造子：

```subl
IO[Null]
IO[Str]
IO[Result[Str, Str]]
```

## Trait

Trait 是结构化接口。没有 `impl`；当当前作用域拥有所有成员的扩展函数时，一个类型就满足该 trait：

```subl
trait Area { fun area(): Nat }

struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

上转为 trait 类型的值携带一个**见证**（成员函数的字典）：

```subl
var shape: Area = Circle(2)
print(toStr(shape.area()))
```

Trait 可以是泛型的（`trait Eq[T]`）、继承其他 trait（`trait NatEcho: Echo[Nat]`），
并出现在联合中（`Show | Eq`）。`is Show` 在运行时检查见证集合。完整模型参见
[函数](functions.md#traits-and-witnesses)。

## 你会遇到的类型错误

| 代码 | 含义 |
|---|---|
| `E-TYPE-MISMATCH` | 操作数、分支、实参或返回类型不匹配 |
| `E-TYPE-UNKNOWN` | 命名类型不在作用域内 |
| 带泛型实参的 `E-TYPE-MISMATCH` | 例如 `Box[Nat]` 与 `Box[Str]`；消息会打印实例化 |
| `E-GENERIC-ARITY` | 类型实参数量错误 |
| `E-ARITY` | 向非泛型函数提供类型实参 |
| `E-CANNOT-INFER` | 无法从上下文推断类型参数 |
| `E-ALIAS-CYCLE` | 循环类型别名 |
| `E-UNION-MEMBER` | 无效的联合成员声明 |
| `E-PATTERN-TYPE` | 类型分支不是被检查联合的成员 |

对于实际上属于语法或证明错误的诊断，参见[局限](limitations.md#troubleshooting)。