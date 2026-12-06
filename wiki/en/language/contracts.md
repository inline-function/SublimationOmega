# Contracts (pre/postconditions)

[Back to English Wiki](../README.md) | [中文](../../zh/language/contracts.md)

> The code on this page was run from `target/wiki-verify/contracts/`.

## Preconditions

Written after the parameter list and before the return type:

```subl
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b
```

`<b != 0>` is a **call-site obligation**: every call to `safeDiv` must prove the second argument is non-zero.

```subl
var a = 10
var b = 2
axiom b != 0
print(toStr(safeDiv(a, b)))   // 5
```

If the compiler cannot prove it, you get `E-CANNOT-PROVE` (“cannot prove the function precondition”).

## Postconditions

Written after the return type:

```subl
fun pin(n: Nat)<$1 > 0>: Nat<$ = $1 + 1> = n + 1
```

- `<$1 > 0>`: precondition; `$1` is the first parameter.
- `<$ = $1 + 1>`: postcondition; `$` is the result and `$1` is the first parameter.
- After a call, the postcondition becomes a fact in the context:

```subl
var n = 3
axiom n > 0
var y = pin(n)
∴ y = n + 1
print(toStr(y))   // 4
```

## Named parameters

Postconditions may also refer to parameter names:

```subl
fun check(n: Int)<n > 0>: Int<n + n > 0> = n + n
```

Call:

```subl
var k: Int = 1
var z = check(k)
∴ k + k > 0
print(toStr(z))   // 2
```

## `$n` indices

- `$1`, `$2`, … refer to the 1st, 2nd, … parameter.
- `$` in a postcondition refers to the result.
- `$` may only appear in a postcondition or an implicit single-parameter lambda; elsewhere it reports `E-DOLLAR-OUTSIDE-POST`.

## Function values keep contracts

Assigning a function to a variable preserves its contract:

```subl
var f = safeDiv
print(toStr(f(a, b)))   // 5
```

Calling `f` still requires `b != 0`.

## Struct constraints

A struct may declare a constraint after its fields:

```subl
struct Positive(n: Int)<n > 0>
```

Constructing `Positive(k)` injects `k > 0` as a fact:

```subl
var k: Int = 1
var p = Positive(k)
∴ k > 0
```

## Trait member contracts

Trait members may carry contracts; implementations must be compatible:

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct GBox(value: Nat)
fun GBox.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1

fun viaTrait(g: Guarded, n: Nat)<n > 0>: Nat {
    var y = g.checked(n)
    ∴ n + 1 > 0
    y
}
```

## Complete example

```subl
// A precondition is an obligation at every call site.
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b

// `$1`/`$2` refer to parameters; `$` in a postcondition is the result.
fun pin(n: Nat)<$1 > 0>: Nat<$ = $1 + 1> = n + 1

// Named parameters are equivalent to `$1`.
fun check(n: Int)<n > 0>: Int<n + n > 0> = n + n

// Constructing a constrained struct injects its fact.
struct Positive(n: Int)<n > 0>

// Trait member contract.
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct GBox(value: Nat)
fun GBox.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1

fun viaTrait(g: Guarded, n: Nat)<n > 0>: Nat {
    var y = g.checked(n)
    ∴ n + 1 > 0
    y
}

fun main(): IO[Null] = do {
    var a = 10
    var b = 2
    axiom b != 0
    print(toStr(safeDiv(a, b)))

    var n = 3
    axiom n > 0
    var y = pin(n)
    ∴ y = n + 1

    var k: Int = 1
    var z = check(k)
    ∴ k + k > 0

    var p = Positive(k)
    ∴ k > 0

    // Function values keep their contracts.
    var f = safeDiv
    print(toStr(f(a, b)))

    print(toStr(y))
    print(toStr(z))
    print(toStr(viaTrait(GBox(0), 2)))
}
```

Expected output:

```text
5
5
4
2
3
```

## Verified

- Probe: `target/wiki-verify/contracts/main.subl`
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/contracts -o target/wiki-verify/out/contracts.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/contracts.sir -o target/wiki-verify/out/contracts
node target/wiki-verify/out/contracts/main.mjs
```
