# Types

[中文版](../../zh/language/types.md) · [Basics](basics.md) · [Pattern matching](pattern-matching.md)

Sublimation Omega is statically typed: every expression has a type known
before the program runs. Think of types as *labels on boxes* — the
compiler reads the labels and refuses to put an apple where a banana is
expected.

## The primitive types

| Type | Meaning | Examples |
|---|---|---|
| `Nat` | natural numbers | `0`, `42` |
| `Int` | integers | `0 - 7` |
| `Rat` | exact rationals | `3 / 2`, `1.5` |
| `Str` | text | `"hello"` |
| `Bool` | booleans | `True`, `False` |
| `Null` | unit / no value | `Null` |
| `Any` | top type (anything) | — |
| `Nothing` | bottom type (no value) | — |

There is a natural subtyping chain `Nat <: Int <: Rat` ("a natural number
*is* an integer"), so a `Nat` can be used where `Int` is expected. `Any`
is the top type; `Nothing` is the bottom.

## Tuples

```subl
var t = (3, "z")
if (t is (n: Nat, s: Str)) { print(s) } else { print("no") }
```

A tuple type is written `(Nat, Str)`; a 3-tuple `(Nat, Str, Bool)` etc.
Patterns on tuples must match the arity (`E-TUPLE-ARITY` otherwise).

## Structs (records)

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

`struct` declares a product type with named fields; `u.name` reads a field.
Field names are checked (`E-UNKNOWN-FIELD` if wrong).

## Unions (sum types)

```subl
struct Circle(radius: Nat)
struct Rect(width: Nat, height: Nat)
type Shape = Circle | Rect

fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> r * r * 3
    is Rect(w, h) -> w * h
}
```

A union lists alternatives; `when` matches which alternative a value is.
The `is` pattern also binds fields (`is Circle(r)` binds `r = s.radius`).
See [Pattern matching](pattern-matching.md).

You can also build unions over the primitive-ish shapes of your own, e.g.
an optional number:

```subl
struct OptNone
struct OptSome(value: Nat)
type NatOpt = OptNone | OptSome
```

## Type aliases

```subl
type Name = Str

var nm: Name = "Ada"      // same type as Str
```

Aliases are transparent names (and may be generic: `type Pair[A,B] = ...`).
Cyclic aliases are rejected (`E-ALIAS-CYCLE`).

## Generics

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

`[T]` introduces a type parameter; `Box[Nat]` instantiates it. The
compiler usually infers type arguments (`Box("hi")`), but you can always
write them explicitly with brackets.

## Function types

A function value's type is written with the arrow:

```subl
(Nat) => Nat             // one parameter
(Nat, Str) => Bool       // two parameters
() => Nat                // no parameters
(A) => IO[Result[B, Str]] // returns an IO action
```

## IO types

`IO[T]` is the type of an *action* that, when run, produces a `T`. It is
covered in [Effects & IO](effects.md).

## Contracts in types (refinements)

A return type can carry a proposition about the result, written in angle
brackets:

```subl
fun abs(n: Int): Int<$ >= 0> = if (n < 0) 0 - n else n
```

Here `$` means "the value this function returns". This is a
refinement-style contract; see [Contracts](contracts.md).

## Common type errors

| Code | Meaning |
|---|---|
| `E-TYPE-MISMATCH` | two types don't line up (e.g. `if` branches, arguments) |
| `E-UNKNOWN-FIELD` | struct has no such field |
| `E-TYPE-UNKNOWN` | unknown type name |
| `E-GENERIC-ARITY` | wrong number of type arguments |
| `E-TUPLE-ARITY` | tuple pattern/type arity mismatch |
| `E-UNION-MEMBER` | union member doesn't belong to the union |
| `E-KIND-MISMATCH` | type-level mismatch (e.g. applying a non-generic type) |

Full explanations in [Error codes](../guides/errors.md).

## Limitations to know

- Higher-kinded types (`F[_]`) are not supported: `E-HKT-UNSUPPORTED`.
- Explicit `forall` / rank-N polymorphism is not supported:
  `E-RANK-N-UNSUPPORTED`.
- Generic inference is bidirectional: the expected type drives arguments
  first. If inference fails you'll see `E-CANNOT-INFER` or
  `E-LAMBDA-PARAM-TYPE`; annotate to help it.
