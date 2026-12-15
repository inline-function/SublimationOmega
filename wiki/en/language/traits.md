# Traits & extensions

[中文版](../../zh/language/traits.md) · [Functions](functions.md)

A trait describes "operations a family of types share". Unlike many
languages, Sublimation Omega has no `impl` blocks and no global instance
table: a type satisfies a trait through **extension functions**, in a
structural, lexically-scoped way — write the extension where it is
visible, and that is enough.

## Declaring a trait

```subl
trait Show {
    fun show(): Str
}

trait Eq[T] {
    fun eq(other: T): Bool
}

trait Ord[T] {
    fun compare(other: T): Int
}
```

(These three are exactly the standard library's `traits.subl`.) Traits
may take type parameters and may have parent traits.

## Implementing a trait via extension

```subl
struct User(name: Str)

fun User.show(): Str = self.name
```

`fun User.show()` is an extension method: it adds a `show` member to
`User`, and `self` inside refers to the receiver — the same `self`
idea as `apply`/`run` in [Functions](functions.md).

The same syntax adds ordinary operations to an existing type:

```subl
struct Box(value: Nat)

fun Box.add(n: Nat): Nat = self.value + n
```

## Generic constraints

```subl
fun render[T: Show](x: T): Str = x.show()

fun main(): IO[Null] = print(render(User("Ada")))
```

```text
Ada
```

`[T: Show]` means "works for any `T` satisfying `Show`". At each call
site the compiler builds a *witness* (a dictionary of the member
implementations) and passes it along; if nothing satisfies the trait,
you get `E-TRAIT-NOT-SATISFIED`.

Several constraints can be combined (e.g. `Show | Eq`), and the compiler
collects multiple witnesses.

## Using a trait as a type

A trait name can appear in type position, meaning "some value satisfying
this trait":

```subl
trait Show { fun show(): Str }
struct P(x: Nat, y: Nat)
fun P.show(): Str = "P"

fun main(): IO[Null] = do {
    var s: Show = P(4, 5)
    if (s is Show) { print(s.show()) }
}
```

```text
P
```

Which concrete type was boxed up is hidden; at runtime the witness
dictionary finds `show`.

## Method-call syntax

After defining an extension, call it with a dot:
`User("小明").show()`.

```subl
fun User.show(): Str = self.name

fun main(): IO[Null] = print(User("小明").show())
```

```text
小明
```

## Pitfalls

- **Duplicate extensions**: defining the same extension twice is
  ambiguous — `E-AMBIGUOUS-EXTENSION`.
- **Unsatisfied trait**: a missing constraint or member gives
  `E-TRAIT-NOT-SATISFIED` / `E-TRAIT-MEMBER`.
- **Unknown trait name**: `E-TRAIT-UNKNOWN`.
- **Extension/member contract mismatch**: `E-WITNESS-CONTRACT`
  (see [Contracts](contracts.md)).
- There is no "default implementation" notion; to give default
  behaviour, write a global extension on the trait type itself.
