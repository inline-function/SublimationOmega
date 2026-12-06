# Functions, lambdas, recursion, and traits

[中文](../zh/04-functions.md) | English

This chapter covers defining and combining behavior: functions, lambdas, local
functions, recursion, generics, extension functions, and traits.

## 1. Ordinary functions

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

Rules:

- Parameter types are mandatory.
- The return type is mandatory.
- The body is an `=` expression or a block.
- Top-level functions are pure by default; effectful functions return `IO[T]`.

Block body:

```subl
fun clampToTen(n: Nat): Nat {
    var capped = if (n > 10) 10 else n
    capped
}
```

A block evaluates to its last expression. Without one, the value is `Null`.

## 2. Entry point

```subl
fun main(): IO[Null] = do {
    print("hello")
}
```

`main` is the entry point and must be `IO[Null]`. `do` sequences `IO` actions.

A `.subs` script turns top-level statements into `main`:

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

## 3. Lambdas

```subl
var inc = { x => x + 1 }
var add = { a, b => a + b }
var zero = { 7 }
```

With types:

```subl
var inc = { x: Nat => x + 1 }
```

A zero-argument lambda is `{ 7 }`, called as `zero()`.

Lambda parameter types are usually inferred from context:

```subl
stdlib::listMap(1..3, { x => x * x })
```

When the expected type is a unary function, `$` is the implicit parameter:

```subl
stdlib::listMap(1..3, { $ + 1 })
```

Here `$` is the same as `x` in `{ x => x + 1 }`. In a function contract, `$`
means the return value; context decides.

A trailing lambda may omit the parentheses when the lambda is the only argument:

```subl
fun go(f: () => Nat): Nat = f()
fun applyOne(x: Nat, f: (Nat) => Nat): Nat = f(x)

fun main(): IO[Null] = do {
    print(toStr(go { 42 }))
    print(toStr(applyOne(3) { x => x + 1 }))
}
```

Output:

```text
42
4
```

A generic lambda can spell out type parameters:

```subl
var id = { [T] x: T => x }
print(id[Str]("omega"))
print(toStr(id[Nat](7)))
```

This is rare in everyday code but occasionally useful in higher-order code.

## 4. Local functions

Functions can be declared inside blocks:

```subl
fun main(): IO[Null] {
    fun twice(x: Nat): Nat = x + x
    print(toStr(twice(3)))
}
```

They can capture outer bindings:

```subl
fun main(): IO[Null] = do {
    var base = 10
    fun addBase(x: Nat): Nat = x + base
    print(toStr(addBase(5)))
}
```

They can recurse, subject to the same termination check.

## 5. Recursion and termination

Every function must terminate. A recursive call must make some argument
structurally smaller:

```subl
fun sumTo(n: Nat): Nat =
    if (n == 0) 0 else n + sumTo(n - 1)

fun length[T](xs: stdlib::List[T]): Nat = when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(_, tail) -> 1 + length(tail)
}
```

The checker sees:

- `n - 1` is smaller than `n`.
- `tail` is a field of `Cons`, smaller than `xs`.

This is rejected:

```subl
fun bad(n: Nat): Nat = bad(n)          // E-NOT-TERMINATING
fun bad2(n: Nat): Nat = bad2(n + 1)    // E-NOT-TERMINATING
```

Mutual recursion is supported, but every recursive edge must decrease:

```subl
fun even(n: Nat): Bool = if (n == 0) True else odd(n - 1)
fun odd(n: Nat): Bool = if (n == 0) False else even(n - 1)
```

If the algorithm is not structurally recursive, add an explicit decreasing
fuel:

```subl
fun loop(n: Nat, fuel: Nat): Nat =
    if (fuel == 0) n else loop(n, fuel - 1)
```

## 6. Generics

```subl
fun identity[T](x: T): T = x
```

Explicit instantiation:

```subl
identity[Nat](1)
```

Usually inference is enough:

```subl
identity(1)          // T = Nat
identity("hello")    // T = Str
```

Generic structs:

```subl
struct Box[T](value: T)

fun unbox[T](b: Box[T]): T = b.value
```

Constructor type parameters come from arguments or the expected type:

```subl
var b = Box(42)
var c: Box[Str] = Box("hi")
```

A type parameter that does not appear in arguments can only come from the
expected return type:

```subl
struct Phantom[T]

fun phantom[T](): Phantom[T] = Phantom()

var p: Phantom[Nat] = phantom()
```

Without context, this reports `E-CANNOT-INFER`. Add type arguments or annotate
the variable.

## 7. Constraints

```subl
fun showIt[T: Show](x: T): Str = x.show()
```

`T: Show` means the call site must provide a `Show` witness:

```subl
struct User(name: Str)
fun User.show(): Str = self.name

showIt(User("alice"))
```

Constraints can mention parameterized traits:

```subl
trait Container[T] {
    fun get(): T
}

fun pick[T, U: Container[T]](u: U): T = u.get()
```

## 8. Extension functions

An extension attaches a method to a type:

```subl
struct Point(x: Nat, y: Nat)

fun Point.sum(): Nat = self.x + self.y
```

`self` is the receiver:

```subl
Point(1, 2).sum()
```

A generic receiver must repeat its type parameters after the method name:

```subl
struct Box[T](value: T)

fun Box[T].get[T](): T = self.value
```

The second `[T]` is required; it brings the receiver’s `T` into the method
scope. The standard library uses the same shape, e.g.
`fun List[T].map[T, U](...)`.

Extensions can be local:

```subl
struct User(name: Str)

trait Show { fun show(): Str }

fun main(): IO[Null] {
    fun User.show(): Str = self.name
    var u: Show = User("alice")
    print(u.show())
}
```

## 9. Traits

A trait describes capabilities:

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

Upcast:

```subl
var shape: Area = Rect(2, 5)
print(toStr(shape.area()))
```

Key points:

- Trait members are implemented by visible extension functions.
- Upcasting to a trait type attaches a witness (member table).
- Trait member calls dispatch through the witness.
- This is not inheritance; there are no subclasses.

Traits can inherit:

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

An `Ordered` implementation must also provide `Show`.

Traits can be parameterized:

```subl
trait Eq[T] {
    fun eq(other: T): Bool
}
```

## 10. `with` / `run` / `apply`

These avoid repeating the receiver:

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

Differences:

- `with(value) { ... }`: run the block on `value`, return its result.
- `value.run { ... }`: same, in chained form.
- `value.apply { ... }`: run the block, return `value` itself.

## 11. Function values

Functions can be assigned, passed, and returned:

```subl
fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))

var inc: (Nat) => Nat = { x => x + 1 }
print(toStr(applyTwice(inc, 3)))
```

Function types can carry contracts:

```subl
type Checked = (Nat)<$1 > 0> => Nat<$ > 0>
```

This says the argument must be positive and the result is positive. See
[Contracts](06-contracts.md).

## 12. Common errors

| Error | Cause |
|---|---|
| `E-NOT-TERMINATING` | recursion does not decrease |
| `E-CANNOT-INFER` | generic parameter has no information |
| `E-TRAIT-NOT-SATISFIED` | type does not implement the trait |
| `E-TRAIT-UNKNOWN` | trait name does not exist |
| `E-NAME-UNKNOWN` | function/variable undefined or module not qualified |
| `E-TYPE-MISMATCH` | argument or return type mismatch |
| `E-AMBIGUOUS-EXTENSION` | multiple same-named extension candidates |