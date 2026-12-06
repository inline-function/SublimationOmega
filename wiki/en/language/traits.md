# Traits and extensions

[Back to English Wiki](../README.md) | [中文](../../zh/language/traits.md)

> The code on this page was run from `target/wiki-verify/traits/`.

## A trait is a capability list

```subl
trait Show {
    fun show(): Str
}
```

A trait declares member signatures; it does not provide bodies.

## Implement with an extension function

```subl
struct User(name: Str, age: Nat)

fun User.show(): Str = self.name
```

- No `impl` block is needed.
- `fun User.show()` adds a method to `User`.
- `self` is the receiver.
- When a type provides every method a trait requires, it automatically satisfies the trait.

## Traits as types

```subl
fun describe(x: Show): Str = x.show()
```

Passing a `User` implicitly upcasts it to `Show` and carries the matching implementation (the witness):

```subl
var u = User("Ada", 36)
print(describe(u))   // Ada
```

A value may also be annotated with the trait type:

```subl
var shown: Show = User("Grace", 85)
print(shown.show())  // Grace
print(toStr(shown is Show))  // true
```

Call methods with dot syntax: `u.show()`. The current compiler does **not** recognize `show(u)` as a free function call.

## Trait inheritance

```subl
trait Ranked: Show {
    fun rank(): Nat
}
```

`Ranked` extends `Show`. A type implementing `Ranked` must also implement `Show`:

```subl
fun User.show(): Str = self.name
fun User.rank(): Nat = 1
```

## Generic constraints

```subl
fun rankedText[T: Ranked](x: T): Str =
    stdlib::strConcat(x.show(), stdlib::strConcat("#", toStr(x.rank())))
```

- `[T: Ranked]` requires `T` to satisfy `Ranked`.
- The body may call the parent trait's `show()` and this trait's `rank()`.
- The call site supplies the witness automatically.

If a type does not satisfy the constraint, the compiler reports `E-TRAIT-NOT-SATISFIED`:

```subl
struct Dog(name: Str)

fun render[T: Show](x: T): Str = x.show()

fun main(): IO[Null] = print(render(Dog("dog")))  // error
```

## Member contracts

Trait members may carry pre/postconditions; implementations must be compatible:

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct GBox(value: Nat)
fun GBox.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1
```

See [Contracts](contracts.md) for details.

## Complete example

```subl
struct User(name: Str, age: Nat)

trait Show {
    fun show(): Str
}

trait Ranked: Show {
    fun rank(): Nat
}

fun User.show(): Str = self.name
fun User.rank(): Nat = 1

// Trait as a parameter type: the value carries a witness.
fun describe(x: Show): Str = x.show()

// Generic constraint: the witness is supplied at the call site.
fun rankedText[T: Ranked](x: T): Str =
    stdlib::strConcat(x.show(), stdlib::strConcat("#", toStr(x.rank())))

fun main(): IO[Null] = do {
    var u = User("Ada", 36)
    var (name, age) = u
    print(name)
    print(toStr(age))

    var shown: Show = User("Grace", 85)
    print(shown.show())
    print(u.show())
    print(toStr(shown is Show))
    print(describe(u))

    print(rankedText(u))
    print(rankedText(User("Bob", 1)))
}
```

This example mounts the standard library (for `stdlib::strConcat`):

```text
mount stdlib ../../../stdlib
```

Expected output:

```text
Ada
36
Grace
Ada
true
Ada
Ada#1
Bob#1
```

## Verified

- Probe: `target/wiki-verify/traits/` (with `.settings`)
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/traits -o target/wiki-verify/out/traits.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/traits.sir -o target/wiki-verify/out/traits
node target/wiki-verify/out/traits/main.mjs
```
