# 函数

[English](../en/functions.md) | 中文

函数是纯的、总的且不可变的。函数可以是顶层声明、块内的局部声明、lambda、扩展方法，
或 trait 成员签名。

## 声明

```subl
fun add(a: Nat, b: Nat): Nat = a + b

fun greet(name: Str): Str {
    var prefix = "Hello, "
    stdlib::strConcat(prefix, name)
}
```

语法：

```text
fun [typeParams] [receiver] name [typeParams] ( params ) [ <pre> ]
    [ : returnType [ <post> ] | : <post> ]
    ( = expression | block )
```

- 参数类型是必需的；参数名是局部绑定。
- 函数体要么是 `= expression`，要么是块 `{ ... }`。
- 块的值是其最后一个表达式；没有则值为 `Null`。
- 没有提前 `return`，也没有赋值。
- 调用是位置式的；没有命名实参，也没有重载。
- 非泛型函数拒绝类型实参，并给出 `E-ARITY`。

### 定义等式

单表达式体 `= e` 会为证明器注册自然定义等式

```text
∀ parameters. f(parameters) = e
```

块体不会。这就是许多对证明友好的函数即使很短也用 `=` 编写的原因：

```subl
fun double(n: Nat): Nat = n + n
```

证明器可以把 `double(3)` 展开为 `3 + 3`。块体 `{ n + n }` 不会获得这个自动等式。
参见[证明器](prover.md#definitional-equality)。

## 递归与停机

每个函数都必须通过 size-change/结构递归检查。检查器接受这样的调用：某个实参在结构上小于
对应的参数：

```subl
fun countdown(n: Nat): Nat =
    if (n == 0) 0 else countdown(n - 1)

struct Nil
struct Cons(head: Nat, tail: List)
type List = Nil | Cons

fun total(xs: List): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> h + total(t)
}
```

被接受的递减包括：

- `Nat` 上的 `n - k`；
- 构造子字段，例如从 `is Cons(h, t)` 中得到的 `t`；
- 字段投影，例如从 `is Node(n)` 中得到的 `n.next`。

不被接受：

```subl
fun loop(n: Nat): Nat = loop(n)            // E-NOT-TERMINATING

fun f(n: Nat, m: Nat): Nat =
    if (n == 0) 0 else f(m, n)             // E-NOT-TERMINATING: swapped args
```

没有 `unchecked` 逃生通道。诊断是 `E-NOT-TERMINATING`。

### 互递归

顶层与局部的互递归函数会被分组为强连通分量。**每条**递归边都必须有一个结构递减的实参，
并按参数位置匹配：

```subl
fun evenDepth(t: Tree): Bool = when(t) {
    Leaf -> True
    is Node(_, n) -> oddDepth(n)
}

fun oddDepth(t: Tree): Bool = when(t) {
    Leaf -> False
    is Node(_, n) -> evenDepth(n)
}
```

示例 [`mutual`](../../examples/mutual/main.subl) 就是以这种方式检查的。如果递减实参仍然传给
对应的参数，则允许重排参数：

```subl
fun a(n: Nat, fuel: Nat): Nat =
    if (fuel == 0) n else b(fuel - 1, n)

fun b(fuel: Nat, n: Nat): Nat =
    if (fuel == 0) n else a(n, fuel - 1)
```

但没有任何递减边的环会失败：

```subl
fun f(n: Nat): Nat = if (n == 0) { 0 } else { g(n) }
fun g(n: Nat): Nat = if (n == 0) { 0 } else { f(n - 1) }
// E-NOT-TERMINATING: the f -> g edge does not decrease
```

通过函数值发起的调用不会被当作结构递归调用；高阶递归不在 v1 的停机片段内。

### 局部函数

块可以声明局部函数：

```subl
fun main(): IO[Null] = do {
    fun pin(n: Nat)<n > 0>: Nat<n ∈ pinned> {
        axiom n ∈ pinned
        n
    }

    var k = 2
    var v = pin(k)
    ∴ k ∈ pinned
    print(toStr(v))
}
```

局部函数：

- 可以捕获外层绑定；
- 可以作为值传递；
- 在整个外围块内可见（被提升），因此可以在声明之前使用；
- 支持前置条件/后置条件；
- 支持互递归，规则与顶层函数的 size-change 相同。

## 泛型

类型参数位于函数名之前：

```subl
fun identity[T](x: T): T = x

fun pair[A, B](a: A, b: B): Pair[A, B] = Pair(a, b)
```

它们从实参与期望返回类型推断：

```subl
print(identity("hi"))          // T = Str
var n: Nat = identity(3)       // T = Nat from expected type
```

允许显式实例化：

```subl
print(toStr(identity[Nat](3)))
var f = identity[Nat]          // monomorphic function value
```

非泛型函数不接受类型实参（`E-ARITY`）。类型实参过少或过多会产生 `E-GENERIC-ARITY`。

### 约束

```subl
trait Show { fun show(): Str }

fun render[T: Show](x: T): Str = x.show()
```

约束在调用点通过查找为具体类型实现 `Show` 的可见扩展函数来解除。如果没有任何可见的扩展函数，
则报 `E-TRAIT-NOT-SATISFIED`。约束字典会通过泛型调用转发：

```subl
fun twice[T: Show](x: T): Str = render(x)
```

约束可以携带类型实参并被推断：

```subl
trait Container[T] { fun get(): T }

fun pick[T, U: Container[T]](u: U): T = u.get()
```

带约束的泛型函数作为值使用时，需要显式类型实参或期望函数类型：

```subl
var f = render[User]          // explicit
var g: (User) => Str = render // inferred from expected type
```

两者都没有时，检查器报告 `E-CANNOT-INFER`。

### 泛型 lambda

支持 rank-1 泛型 lambda：

```subl
var id = { [T] (x: T) => x }
```

显式的 `forall`/`∀` **类型**语法、rank-N 与不可谓词化实例化会被拒绝，并给出
`E-RANK-N-UNSUPPORTED`。诸如 `F[_]` 的高阶类型构造子会被拒绝，并给出 `E-HKT-UNSUPPORTED`。
前束泛型、单态实例化 `identity[Nat]` 与 rank-1 泛型 lambda 仍然保留。

## Lambda 与函数值

```subl
var inc: (Nat) => Nat = { x => x + 1 }
var add: (Nat, Nat) => Nat = { x, y => x + y }
var zero: () => Nat = { 7 }
var id = { [T] (x: T) => x }
```

- 有期望函数类型时，参数类型可以省略；否则请注解它们，或得到 `E-LAMBDA-PARAM-TYPE`。
- `{ expr }` 是零参数 lambda，但当期望一元函数时，`$` 是隐式参数：

  ```subl
  var double: (Nat) => Nat = { $ * 2 }
  ```

- `{ }` 是返回 `Null` 的零参数 lambda。它可以通过纯包裹实现 `IO[Null]`。
- `{ x => }` 是 `E-LAMBDA-EMPTY-ARROW`。
- 重复的 lambda 参数是 `E-DUPLICATE-BINDING`。

函数值是一等公民。命名函数可以作为值使用：

```subl
fun inc(x: Nat): Nat = x + 1
var g = inc
print(toStr(g(2)))
```

契约随函数值传播：别名、结构体字段、返回值与转发的参数。参见
[契约](contracts.md#contract-propagation)。

## 扩展与方法

扩展函数在方法名之前声明其接收者：

```subl
struct User(name: Str)

fun User.greeting(): Str = stdlib::strConcat("hi ", self.name)

fun main(): IO[Null] = print(User("ada").greeting())
```

在函数体内，`self` 是接收者。在契约中，接收者也是参数 `$1`。

泛型扩展可以重复接收者的参数：

```subl
fun List[T].filter[T](keep: (T) => Bool): List[T] = ...
fun Box[A].map[A, B](f: (A) => B): Box[B] = ...
```

扩展可以是顶层的，也可以是块内局部的。非限定调用的解析顺序是：

1. 局部绑定、参数与自由函数；
2. 当前作用域中可见的扩展；
3. 外层作用域；
4. 全局。

精确匹配优先于隐式上转；歧义匹配是 `E-AMBIGUOUS-EXTENSION`。

### `with`、`run`、`apply`

这些构造把接收者绑定到 `self`：

```subl
var u = User("ada")

print(with(u) { self.name })     // body value
print(u.run { self.name })       // body value
print(u.apply { self.name })     // returns the receiver, not the body value
```

`run` 和 `apply` 是后缀形式；`with` 在圆括号中接收接收者。`apply` 对无副作用的
“配置并返回”风格很有用，不过值是不可变的，因此它主要是一种可读性工具。

<a id="traits-and-witnesses"></a>

## Trait 与见证

Trait 是结构化接口。它只声明成员签名：

```subl
trait Area { fun area(): Nat }
```

当当前作用域拥有每个成员的扩展函数时，一个类型就满足该 trait：

```subl
struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

struct Rect(w: Nat, h: Nat)
fun Rect.area(): Nat = self.w * self.h

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

上转到 `Area` 会存储一个见证字典：

```subl
var shape: Area = Rect(2, 5)
print(toStr(shape.area()))
```

重要性质：

- 没有 `impl` 块，也没有全局实例表。
- 满足关系是词法的：在上转/约束位置可见的扩展函数决定见证。
- Trait 值可以用 `is Trait` 测试；`when` 可以在 `Show | Eq` 这样的 trait 联合上分派。
- Trait 继承会转发字典：`trait NatEcho: Echo[Nat]`。
- Trait 成员可以带有前置/后置条件；字典调用会验证前置条件并注入后置条件。
- 如果见证的扩展契约与成员契约不兼容，会以 `E-WITNESS-CONTRACT` 拒绝。

默认行为写成 trait 类型上的扩展：

```subl
fun Show.showTwice(): Str =
    stdlib::strConcat(self.show(), self.show())
```

`self.show()` 通过见证分派。可运行示例见 [`traits`](../../examples/traits/main.subl)。

## `main`

入口点是：

```subl
fun main(): IO[Null] = ...
```

或者使用块：

```subl
fun main(): IO[Null] {
    print("hello")
}
```

`main` 返回一个 IO 动作；宿主会等待它。`.subs` 脚本不需要显式的 `main`；顶层语句会被自动包裹。
参见 [IO](io.md) 与[模块](modules.md#script-mode-subs)。