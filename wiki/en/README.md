# Sublimation Omega Language Wiki (English)

**English** | [中文](../zh/README.md)

Sublimation Omega is a language where guarantees live in source and are checked by the compiler. Programs compile to JavaScript, and propositions, preconditions and postconditions can be checked at compile time.

> This page and the whole English wiki were written against the current compiler on **2026-12-07**. Old `docs/` may be stale; where they disagree, this wiki follows measured compiler behavior.

## Reading order

1. [Getting started](getting-started.md): install Rust / Node and run your first program.
2. [Basics](language/basics.md): values, `var`, `do`, operators.
3. [Functions](language/functions.md): bodies, generics, lambdas, trailing lambdas.
4. [Types](language/types.md): primitives, structs, unions, generics.
5. [Pattern matching](language/pattern-matching.md): `when`, `is`, guards, exhaustiveness.
6. [Contracts](language/contracts.md) and [Proofs](language/proofs.md): pre/postconditions, `∵ ∴`, strategies.
7. [Modules](language/modules.md) and [IO](language/effects.md): directory modules, `mount`, `do` / `<-`.
8. [Standard library](guides/standard-library.md), [Common errors](guides/errors.md), [Current limitations](guides/limitations.md).

## Pages

| Page | Content |
|---|---|
| [Getting started](getting-started.md) | install, `check` / `emit` / `build`, run |
| [Basics](language/basics.md) | comments, values, variables, strings, operators, `do` |
| [Functions](language/functions.md) | declarations, generics, lambdas, receivers |
| [Types](language/types.md) | `Nat` / `Int` / `Rat`, structs, unions, tuples |
| [Pattern matching](language/pattern-matching.md) | `when`, `is`, guards, type arms, exhaustiveness |
| [Traits and extensions](language/traits.md) | traits, witnesses, generic constraints, inheritance |
| [Contracts](language/contracts.md) | pre/postconditions, `$` / `$n`, struct constraints |
| [Proof statements](language/proofs.md) | `axiom`, `∵ ∴`, strategies, `@theorem` |
| [Modules](language/modules.md) | directory modules, `.settings`, `.subs` |
| [IO and do](language/effects.md) | `IO[T]`, `do`, `<-`, files / stdin |
| [Standard library](guides/standard-library.md) | `List` / `Option` / `Result` / `Set` / `Map` / `Math` / `String` |
| [Common errors](guides/errors.md) | measured error codes, messages and fixes |
| [Current limitations](guides/limitations.md) | measured unsupported constructs and workarounds |
| [Command-line tools](tools/cli.md) | `subl-frontend` / `subl-backend-js` |
| [Examples](tools/examples.md) | `examples/` tour and how to run |

## Smallest program

```subl
fun main(): IO[Null] = print("hello")
```

```powershell
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

Expected output:

```text
hello
```

## Why this wiki is trustworthy

- Every language feature has at least one example that was actually run.
- Examples were verified with the frontend, the JS backend, and `node` — not inferred by reading source alone.
- Features that failed or are uncertain are not presented as supported; they live in [Current limitations](guides/limitations.md).
- Each page ends with its probe directory and verification command. Probes live under `target/wiki-verify/` (git-ignored).

Reference entry points:

- Repository [README](../../README.md)
- [examples/](../../examples/)
- [tests/conformance/](../../tests/conformance/)
