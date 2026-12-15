# 类型

[English version](../../en/language/types.md) · [基础](basics.md) · [模式匹配](pattern-matching.md)

Sublimation Omega 是静态类型语言：每个表达式的类型在运行前就已知。
把类型想成*盒子上的标签*——编译器读标签，拒绝把苹果放进香蕉的位置。

## 基础类型

| 类型 | 含义 | 例子 |
|---|---|---|
| `Nat` | 自然数 | `0`、`42` |
| `Int` | 整数 | `0 - 7` |
| `Rat` | 精确有理数 | `3 / 2`、`1.5` |
| `Str` | 文本 | `"hello"` |
| `Bool` | 布尔 | `True`、`False` |
| `Null` | 单位 / 没有值 | `Null` |
| `Any` | 顶类型（任何值） | — |
| `Nothing` | 底类型（没有值） | — |

有一条自然的子类型链 `Nat <: Int <: Rat`（「自然数*就是*整数」），
所以期望 `Int` 的地方可以放 `Nat`。`Any` 是顶，`Nothing` 是底。

## 元组

```subl
var t = (3, "z")
if (t is (n: Nat, s: Str)) { print(s) } else { print("no") }
```

元组类型写作 `(Nat, Str)`，三元组 `(Nat, Str, Bool)` 等。
元组上的模式必须匹配元数（否则 `E-TUPLE-ARITY`）。

## 结构体（记录）

```subl
struct User(name: Str, age: Nat)

fun main(): IO[Null] = do {
    var u = User("Ada", 36)
    print(u.name)
    print(toStr(u.age))
}
```

```text
Ada
36
```

`struct` 声明带名字段的产品类型；`u.name` 读取字段。字段名会被检查
（写错是 `E-UNKNOWN-FIELD`）。

## 联合（和类型）

```subl
struct Circle(radius: Nat)
struct Rect(width: Nat, height: Nat)
type Shape = Circle | Rect

fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> r * r * 3
    is Rect(w, h) -> w * h
}
```

联合列出若干备选；`when` 判断一个值是哪一种。`is` 模式同时绑定字段
（`is Circle(r)` 绑定 `r = s.radius`）。见[模式匹配](pattern-matching.md)。

也可以自己搭这种「可选值」：

```subl
struct OptNone
struct OptSome(value: Nat)
type NatOpt = OptNone | OptSome
```

## 类型别名

```subl
type Name = Str

var nm: Name = "Ada"      // 和 Str 是同一个类型
```

别名是透明的名字（也可以带参数：`type Pair[A,B] = ...`）。
循环别名会被拒绝（`E-ALIAS-CYCLE`）。

## 泛型

```subl
struct Box[T](value: T)

fun unbox[T](b: Box[T]): T = b.value

fun main(): IO[Null] = do {
    var b = Box[Nat](42)
    print(toStr(unbox(b)))
    var c = Box("hi")
    print(unbox(c))
}
```

```text
42
hi
```

`[T]` 引入类型参数；`Box[Nat]` 实例化它。编译器一般能推断类型实参
（`Box("hi")`），但你总可以用方括号显式写出。

## 函数类型

函数值的类型用箭头写：

```subl
(Nat) => Nat             // 一个参数
(Nat, Str) => Bool       // 两个参数
() => Nat                // 没有参数
(A) => IO[Result[B, Str]] // 返回 IO 动作
```

## IO 类型

`IO[T]` 是「运行时产出 `T` 的动作」的类型，详见[效果与 IO](effects.md)。

## 类型里的契约（精化）

返回类型可以携带关于结果的命题，写在尖括号里：

```subl
fun abs(n: Int): Int<$ >= 0> = if (n < 0) 0 - n else n
```

这里 `$` 表示「这个函数返回的值」。这是精化风格的契约，见[契约](contracts.md)。

## 常见类型错误

| 错误码 | 含义 |
|---|---|
| `E-TYPE-MISMATCH` | 类型对不上（如 `if` 分支、实参） |
| `E-UNKNOWN-FIELD` | 结构体没有这个字段 |
| `E-TYPE-UNKNOWN` | 未知类型名 |
| `E-GENERIC-ARITY` | 类型实参个数不对 |
| `E-TUPLE-ARITY` | 元组模式/类型元数不匹配 |
| `E-UNION-MEMBER` | 成员不属于该联合 |
| `E-KIND-MISMATCH` | 类型层面的不匹配（如把非泛型类型当泛型用） |

完整解释见[错误码](../guides/errors.md)。

## 需要知道的限制

- 不支持高阶类型（`F[_]`）：`E-HKT-UNSUPPORTED`。
- 不支持显式 `forall` / rank-N 多态：`E-RANK-N-UNSUPPORTED`。
- 泛型推断是双向的：期望类型先驱动实参。推断不出来时会报
  `E-CANNOT-INFER` 或 `E-LAMBDA-PARAM-TYPE`；加注解帮它一把。
