# Types

[Back to English Wiki](../README.md) | [中文](../../zh/language/types.md)

> The code on this page was run from `target/wiki-verify/types/`.

## Primitive types

| Type | Meaning | Examples |
|---|---|---|
| `Nat` | natural number (non-negative) | `0`, `42` |
| `Int` | integer | `3`, `0 - 7` |
| `Rat` | rational | `1.5`, `3 / 2` |
| `Str` | string | `"hello"` |
| `Bool` | boolean | `True`, `False` |
| `Null` | no useful result | result of `print("x")` |
| `Any` | top type | use after `is` narrowing |

Numbers widen: `Nat` fits in `Int`, and `Int` fits in `Rat`.

```subl
var i: Int = 3
var r: Rat = i
print(toStr(r))        // 3
```

The reverse direction needs an explicit conversion or narrowing; the compiler will not silently treat a `Rat` as a `Nat`.

## Tuples

```subl
var t = (1, "pair", True)
var (n, s, b) = t
```

The type is written `(Nat, Str, Bool)`. Tuples can also be tested:

```subl
print(toStr(t is (Nat, Str, Bool)))   // true
```

## Structs

```subl
struct Point(x: Nat, y: Nat)

var p = Point(1, 2)
print(toStr(p.x + p.y))   // 3
```

Fields are accessed with a dot. Structs are nominal: two structs with identical fields are still different types.

## Generic structs

```subl
struct Box[T](value: T)

var b = Box(42)          // T inferred as Nat
var c = Box[Str]("hi")   // explicit type argument
```

## Unions (ADTs)

Declare constructors, then combine them with `type`:

```subl
struct Some[T](value: T)
struct None

type Option[T] = Some[T] | None
```

An empty constructor is itself a value: write `None`, not `None()`.

A plain enum:

```subl
struct Red
struct Green
struct Blue
type Color = Red | Green | Blue
```

Unions may also contain primitive types:

```subl
type Value = Nat | Str | Bool
```

Handle them with `when` and `is`; see [Pattern matching](pattern-matching.md).

## Type aliases

```subl
type MaybeNat = Option[Nat]
```

An alias does not create a new type; it names an existing one.

## Recursive types

Types may refer to themselves:

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
```

The standard library's `List` is defined this way.

## Type tests

```subl
print(toStr(1 is Int))     // true
print(toStr(1.5 is Rat))   // true
```

`is` produces a `Bool` in an expression. In `if` / `when` it also binds fields and narrows the type.

## Type propositions

In proofs you can state “this value has this type”:

```subl
var n: Nat = 1
∴ n : Int
∴ n : Any
```

This belongs to [Proof statements](proofs.md); it is not a runtime check.

## Complete example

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

Expected output:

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

## Verified

- Probe: `target/wiki-verify/types/main.subl`
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/types -o target/wiki-verify/out/types.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/types.sir -o target/wiki-verify/out/types
node target/wiki-verify/out/types/main.mjs
```
