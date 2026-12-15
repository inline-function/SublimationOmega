# Pattern matching

[中文版](../../zh/language/pattern-matching.md) · [Types](types.md)

Pattern matching is how you ask "which kind of value is this, and what's
inside it?" There are two tools: `when` (branching) and `is` (testing +
narrowing).

## `when` — branching on a union

```subl
fun classify(b: Bool): Str = when(b) {
    True -> "yes"
    False -> "no"
}
```

Each arm is `pattern -> expr`. Patterns can be:

| Pattern | Meaning |
|---|---|
| `True`, `Nil`, `OptNone` | a nullary constructor |
| `is Cons(h, t)` | a constructor with fields bound to `h` and `t` |
| `is User(n)` | binds the first field `n` |
| `_` | wildcard: matches anything (the catch-all) |
| a variable name | binds the whole value |

```subl
fun listLength[T](xs: List[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> 1 + listLength(t)
}
```

**Exhaustiveness is required.** If a `when` can receive a value no arm
covers, compilation fails with `E-NOT-EXHAUSTIVE`:

```subl
struct A
struct B
type AB = A | B

fun f(x: AB): Nat = when(x) { A -> 1 }   // error: B is missing
```

Add an arm for `B`, or a `_` catch-all.

## Flow narrowing inside arms

Inside an `is` arm, the compiler *narrows* types: when you match
`is Circle(r)` on a `Shape`, uses of the scrutinee are known to be a
`Circle`, so field access works:

```subl
fun area(s: Shape): Nat = when(s) {
    is Circle(r) -> s.radius * s.radius * 3
    is Rect(w, h) -> s.width * s.height
}
```

(This example is verified in the conformance cases:
`tests/conformance/cases/flow-narrowing`.)

## `if (x is ...)` — testing and binding

`is` also works as a test with if-style binding:

```subl
fun main(): IO[Null] = do {
    var p: Any = P(1, 2)
    if (p is P(a, b)) {
        print(toStr(a + b))
    } else {
        print("no")
    }
}
```

`is` targets can be:

- a constructor pattern: `p is P(a, b)`, `t is (n: Nat, s: Str)` (tuples)
- a type name: `v is Nat` — narrows numbers (`Nat <: Int <: Rat` matters:
  `3.0 is Int` is true, `3.5 is Int` is false)
- a trait name: `s is Show` — checks a witness exists at runtime

Bindings introduced by `is` are usable **only inside the `if`** (else
`E-IS-BINDINGS-OUTSIDE-IF`).

## Matching on booleans and comparisons

Since `==` on booleans gives a `Bool`, you can also branch on a test:

```subl
fun eqZero(x: Nat): Str = when(x == 0) {
    True -> "zero"
    False -> "nonzero"
}
```

## Qualified patterns

Patterns can carry a module qualifier, `stdlib::Cons(h, t)`, when the
constructor lives in another module.

## Pitfalls

- **Same name bound twice in one pattern**: `E-DUPLICATE-PATTERN-BINDING`.
- **Wrong number of fields in a pattern**: `E-PATTERN-ARITY`.
- **Pattern for the wrong type**: `E-PATTERN-TYPE`.
- **Opaque types** have no patterns: `E-OPAQUE-NO-PATTERN`.
- Bindings from `is` in `if` don't escape the `if` block.
