# Functions & lambdas

[中文版](../../zh/language/functions.md) · [Basics](basics.md) · [Traits](traits.md)

## Declaring functions

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

A function is name, parameters `(name: Type, ...)`, return type, and a
body. The single-expression form `= expr` is most common; block bodies
also exist:

```subl
fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)

fun main(): IO[Null] = print(toStr(fact(5)))
```

```text
120
```

Functions may be recursive (even mutually recursive), but every recursive
call must *structurally decrease* — the compiler checks termination.
A loop like `fun loop(n: Nat): Nat = loop(n)` is rejected with
`E-NOT-TERMINATING` and a detailed note about which argument failed to
decrease. Escape hatch: `@diverges` marks a function that may not
terminate; it is only for IO-level loops (see [Effects](effects.md)).

## Local functions

Inside a `do` block you can declare functions that capture the local
environment and can be recursive:

```subl
fun main(): IO[Null] = do {
    fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)
    print(toStr(fact(5)))
}
```

```text
120
```

## Lambdas

A lambda `param => body` in braces:

```subl
fun applyFn(f: (Nat) => Nat, x: Nat): Nat = f(x)

fun main(): IO[Null] = do {
    var inc: (Nat) => Nat = { x => x + 1 }
    print(toStr(inc(1)))
    var add: (Nat, Nat) => Nat = { x, y => x + y }
    print(toStr(add(2, 3)))
    print(toStr(applyFn({ y => y + 1 }, 10)))
    var zero: () => Nat = { 7 }
    print(toStr(zero()))
}
```

```text
2
5
11
7
```

Forms to know:

| Form | Meaning |
|---|---|
| `{ x => x + 1 }` | named one-parameter lambda (type inferred from context) |
| `{ x, y => x + y }` | two parameters |
| `{ 7 }` | evidence: zero-parameter lambda (or `$` when a one-parameter function is expected) |
| `{ $ * 2 }` | implicit single parameter named `$` |
| `{ x: Nat => x + 1 }` | explicit parameter type — helps the inferencer |

Two practical notes:

- Inference needs help sometimes. If a parameter type can't be inferred
  you will get `E-LAMBDA-PARAM-TYPE` or `E-CANNOT-INFER`; annotate the
  parameter or the variable (`var f: (Nat) => Nat = ...`).
- Destructuring parameters (`{ (a, b) => ... }`) exists but is limited;
  giving explicit types there is rejected (`E-DESTRUCTURE-TYPE`).

## Trailing lambdas (method style)

When a function takes a lambda, the lambda can trail after the call:

```subl
// xs is a stdlib List[Nat]; note the explicit types — they make
// inference succeed reliably.
var ys = xs.filter { x: Nat => x != 0 }
var zs = xs.map { x: Nat => x * 2 }
```

With `xs = (0, 2, 3)` the lengths/sums print `2` and `10`.

> Pitfall (verified): `xs.filter { $ != 0 }` on an *unannotated* list
> fails with `E-DOLLAR-OUTSIDE-POST` / `E-CANNOT-INFER`. Annotate the
> list (`var xs: stdlib::List[Nat] = ...`) or the lambda parameter.

## Receiver blocks: `apply` / `run`

Kotlin-style receiver blocks give you `self` inside the block:

```subl
struct Box(n: Nat)

fun main(): IO[Null] = do {
    var b = Box(3)
    var c = b.apply { self.n }
    print(toStr(c.n))
    print(toStr(7.run { self * 2 }))
}
```

```text
3
14
```

`apply` returns the receiver; `run` returns the block's value. Inside,
`self` is the receiver.

## Functions as values

A function name used as a value denotes the function itself. Type
arguments can be given explicitly: `stdlib::ioPure[Nat]`.

## Pitfalls

- **Duplicate parameter names** in one lambda: `E-DUPLICATE-BINDING`.
- **Empty arrow** `{ => 1 }`: `E-LAMBDA-EMPTY-ARROW`.
- **Calling something that isn't a function**: `E-NOT-CALLABLE`.
- Mutual recursion must still terminate structurally on every cycle.
