# Trait 与扩展

[English](../../en/language/traits.md) · [函数](functions.md)

Trait 描述「一组类型共有的操作」。和很多语言不同，Sublimation Omega
没有 `impl` 块、也没有全局实例表：一个类型通过**扩展函数**来满足 trait，
实现采用结构化 + 词法作用域——在能看见的地方写了对应扩展，就算满足。

## 声明 trait

```subl
trait Show {
    fun show(): Str
}

trait Eq[T] {
    fun eq(other: T): Bool
}

trait Ord[T] {
    fun compare(other: T): Int
}
```

（这三条就是标准库 `traits.subl` 里的全部 trait。）trait 可以带类型参数，
也可以有多个父 trait。

## 用扩展实现 trait

```subl
struct User(name: Str)

fun User.show(): Str = self.name
```

`fun User.show()` 是扩展方法：它给 `User` 添加 `show` 成员，块里用
`self` 指接收者——这和上一节的 `apply`/`run` 是同一个 `self` 概念。

普通扩展（不是为 trait）用同样的语法，给已有类型加操作：

```subl
struct Box(value: Nat)

fun Box.add(n: Nat): Nat = self.value + n
```

## 泛型约束

```subl
fun render[T: Show](x: T): Str = x.show()

fun main(): IO[Null] = print(render(User("Ada")))
```

```text
Ada
```

`[T: Show]` 表示「只对满足 Show 的 `T` 工作」。编译器在调用点构造
*witness*（一张实现成员的字典）并传下去；没有满足实现的就报错
`E-TRAIT-NOT-SATISFIED`。

多约束可以叠加（如 `Show | Eq`），编译器收集多个 witness。

## 把 trait 当类型用

trait 名可以出现在类型位置，表示「某种满足该 trait 的值」：

```subl
trait Show { fun show(): Str }
struct P(x: Nat, y: Nat)
fun P.show(): Str = "P"

fun main(): IO[Null] = do {
    var s: Show = P(4, 5)
    if (s is Show) { print(s.show()) }
}
```

```text
P
```

具体是哪个类型，被装箱进去了；运行时靠 witness 字典找到 `show`。

## 方法调用语法

扩展定义完后，用点调用：`User("小明").show()`。

```subl
fun User.show(): Str = self.name

fun main(): IO[Null] = print(User("小明").show())
```

```text
小明
```

## 易踩的坑

- **扩展重复定义**：同名扩展写两次会触发歧义
  `E-AMBIGUOUS-EXTENSION`。
- **trait 没满足**：约束缺失或成员缺失，报 `E-TRAIT-NOT-SATISFIED` /
  `E-TRAIT-MEMBER`。
- **不知道 trait 名字**：`E-TRAIT-UNKNOWN`。
- **扩展契约与成员契约不兼容**：`E-WITNESS-CONTRACT`（见[契约](contracts.md)）。
- 没有「默认实现」的概念；要给默认行为，就写一个作用在 trait 类型上的
  全局扩展。
