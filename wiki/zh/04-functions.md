# 函数、lambda、递归与 trait

[English](../en/04-functions.md) | 中文

这一页把“怎么定义和组合行为”讲清楚：普通函数、lambda、局部函数、递归、泛型、扩展函数和 trait。

## 1. 普通函数

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

规则：

- 参数必须写类型。
- 返回类型必须写。
- 函数体可以是 `=` 表达式，也可以是块。
- 顶层函数默认是纯函数；有副作用的函数返回 `IO[T]`。

块体：

```subl
fun clampToTen(n: Nat): Nat {
    var capped = if (n > 10) 10 else n
    capped
}
```

块的值是最后一个表达式。没有最后表达式时，块的值是 `Null`。

## 2. 入口函数

```subl
fun main(): IO[Null] = do {
    print("hello")
}
```

`main` 是入口，类型必须是 `IO[Null]`。`do` 把多个 `IO` 动作串起来。

如果是 `.subs` 脚本，顶层语句会自动成为 `main`：

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

## 3. lambda

```subl
var inc = { x => x + 1 }
var add = { a, b => a + b }
var zero = { 7 }
```

带类型也可以：

```subl
var inc = { x: Nat => x + 1 }
```

零参 lambda 写成 `{ 7 }`，调用是 `zero()`。

lambda 参数类型通常可以省略，前提是上下文能提供期望类型：

```subl
stdlib::listMap(1..3, { x => x * x })
```

期望类型是一元函数时，`$` 是隐式参数：

```subl
stdlib::listMap(1..3, { $ + 1 })
```

这里的 `$` 等价于 `{ x => x + 1 }` 里的 `x`。注意：在函数契约里，`$` 表示返回值；具体含义由上下文决定。

尾随 lambda 可以省略只包含 lambda 的小括号：

```subl
fun go(f: () => Nat): Nat = f()
fun applyOne(x: Nat, f: (Nat) => Nat): Nat = f(x)

fun main(): IO[Null] = do {
    print(toStr(go { 42 }))
    print(toStr(applyOne(3) { x => x + 1 }))
}
```

输出：

```text
42
4
```

泛型 lambda 可以显式写类型参数：

```subl
var id = { [T] x: T => x }
print(id[Str]("omega"))
print(toStr(id[Nat](7)))
```

日常代码很少需要这种写法，但它在高阶函数里偶尔有用。

## 4. 局部函数

块里可以定义普通函数：

```subl
fun main(): IO[Null] {
    fun twice(x: Nat): Nat = x + x
    print(toStr(twice(3)))
}
```

局部函数可以捕获外层变量：

```subl
fun main(): IO[Null] = do {
    var base = 10
    fun addBase(x: Nat): Nat = x + base
    print(toStr(addBase(5)))
}
```

局部函数也可以递归，但同样要满足停机检查。

## 5. 递归和停机

语言要求所有函数都停机。递归必须让某个参数在结构上变小：

```subl
fun sumTo(n: Nat): Nat =
    if (n == 0) 0 else n + sumTo(n - 1)

fun length[T](xs: stdlib::List[T]): Nat = when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(_, tail) -> 1 + length(tail)
}
```

编译器会检查：

- `n - 1` 比 `n` 小。
- `tail` 是 `Cons` 的字段，比 `xs` 小。

不能这样写：

```subl
fun bad(n: Nat): Nat = bad(n)          // E-NOT-TERMINATING
fun bad2(n: Nat): Nat = bad2(n + 1)    // E-NOT-TERMINATING
```

互递归也支持，但每条递归边都要有递减：

```subl
fun even(n: Nat): Bool = if (n == 0) True else odd(n - 1)
fun odd(n: Nat): Bool = if (n == 0) False else even(n - 1)
```

如果算法本身不是结构递归，可以显式加一个递减的 fuel：

```subl
fun loop(n: Nat, fuel: Nat): Nat =
    if (fuel == 0) n else loop(n, fuel - 1)
```

fuel 为 0 时直接返回，不继续递归；编译器能看到它递减。

## 6. 泛型

```subl
fun identity[T](x: T): T = x
```

显式实例化：

```subl
identity[Nat](1)
```

大多数时候可以推断：

```subl
identity(1)          // T = Nat
identity("hello")    // T = Str
```

泛型结构体：

```subl
struct Box[T](value: T)

fun unbox[T](b: Box[T]): T = b.value
```

构造子的类型参数可以从参数或期望类型推断：

```subl
var b = Box(42)
var c: Box[Str] = Box("hi")
```

有些类型参数完全不出现在参数里，只能从期望返回类型推断：

```subl
struct Phantom[T]

fun phantom[T](): Phantom[T] = Phantom()

var p: Phantom[Nat] = phantom()
```

如果上下文仍然没有信息，就会报 `E-CANNOT-INFER`。这时写显式类型实参或标注变量。

## 7. 约束

```subl
fun showIt[T: Show](x: T): Str = x.show()
```

`T: Show` 表示调用点必须能提供 `Show` 的 witness：

```subl
struct User(name: Str)
fun User.show(): Str = self.name

showIt(User("alice"))
```

也可以约束到带参数的 trait：

```subl
trait Container[T] {
    fun get(): T
}

fun pick[T, U: Container[T]](u: U): T = u.get()
```

## 8. 扩展函数

扩展函数把方法挂到某个类型上：

```subl
struct Point(x: Nat, y: Nat)

fun Point.sum(): Nat = self.x + self.y
```

`self` 是接收者。调用：

```subl
Point(1, 2).sum()
```

泛型接收者需要把接收者的类型参数也写在方法名后面：

```subl
struct Box[T](value: T)

fun Box[T].get[T](): T = self.value
```

这里第二个 `[T]` 不是多余的，它把接收者的 `T` 带进方法作用域。标准库里的写法也是同样的形状，例如 `fun List[T].map[T, U](...)`。

扩展函数也可以是局部的：

```subl
struct User(name: Str)

trait Show { fun show(): Str }

fun main(): IO[Null] {
    fun User.show(): Str = self.name
    var u: Show = User("alice")
    print(u.show())
}
```

## 9. trait

trait 描述“能做什么”：

```subl
trait Area {
    fun area(): Nat
}

struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

struct Rect(w: Nat, h: Nat)
fun Rect.area(): Nat = self.w * self.h

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

上转：

```subl
var shape: Area = Rect(2, 5)
print(toStr(shape.area()))
```

要点：

- trait 成员由可见的扩展函数实现。
- 值上转成 trait 类型时携带 witness（成员函数表）。
- 调用 trait 成员时按 witness 派发。
- 不是继承，没有子类。

trait 可以继承：

```subl
trait Show {
    fun show(): Str
}

trait Ordered: Show {
    fun rank(): Nat
}

struct User(name: Str)
fun User.show(): Str = self.name
fun User.rank(): Nat = 1

fun describe[T: Ordered](x: T): Str = x.show()
```

`Ordered` 的实现必须同时提供 `Show` 的成员。

trait 也可以带类型参数：

```subl
trait Eq[T] {
    fun eq(other: T): Bool
}
```

## 10. `with` / `run` / `apply`

这三个写法用来避免重复写接收者：

```subl
struct User(name: Str)

fun main(): IO[Null] {
    var u = User("alice")
    print(with(u) { self.name })
}
```

```subl
fun main(): IO[Null] {
    print(toStr(7.run { self * 2 }))
}
```

```subl
struct Box(n: Nat)

fun main(): IO[Null] {
    var b = Box(3)
    var c = b.apply { self.n }
    print(toStr(c.n))
}
```

区别：

- `with(value) { ... }`：在 `value` 上执行块，返回块的结果。
- `value.run { ... }`：同上，链式写法。
- `value.apply { ... }`：执行块，但返回 `value` 本身。

## 11. 函数值

函数可以赋给变量、作为参数、作为返回值：

```subl
fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))

var inc: (Nat) => Nat = { x => x + 1 }
print(toStr(applyTwice(inc, 3)))
```

函数类型也可以带契约：

```subl
type Checked = (Nat)<$1 > 0> => Nat<$ > 0>
```

这表示参数必须大于 0，返回值也大于 0。详见[契约](06-contracts.md)。

## 12. 常见错误

| 错误 | 原因 |
|---|---|
| `E-NOT-TERMINATING` | 递归没有递减参数 |
| `E-CANNOT-INFER` | 泛型参数没有信息 |
| `E-TRAIT-NOT-SATISFIED` | 类型没有实现 trait |
| `E-TRAIT-UNKNOWN` | trait 名字不存在 |
| `E-NAME-UNKNOWN` | 函数/变量未定义或模块未限定 |
| `E-TYPE-MISMATCH` | 参数或返回值类型不符 |
| `E-AMBIGUOUS-EXTENSION` | 同一类型有多个同名扩展候选 |