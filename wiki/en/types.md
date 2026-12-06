[中文](../zh/types.md) | English

# Types

Sublimation Omega has a small, stable type system: primitive types, nominal
structs, unions, tuples, function types, trait types and `IO[T]`. Type checking
and proof checking are one pass: a postcondition can refine a return type, and
branch conditions can narrow a scrutinee.

## Primitive types

| Type | Values | Runtime representation |
|---|---|---|
| `Nat` | non-negative integers | BigInt |
| `Int` | signed integers | BigInt |
| `Rat` | exact rationals | BigInt when integral, exact fraction object otherwise |
| `Str` | UTF-8 strings | JavaScript string |
| `Bool` | `True`, `False` | JavaScript boolean |
| `Null` | `Null` | `null` |
| `Any` | every value | any |
| `Nothing` | no value | unreachable |

`Bool` has the surface definition `type Bool = True | False`. The compiler keeps
it primitive but accepts the surface declaration and the patterns `True` /
`False`.

`Any` is the top type. Every value can be assigned to `Any`, but `Any` exposes
no operations: you must narrow it before use. `Nothing` is the bottom type:
`Nothing <: T` for every `T`.

## Subtyping

The stable subtyping relation is:

```text
Nat <: Int <: Rat
A <: A | B
S <: T                if S satisfies trait T in the current scope
Nothing <: T <: Any
```

Subtyping is stable: it does not depend on runtime values, except for the
value-aware numeric tests described [below](#value-aware-is). Function types
are contravariant in parameters and covariant in results. `IO[T]` is covariant.
Nominal generic types infer variance from their fields:

- `Box[Nat] <: Box[Int]` when `Box[T]` only returns `T` (covariant);
- `Consumer[Int] <: Consumer[Nat]` when `Consumer[T]` only accepts `T`
  (contravariant);
- a type that both accepts and returns `T` is invariant, and
  `E-TYPE-MISMATCH` is reported for a mismatched instantiation.

Implicit upcasts happen at function arguments, `var` bindings, return values,
`if`/`when` branches, and `var x <- action` bindings. This includes union
members and trait witnesses.

### Union normalization

Unions are normalized when declared and when substituted:

- nested unions are flattened;
- duplicates are removed;
- stable subtypes are absorbed: `Nat | Int` becomes `Int`;
- `Any | T` becomes `Any`;
- `Nothing | T` becomes `T`;
- an empty union is `Nothing`.

Trait members are **not** absorbed, because trait satisfaction is
scope-dependent: `Show | Eq` keeps both members.

## Numbers

### Literals and inference

Numeric literals are `Nat` or `Rat`:

```subl
var n = 42        // Nat
var r = 1.5       // Rat
var i: Int = 7    // Nat literal upcast to Int
```

There is no separate `Int` literal syntax. Negative expressions use subtraction:

```subl
var neg: Int = 0 - 7
```

The expected type drives literal and operation typing. For example, a `Nat`
argument position accepts `42`; an `Int` position accepts it as well by
subtyping.

### Division `/`

`/` is **context-sensitive**:

- With no integer expectation, it produces `Rat` and uses rational division:
  `3 / 2` is `3/2` (1.5).
- In a context expected to be `Int` or `Nat`, integer operands use integer
  division: `3 / 2` is `1`.

The conformance case
[`numeric-is-narrowing`](../../tests/conformance/cases/numeric-is-narrowing/main.subl)
exercises both:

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

`Rat` division uses exact rational semantics when the result type is `Rat`:

```subl
print(toStr(3.0 / 2.0))  // 3/2
print(toStr(4.0 / 2.0))  // 2
```

An integral `Rat` is represented as a BigInt at runtime. That is why
`4.0 / 2.0` prints `2`, not `2/1`, while `3.0 / 2.0` prints `3/2`. See
[`rat-ops`](../../tests/conformance/cases/rat-ops/main.subl) for arithmetic and
comparison coverage.

If you need integer division explicitly, give the function an `Int` or `Nat`
return type (or annotate a `var`):

```subl
fun average(a: Nat, b: Nat): Nat = (a + b) / 2
```

### Exact arithmetic

`Rat` is exact, not floating point. Addition, subtraction, multiplication,
division, comparison and `toStr` all go through the rational runtime. This is
what lets the prover reason about `r + r < 2` from `0 < r < 1`; see
[linear arithmetic](../../examples/proofs/linear-arithmetic/main.subl).

## Value-aware `is`

For numeric types, `is` is a **value test**, not only a static type test:

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

The rules are:

- an integral `Rat` (denominator 1) is `Int`;
- a non-negative `Int` or integral `Rat` is `Nat`;
- a non-integral `Rat` is only `Rat`.

So:

```subl
print(if (3.0 is Nat) "yes" else "no")   // yes
print(if (3.0 is Int) "yes" else "no")   // yes
print(if (3.5 is Int) "yes" else "no")   // no
print(if ((0 - 3) is Nat) "yes" else "no") // no
```

Because `when` takes the first matching arm, order numeric branches from most
specific to least: `is Nat`, then `is Int`, then `_` or `is Rat`.

`is` also performs runtime tests for constructors, unions and traits:

```subl
if (value is Cons(head, tail)) { ... }  // constructor test + field binding
if (x is Nat) { ... }                   // value test + narrowing
if (x is Show) { x.show() }             // witness test
var ok = x is (Nat, Str)                // tuple test
```

A type test narrows the scrutinee inside the branch. For example, in
`if (x is Nat)` the then-branch sees `x : Nat`; in a `when` arm
`is Cons(h, t)` the scrutinee is narrowed to `Cons`.

## Structs

```subl
struct User(name: Str, age: Nat)
struct Leaf
```

A `struct` declares a nominal constructor with the same name. Fields are
accessed with `.`:

```subl
var u = User("ada", 36)
print(u.name)
print(toStr(u.age))
```

Structs are immutable. Methods are not declared inside the struct; they are
extension functions:

```subl
fun User.greeting(): Str = stdlib::strConcat("hi ", self.name)
```

Structs may carry a postcondition that is checked at construction:

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)   // requires n > 0
    ∴ n > 0               // the fact is injected
    print("ok")
}
```

See [contracts](contracts.md#struct-constraints).

## Unions

```subl
struct Ok[T](value: T)
struct Err[E](error: E)
type Result[T, E] = Ok[T] | Err[E]
```

A union is a nominal type whose members are constructors or other types. You
must narrow a union before using member-specific fields or methods:

```subl
fun getOr[T, E](r: Result[T, E], d: T): T = when(r) {
    is Ok(v) -> v
    is Err(_) -> d
}
```

Unions may contain primitive types:

```subl
type Value = Nat | Str | Bool

fun kind(v: Value): Str = when(v) {
    is Nat -> "nat"
    is Str -> "str"
    is Bool -> "bool"
}
```

`when` exhaustiveness counts both constructor branches and type branches.
Matching a type that is not a member is `E-PATTERN-TYPE`.

### Generic unions and aliases

```subl
type Option[T] = NoValue | SomeValue[T]
type Pair[T] = Box[T]
```

Aliases are transparent and may be forward-referenced; an alias cycle is
`E-ALIAS-CYCLE`. Generic type parameters are inferred from constructor
arguments and expected types.

## Tuples

Tuple types need at least two components:

```subl
var t: (Nat, Str) = (1, "a")
var (n, s) = t
```

Tuples are structural and can be destructured in `var`, lambda parameters and
`is` patterns:

```subl
fun swap(t: (Nat, Str)): (Str, Nat) {
    var (n, s) = t
    (s, n)
}
```

`(T)` is grouping, not a one-element tuple. A tuple test is written
`x is (Nat, Str)`; a destructuring test is `x is (n: Nat, s: Str)`.

## Functions and contracts as types

Function types use `=>`:

```subl
(Nat) => Nat
(Nat, Str) => Bool
() => Null
T.(A) => B          // receiver function type; equivalent to (T, A) => B
```

Function types can carry contracts:

```subl
(Nat)<$1 > 0> => Nat<$ > 0>
```

A function value with the same contract can be assigned to such a type.
Contract compatibility is checked positionally and a mismatch is
`E-TYPE-MISMATCH`. See [contracts](contracts.md#function-type-contracts).

`IO[T]` is a built-in type constructor:

```subl
IO[Null]
IO[Str]
IO[Result[Str, Str]]
```

## Traits

A trait is a structural interface. There is no `impl`; a type satisfies a trait
when the current scope has extensions for all members:

```subl
trait Area { fun area(): Nat }

struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

A value upcast to a trait type carries a **witness** (a dictionary of member
functions):

```subl
var shape: Area = Circle(2)
print(toStr(shape.area()))
```

Traits can be generic (`trait Eq[T]`), inherit other traits
(`trait NatEcho: Echo[Nat]`), and appear in unions (`Show | Eq`). `is Show`
checks the witness set at runtime. See [functions](functions.md#traits-and-witnesses)
for the complete model.

## Type errors you will meet

| Code | Meaning |
|---|---|
| `E-TYPE-MISMATCH` | Operand, branch, argument or return type does not match |
| `E-TYPE-UNKNOWN` | Named type is not in scope |
| `E-TYPE-MISMATCH` with generic args | e.g. `Box[Nat]` vs `Box[Str]`; the message prints the instantiation |
| `E-GENERIC-ARITY` | Wrong number of type arguments |
| `E-ARITY` | Type arguments supplied to a non-generic function |
| `E-CANNOT-INFER` | Type parameter cannot be inferred from context |
| `E-ALIAS-CYCLE` | Cyclic type alias |
| `E-UNION-MEMBER` | Invalid union member declaration |
| `E-PATTERN-TYPE` | Type branch is not a member of the scrutinee union |

For diagnostics that are really syntax or proof errors, see
[limitations](limitations.md#troubleshooting).