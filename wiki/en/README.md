# Sublimation Omega Wiki (English)

[中文版](../zh/README.md) · [Wiki home](../README.md) · [Getting started](getting-started.md)

Welcome! This wiki teaches Sublimation Omega from zero, in plain language,
with lots of tiny runnable examples.

Think of the language like this: it is a small functional language where
values never change once created, plain functions are required to finish
(stop), and any "IO" (printing, reading files, networking) is wrapped in an
explicit `IO[T]` description that only runs at the very edge of the program.
On top of that, you can attach small logical guarantees (contracts) to
functions, and the compiler tries to prove them for you.

## Where to go next

- New here? Start with [Getting started](getting-started.md).
- Ready for the language itself?
  - [Basics](language/basics.md) — values, comments, `main`, `print`/`toStr`
  - [Types](language/types.md) — `Nat`/`Int`/`Rat`, structs, unions, generics
  - [Functions & lambdas](language/functions.md)
  - [Pattern matching](language/pattern-matching.md) — `when`, `is`, exhaustiveness
  - [Traits & extensions](language/traits.md)
  - [Modules](language/modules.md) — directories, `.settings`, `mount`
  - [Effects & IO](language/effects.md) — `do`, `<-`, files, parallelism
- The special part: [Contracts](language/contracts.md) and
  [Proofs](language/proofs.md) — written gently, no math degree required.
- Reference/tour pages:
  [Standard library](guides/standard-library.md),
  [Error codes](guides/errors.md),
  [Limitations](guides/limitations.md),
  [CLI tools](tools/cli.md),
  [Examples tour](tools/examples.md).

## The shape of a program

A program is a directory of `.subl` files. Compilation is a pipeline:

```text
.subl sources --(subl-frontend)--> binary IR (.sir) --(subl-backend-js)--> JavaScript --(node)--> run
```

One convention to learn on day one: the entry point is a function named
`main` whose result is an IO action:

```subl
fun main(): IO[Null] = print("hello")
```

```text
hello
```

`print` here is a built-in that returns an `IO[Null]` value (a description
"print this later"). The runtime only executes it because it is the result
of `main`. That tiny idea — *descriptions vs. actions* — is the heart of
the language; see [Effects & IO](language/effects.md).

## A note on honesty

This wiki documents the compiler as it behaves today. Where the language
has sharp edges (things that will not compile, or proofs the prover cannot
find yet), we say so plainly — mostly on the [Limitations](guides/limitations.md)
and [Error codes](guides/errors.md) pages.
