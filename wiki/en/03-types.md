# Types

[中文](../zh/03-types.md) | English

Sublimation Omega has a small type system, but a few rules directly affect how
you write code, especially numbers and `is`.

## 1. Primitive types

| Type | Meaning | Runtime representation |
|---|---|---|
| `Nat` | non-negative integer | BigInt |
| `Int` | signed integer | BigInt |
| `Rat` | exact rational | BigInt when integral, fraction otherwise |
| `Str` | string | JavaScript string |
| `Bool` | boolean | boolean |
| `Null` | “no useful value” | null |
| `Any` | top type | any value |
| `Nothing` | bottom type | no value |

Subtyping:

```text
Nothing <: Nat <: Int <: Rat <: Any
Nothing <: Str <: Any
Nothing <: Bool <: Any
```

In practice:

- `Nat` can be used as `Int`.
- `Int` can be used as `Rat`.
- Every type can be used as `Any`.
- `Nothing` flows to every type, but you cannot construct a value of it.

## 2. Numbers and division

Remember one sentence:

> With no integer expectation, `/` returns `Rat`; where `Int`/`Nat` is
> expected, `/` is integer division.

```subl
print(toStr(3 / 2))        // 3/2
print(toStr(3.0 / 2.0))    // 3/2
print(toStr(4.0 / 2.0))    // 2

fun idiv(a: Int, b: Int): Int = a / b
fun ndiv(a: Nat, b: Nat): Nat = a / b

print(toStr(idiv(3, 2)))   // 1
print(toStr(ndiv(3, 2)))   // 1
```

Block bodies follow the expected return type too:

```subl
fun integer(): Nat { 3 / 2 }   // 1
fun rational(): Rat { 3 / 2 }  // 3/2
```

Why this design? `3 / 2` on its own is most naturally `3/2`, but in
`fun f(a: Int, b: Int): Int = a / b` the user explicitly asked for an integer
result, so integer division is more useful. The language uses the expected type
instead of inventing two division operators.

`Rat` is exact, not floating point:

```subl
print(toStr(1.5 + 0.5))   // 2
print(toStr(1.5 * 0.5))   // 3/4
```

`toStr` renders rationals as fractions; integral values omit the denominator.

## 3. `is` is value-aware

For numbers, `is` looks at the runtime value, not only the static type:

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

Rules:

- An integral `Rat` is an `Int`.
- A non-negative `Int` or integral `Rat` is a `Nat`.
- A non-integral `Rat` is only a `Rat`.

In `if`/`when`, `is` narrows the value:

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

Order matters: put `Nat` before `Int`; otherwise non-negative integers hit the
`Int` branch first.

## 4. A subtle boundary

`Nat` is a **static type**, not a runtime assertion after every subtraction.

```subl
var n: Nat = 0
print(toStr(n - 1))   // prints -1 at runtime
```

The checker does not insert a “result must stay non-negative” runtime check for
every subtraction. When writing recursion, ranges, or indexing, guarantee
`n > 0` yourself, or state it as a precondition:

```subl
fun pred(n: Nat)<n > 0>: Nat = n - 1
```

Do not rely on negative values. Treat `Nat` as an interface constraint and put
real boundaries in contracts.

## 5. Tuples

```subl
var pair = (1, "one")
var (n, s) = pair
```

Types:

```subl
(Nat, Str)
(Nat, Str, Bool)
```

Tuples have at least two elements. `()` is not a tuple.

Annotate the whole destructuring pattern:

```subl
var (a, b): (Nat, Nat) = (1, 2)
```

Individual components cannot be annotated. Only tuple `is` patterns allow
component types:

```subl
when(pair) {
    is (n: Nat, s: Str) -> n
}
```

## 6. `struct` is nominal

```subl
struct Point(x: Nat, y: Nat)

var p = Point(1, 2)
print(toStr(p.x))
```

- `Point` is a distinct type from another struct with the same fields.
- Field types are mandatory.
- Construction is positional; there are no named arguments.
- Field access uses `.`.

## 7. Unions

```subl
struct Circle(r: Nat)
struct Rect(w: Nat, h: Nat)
type Shape = Circle | Rect
```

A `Shape` is either `Circle` or `Rect`. Use `when` or `is` to inspect it:

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> 3 * r * r
    is Rect(w, h) -> w * h
}
```

Unions can be recursive:

```subl
struct Node(value: Nat, next: Tree)
struct Leaf
type Tree = Node | Leaf
```

They can also mix primitive types:

```subl
struct A(x: Nat)
type Value = A | Nat | Str
```

Match with `is Nat`, `is Str`, or a catch-all.

## 8. Generics

```subl
struct Box[T](value: T)

fun unbox[T](box: Box[T]): T = box.value
```

Common generic types:

```subl
stdlib::List[T]
stdlib::Option[T]
stdlib::Result[T, E]
stdlib::Map[K, V]
stdlib::Pair[A, B]
```

Aliases:

```subl
type IntList = stdlib::List[Int]
type Handler = (Nat) => Nat
```

Type parameters are usually inferred from arguments or the expected return
type:

```subl
var b = Box(42)                 // Box[Nat]
var c: Box[Str] = Box("hi")
```

An empty generic container has no information; annotate it:

```subl
var empty: stdlib::List[Nat] = stdlib::Nil
var none: stdlib::Option[Str] = stdlib::none()
```

The second example still spells out `Option[Str]` because `none()` does not
know `T`.

## 9. `trait` is an interface

```subl
trait Show {
    fun show(): Str
}

struct User(name: Str)
fun User.show(): Str = self.name

fun printIt(x: Show): IO[Null] = print(x.show())
```

Values upcast to a trait type:

```subl
var x: Show = User("alice")
print(x.show())
```

A trait value carries a witness (a member-function table) at runtime. It is not
inheritance and there are no subclasses. See
[Functions and traits](04-functions.md).

## 10. Limits of inference

Inference usually handles:

- `var x = ...`
- lambda parameters when a function type is expected
- common generic functions and constructors
- `Ok(...)`, `Cons(...)`, `Box(...)`

It cannot or often fails to handle:

- empty generic containers without context
- recursive return types: write them explicitly
- complicated higher-order functions: annotate lambda parameters
- constructors with no type information: write type arguments

When you see `E-CANNOT-INFER` or `E-TYPE-MISMATCH`, add the **smallest**
annotation that resolves it, not a full set.

## 11. Common type errors

| Error | Typical cause |
|---|---|
| `E-TYPE-MISMATCH` | return/argument/branch types disagree |
| `E-CANNOT-INFER` | not enough information for a generic |
| `E-NOT-EXHAUSTIVE` | missing constructor or catch-all |
| `E-PATTERN-TYPE` | constructor is not a member of the union |
| `E-DESTRUCTURE-TYPE` | component type in destructuring |
| `E-QUALIFIED-DOT` | used `.` for a module |
| `E-HKT-UNSUPPORTED` | wrote a higher-kinded type constructor `F[_]` |
| `E-RANK-N-UNSUPPORTED` | wrote `forall` in a type |