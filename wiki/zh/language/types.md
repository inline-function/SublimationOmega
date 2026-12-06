# 类型

[返回中文 Wiki](../README.md) | [English](../../en/language/types.md)

> 本页代码在 `target/wiki-verify/types/` 跑通。

## 基础类型

| 类型 | 含义 | 例子 |
|---|---|---|
| `Nat` | 自然数（非负） | `0`、`42` |
| `Int` | 整数 | `3`、`0 - 7` |
| `Rat` | 有理数 | `1.5`、`3 / 2` |
| `Str` | 字符串 | `"hello"` |
| `Bool` | 布尔 | `True`、`False` |
| `Null` | 没有有用返回值 | `print("x")` 的结果 |
| `Any` | 顶层类型 | 需要 `is` 收窄后使用 |

数字有宽窄关系：`Nat` 可以放进 `Int`，`Int` 可以放进 `Rat`。

```subl
var i: Int = 3
var r: Rat = i
print(toStr(r))        // 3
```

反过来要显式转换或收窄，编译器不会静默把 `Rat` 当 `Nat`。

## 元组

```subl
var t = (1, "pair", True)
var (n, s, b) = t
```

类型写作 `(Nat, Str, Bool)`。也可以判断：

```subl
print(toStr(t is (Nat, Str, Bool)))   // true
```

## 结构体

```subl
struct Point(x: Nat, y: Nat)

var p = Point(1, 2)
print(toStr(p.x + p.y))   // 3
```

字段用点号访问。结构体是名义类型：两个字段相同的结构体仍然是不同类型。

## 泛型结构体

```subl
struct Box[T](value: T)

var b = Box(42)          // T 推断为 Nat
var c = Box[Str]("hi")   // 显式类型实参
```

## 联合类型（ADT）

先声明构造子，再用 `type` 合成联合：

```subl
struct Some[T](value: T)
struct None

type Option[T] = Some[T] | None
```

空构造子本身就是一个值，写 `None`，不要写 `None()`。

普通枚举：

```subl
struct Red
struct Green
struct Blue
type Color = Red | Green | Blue
```

联合也可以包含基础类型：

```subl
type Value = Nat | Str | Bool
```

用 `when` 和 `is` 分支处理，见[模式匹配](pattern-matching.md)。

## 类型别名

```subl
type MaybeNat = Option[Nat]
```

别名不创建新类型，只是给已有类型起名字。

## 递归类型

类型可以引用自己：

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
```

标准库的 `List` 就是这样定义的。

## 类型判断

```subl
print(toStr(1 is Int))     // true
print(toStr(1.5 is Rat))   // true
```

`is` 在表达式里产生 `Bool`；在 `if` / `when` 里还能绑定字段并收窄类型。

## 类型命题

在证明里可以写“这个值属于这个类型”：

```subl
var n: Nat = 1
∴ n : Int
∴ n : Any
```

这属于[证明语句](proofs.md)，不是运行期检查。

## 完整例子

```subl
struct Point(x: Nat, y: Nat)
struct Box[T](value: T)
struct Some[T](value: T)
struct None

type Option[T] = Some[T] | None
type MaybeNat = Option[Nat]

type Color = Red | Green | Blue
struct Red
struct Green
struct Blue

type Value = Nat | Str | Bool

fun unwrapOr(o: Option[Nat], d: Nat): Nat = when(o) {
    is Some(v) -> v
    None -> d
}

fun colorName(c: Color): Str = when(c) {
    Red -> "red"
    Green -> "green"
    Blue -> "blue"
}

fun valueName(v: Value): Str = when(v) {
    is Nat -> "nat"
    is Str -> "str"
    is Bool -> "bool"
}

fun main(): IO[Null] = do {
    var p = Point(1, 2)
    print(toStr(p.x + p.y))

    var box = Box(42)
    print(toStr(box.value))

    var a: Option[Nat] = Some(3)
    var b: Option[Nat] = None
    var c: MaybeNat = Some(9)
    print(toStr(unwrapOr(a, 0)))
    print(toStr(unwrapOr(b, 7)))
    print(toStr(unwrapOr(c, 0)))

    print(colorName(Green))
    print(valueName(1))
    print(valueName("s"))
    print(valueName(True))

    var i: Int = 3
    var r: Rat = i
    print(toStr(r))
    print(toStr(1 is Int))
    print(toStr(1.5 is Rat))
}
```

预期输出：

```text
3
42
3
7
9
green
nat
str
bool
3
true
true
```

## 已验证

- 探针：`target/wiki-verify/types/main.subl`
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/types -o target/wiki-verify/out/types.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/types.sir -o target/wiki-verify/out/types
node target/wiki-verify/out/types/main.mjs
```
