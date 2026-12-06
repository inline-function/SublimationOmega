# Data and patterns

[中文](../zh/05-data-and-patterns.md) | English

This chapter models data with `struct`s, unions, and pattern matching. There is
no inheritance and no mutable record; once constructed, data is immutable.

## 1. `struct`: a named record

```subl
struct User(name: Str, age: Nat)

var u = User("alice", 30)
print(u.name)
```

- A `struct` is nominal: two structs with identical fields are still different
  types.
- Field types are mandatory.
- Construction is positional.
- Fields use `.`.

A constructor with no fields:

```subl
struct Empty
var e = Empty()
```

## 2. Unions: one of several constructors

```subl
struct Circle(r: Nat)
struct Rect(w: Nat, h: Nat)
type Shape = Circle | Rect
```

A `Shape` is exactly a `Circle` or a `Rect`.

Unions can be generic:

```subl
struct NoValue
struct SomeValue[T](value: T)
type Option[T] = NoValue | SomeValue[T]
```

The standard `List`, `Option`, and `Result` all have this shape.

Unions can be recursive:

```subl
struct Node(value: Nat, next: Tree)
struct Leaf
type Tree = Node | Leaf
```

A field may refer to a type declared later; type names are registered first.

Unions can mix primitive types:

```subl
struct A(x: Nat)
type Value = A | Nat | Str
```

## 3. Destructuring with `when`

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> 3 * r * r
    is Rect(w, h) -> w * h
}
```

- `is Ctor(...)` matches a constructor and binds its fields.
- Fields bind in declaration order.
- A zero-field constructor can be written by name: `Nil`, `None`, `Leaf`.
- `_` is a wildcard.
- `else` is a catch-all.

Nested:

```subl
struct Lit(value: Int)
struct Add(lhs: Expr, rhs: Expr)
struct Mul(lhs: Expr, rhs: Expr)
type Expr = Lit | Add | Mul

fun eval(e: Expr): Int = when(e) {
    is Lit(v) -> v
    is Add(a, b) -> eval(a) + eval(b)
    is Mul(a, b) -> eval(a) * eval(b)
}
```

## 4. Guards

```subl
fun classify(n: Nat): Str = when(n) {
    0 -> "zero"
    x if x < 10 -> "small"
    _ -> "large"
}
```

A guard is an extra condition. The arm is taken only if the pattern matches and
the guard is true.

Bindings from the guard are visible in that arm only.

## 5. Nested and tuple patterns

```subl
fun first(pair: (Nat, Str)): Nat = when(pair) {
    is (n, _) -> n
}
```

Nested constructors:

```subl
when(x) {
    is stdlib::Cons(stdlib::SomeValue(v), _) -> v
    _ -> 0
}
```

Tuple `is` patterns may carry component types:

```subl
var t = (3, "z")
when(t) {
    is (n: Nat, s: Str) -> print(s)
}
```

Component types are only allowed in `is (a: T, b: U)`. `var` destructuring,
lambda destructuring, and struct `is` patterns reject them.

## 6. Narrowing with `is`

`is` in an `if` condition narrows the variable:

```subl
fun getName(x: Any): Str =
    if (x is User) x.name else "anonymous"
```

`when` arms narrow too:

```subl
fun asUser(x: Any): Str = when(x) {
    is User -> x.name
    _ -> "anonymous"
}
```

This is useful for union fields:

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> s.r * s.r * 3
    is Rect(w, h) -> s.w * s.h
}
```

Inside the `Circle` arm, `s` is narrowed to `Circle`, so `s.r` is valid.

`is` is also a Bool expression:

```subl
var b = x is User
```

But binding forms (`x is User(name)`) only make sense in an `if` condition;
elsewhere they report `E-IS-BINDINGS-OUTSIDE-IF`.

## 7. Exhaustiveness

For finite unions and `Bool`, `when` must cover every case:

```subl
fun safeHead(xs: stdlib::List[Nat]): Nat = when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(h, _) -> h
}
```

Missing a constructor:

```subl
fun bad(xs: stdlib::List[Nat]): Nat = when(xs) {
    stdlib::Nil -> 0
}
```

reports `E-NOT-EXHAUSTIVE`.

Bool:

```subl
fun yesNo(b: Bool): Str = when(b) {
    True -> "yes"
    False -> "no"
}
```

`Nat`, `Int`, and `Rat` are not finite unions; use `_` or `else`:

```subl
fun label(n: Nat): Str = when(n) {
    0 -> "zero"
    1 -> "one"
    else -> "many"
}
```

A guarded wildcard is not exhaustive:

```subl
when(x) {
    _ if x > 0 -> 1
}
```

This can still report `E-NOT-EXHAUSTIVE`, because `x <= 0` is not covered.

## 8. `:>` versus `->`

- `->` is followed by an expression.
- `:>` is followed by a block.

```subl
when(x) {
    0 :> {
        var y = 1
        y + 1
    }
    _ -> 0
}
```

If you write:

```subl
0 -> {
    1
}
```

`{ 1 }` is parsed as a zero-argument lambda, usually causing a type error, and
the compiler emits `W-ARROW-BLOCK`, suggesting `:>`.

## 9. Struct constraints

A `struct` may require a proposition at construction:

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)
    ∴ n > 0
    print("ok")
}
```

Constructing `Positive(n)` requires proving `n > 0`. If it cannot, the compiler
reports `E-CANNOT-PROVE`.

This checks legal values at the construction site instead of later at use.

## 10. Trait patterns

A trait can be the target of `is`. Only values carrying a witness match:

```subl
trait Show { fun show(): Str }

struct User(name: Str)
fun User.show(): Str = self.name

fun describe(x: Any): Str = when(x) {
    is Show -> "show"
    else -> "no"
}
```

If `User("a")` is explicitly upcast to `Show` before being passed in, it
matches. A bare `User` passed as `Any` has no witness and does not match. This
difference matters in generic containers.

## 11. Design advice

- Use unions for “one of several possibilities” instead of a pile of Bool flags.
- Make illegal states unconstructible; use struct constraints where possible.
- Put recursive positions in constructor fields; termination is easier to see.
- Give constructors meaningful names.
- Prefer standard `List`, `Option`, and `Result`.
- Cover all `when` cases instead of relying on defaults.

## 12. Common errors

| Error | Cause |
|---|---|
| `E-PATTERN-TYPE` | constructor is not a member of the union |
| `E-PATTERN-ARITY` | wrong number of constructor fields |
| `E-NOT-EXHAUSTIVE` | missing case, or a guard leaves a gap |
| `E-DUPLICATE-PATTERN-BINDING` | duplicate binding in one pattern |
| `E-DESTRUCTURE-ARITY` | wrong number of destructured components |
| `E-DESTRUCTURE-TYPE` | component type where it is not allowed |
| `E-IS-BINDINGS-OUTSIDE-IF` | binding `is` outside an `if` condition |
| `E-CANNOT-PROVE` | struct constraint cannot be proved |