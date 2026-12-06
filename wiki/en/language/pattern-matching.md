# Pattern matching

[Back to English Wiki](../README.md) | [中文](../../zh/language/pattern-matching.md)

> The code on this page was run from `target/wiki-verify/match/`.

## `when`

```subl
when(x) {
    0 -> "zero"
    is Some(v) -> "some"
    _ -> "other"
}
```

- Each arm is `pattern -> expression`.
- Arms are separated by newlines.
- `else` and `_` are catch-alls.

## Common patterns

### Constructors

```subl
struct A(x: Nat)
struct B(s: Str)
struct C(b: Bool)
type Tag = A | B | C

fun tagName(t: Tag): Str = when(t) {
    is A(a) -> "A"
    is B(s) -> "B"
    is C(b) -> "C"
}
```

`is A(a)` means “if this is an `A`, bind its field to `a`”.

An empty constructor is written by name:

```subl
struct Nil
struct Cons(head: Nat, tail: List)
type List = Nil | Cons

fun isEmpty(xs: List): Bool = when(xs) {
    Nil -> True
    is Cons(_, _) -> False
}
```

### Literals and guards

```subl
fun label(n: Nat): Str = when(n) {
    0 -> "zero"
    1 -> "one"
    k if k < 10 -> "small"
    else -> "many"
}
```

`k if k < 10` binds `k`, then checks the guard.

### Type arms

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    else -> "rat"
}
```

### `:>` proof blocks

`->` is followed by an ordinary expression. `:>` is followed by a block, where the facts introduced by the arm are available:

```subl
fun nonNegative(n: Int): Str = when(n) {
    is Nat :> {
        ∴ n : Nat
        "non-negative"
    }
    else -> "negative"
}
```

### Booleans

```subl
fun boolText(b: Bool): Str = when(b) {
    True -> "true"
    False -> "false"
}
```

## Exhaustiveness

If a `when` covers neither all constructors nor an `else`, the compiler reports `E-NOT-EXHAUSTIVE`.

```subl
struct A
struct B
type AB = A | B

fun f(x: AB): Nat = when(x) {
    A -> 1
}
```

Fix it by adding `B -> ...` or `else -> ...`.

For `Bool`, the two arms `True` and `False` count as exhaustive.

## `if (... is ...)`

`if` can also narrow and bind with `is`:

```subl
var p: Any = A(7)
if (p is A(n)) {
    print(toStr(n))
} else {
    print("no")
}
```

## Tuples

Destructure a tuple with `var`:

```subl
fun tupleSum(t: (Nat, Nat)): Nat {
    var (a, b) = t
    a + b
}
```

`if` can match a typed tuple:

```subl
if (t is (n: Nat, s: Str)) { ... }
```

A **tuple pattern in `when`** is not supported currently:

```subl
when(t) {
    (a, b) -> a + b   // E-PARSE-EXPECTED-PATTERN
}
```

Use `var (a, b) = t` or `if (t is (a: Nat, b: Nat))` instead.

## Complete example

```subl
struct A(x: Nat)
struct B(s: Str)
struct C(b: Bool)

type Tag = A | B | C

fun tagName(t: Tag): Str = when(t) {
    is A(a) -> "A"
    is B(s) -> "B"
    is C(b) -> "C"
}

fun label(n: Nat): Str = when(n) {
    0 -> "zero"
    1 -> "one"
    k if k < 10 -> "small"
    else -> "many"
}

fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    else -> "rat"
}

fun nonNegative(n: Int): Str = when(n) {
    is Nat :> {
        ∴ n : Nat
        "non-negative"
    }
    else -> "negative"
}

fun tupleSum(t: (Nat, Nat)): Nat {
    var (a, b) = t
    a + b
}

fun boolText(b: Bool): Str = when(b) {
    True -> "true"
    False -> "false"
}

fun wild(n: Nat): Str = when(n) {
    0 -> "zero"
    _ -> "other"
}

fun hasA(t: Tag): Bool = when(t) {
    is A(_) -> True
    else -> False
}

fun main(): IO[Null] = do {
    print(tagName(A(1)))
    print(tagName(B("s")))
    print(label(0))
    print(label(5))
    print(label(50))
    print(classify(3))
    print(classify(0 - 3))
    print(classify(1.5))
    print(nonNegative(4))
    print(nonNegative(0 - 4))
    print(toStr(tupleSum((2, 3))))
    print(boolText(True))
    print(boolText(False))
    print(wild(9))
    print(toStr(hasA(A(1))))

    var p: Any = A(7)
    if (p is A(n)) {
        print(toStr(n))
    } else {
        print("no")
    }
}
```

Expected output:

```text
A
B
zero
small
many
nat
int
rat
non-negative
negative
5
true
false
other
true
7
```

## Verified

- Probe: `target/wiki-verify/match/main.subl`
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/match -o target/wiki-verify/out/match.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/match.sir -o target/wiki-verify/out/match
node target/wiki-verify/out/match/main.mjs
```
