# Functions

[Back to English Wiki](../README.md) | [中文](../../zh/language/functions.md)

> The code on this page was run from `target/wiki-verify/functions/`.

## Declaration

Expression body:

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

Block body:

```subl
fun describe(n: Nat): Str {
    if (n == 0) { "zero" } else { "nonzero" }
}
```

A block's value is its last expression. **There is no `return` statement**; put the result on the last line instead of writing `return x`.

## Generics

```subl
fun identity[T](x: T): T = x

print(identity("generic"))     // generic
print(toStr(identity(42)))     // 42
print(toStr(identity[Nat](7))) // 7, explicit type argument
```

Type parameters are normally inferred from arguments; explicit `[Nat]` is also accepted.

## Function types and lambdas

A function type is written `(params) => result`:

```subl
fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))
```

A lambda is `{ params => expression }`:

```subl
print(toStr(applyTwice({ x => x + 1 }, 10))) // 12
print(toStr(applyTwice({ x => x * 2 }, 10))) // 40
```

Parameters may be annotated:

```subl
{ a: Nat, b: Nat => a + b }
```

A zero-argument lambda is just `{ expression }`:

```subl
var zero: () => Nat = { 7 }
print(toStr(zero()))   // 7
```

`$` is shorthand for the single parameter, when the expected function type is known:

```subl
print(toStr(Box(5).bump { $ + 1 }))  // 6
```

`_` is **not** a lambda parameter placeholder; `{ _ * 2 }` is an error. See [Current limitations](../guides/limitations.md).

## Trailing lambdas

Kotlin-style: when the last argument is a function, the lambda may be written after the parentheses:

```subl
Box(5).bump { $ + 1 }
applyOne(3) { x => x + 1 }
go { 42 }
```

Empty parentheses are also allowed:

```subl
go() { 7 }
```

## Receiver functions (extensions)

```subl
struct Box(value: Nat)

fun Box.bump(f: (Nat) => Nat): Nat = f(self.value)
fun Box.basePlus(base: Nat, f: (Nat, Nat) => Nat): Nat = f(base, self.value)
```

- `Box.` adds a method to type `Box`.
- `self` is the receiver.
- Call with dot syntax: `Box(5).bump { $ + 1 }`.
- The relationship with traits is covered in [Traits and extensions](traits.md).

## Local functions and recursion

Functions may be defined inside a block and may call themselves:

```subl
fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)
print(toStr(fact(5)))   // 120
```

The compiler checks termination. `fun loop(n: Nat): Nat = loop(n)` reports `E-NOT-TERMINATING`.

## Scope helpers: `with` / `apply` / `run`

```subl
var b2 = Box(3).apply { self.value + 1 }
print(toStr(b2.value))                    // 3 (apply returns the receiver)

print(toStr(with(Box(4)) { self.value })) // 4 (with returns the block value)
print(toStr(7.run { self * 2 }))          // 14 (run returns the block value)
```

## Complete example

```subl
struct Box(value: Nat)

fun add(a: Nat, b: Nat): Nat = a + b

fun describe(n: Nat): Str {
    if (n == 0) { "zero" } else { "nonzero" }
}

fun identity[T](x: T): T = x

fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))

fun go(f: () => Nat): Nat = f()

fun applyOne(x: Nat, f: (Nat) => Nat): Nat = f(x)

fun Box.bump(f: (Nat) => Nat): Nat = f(self.value)

fun Box.basePlus(base: Nat, f: (Nat, Nat) => Nat): Nat = f(base, self.value)

fun main(): IO[Null] = do {
    print(toStr(add(2, 3)))
    print(describe(0))
    print(describe(5))
    print(identity("generic"))
    print(toStr(identity(42)))
    print(toStr(applyTwice({ x => x + 1 }, 10)))
    print(toStr(applyTwice({ x => x * 2 }, 10)))
    print(toStr(identity[Nat](7)))
    var zero: () => Nat = { 7 }
    print(toStr(zero()))
    print(toStr(Box(5).bump { $ + 1 }))
    print(toStr(go { 42 }))
    print(toStr(go() { 7 }))
    print(toStr(applyOne(3) { x => x + 1 }))
    print(toStr(Box(3).basePlus(10) { a: Nat, b: Nat => a + b }))
    var b2 = Box(3).apply { self.value + 1 }
    print(toStr(b2.value))
    print(toStr(with(Box(4)) { self.value }))
    print(toStr(7.run { self * 2 }))

    fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)
    print(toStr(fact(5)))
}
```

Expected output:

```text
5
zero
nonzero
generic
42
12
40
7
7
6
42
7
4
13
3
4
14
120
```

## Opaque functions

`@opaque fun` declares an uninterpreted function symbol for proofs:

```subl
struct R(tag: Nat)
@opaque fun myPow(a: R, b: R): R

axiom myPow(mySqrt2(), myTwo()) = myR()
```

- There is no body and the prover never unfolds it.
- It may appear in axioms, theorems and terms.
- Calling it at runtime throws; it is for proofs and modelling only.
- Removing an axiom that mentions it must make dependent theorems fail.

This is how `Pow` or abstract real numbers move from a concrete table to an
uninterpreted symbol.

## Verified

- Probe: `target/wiki-verify/functions/main.subl`
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/functions -o target/wiki-verify/out/functions.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/functions.sir -o target/wiki-verify/out/functions
node target/wiki-verify/out/functions/main.mjs
```
