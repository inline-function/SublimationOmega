[中文](../zh/README.md) | English

# Sublimation Omega — Language Wiki

Sublimation Omega is a small, statically typed, pure and total functional
language. Programs are checked by a Rust frontend, packed into a binary `.sir`
file, and executed by a JavaScript backend through Node.js. The language is
designed around four ideas:

- **Pure and total** — functions have no hidden side effects and must terminate
  by structural recursion.
- **Immutable** — `var` binds once; there is no assignment.
- **Effects as values** — all effects live inside `IO[T]`.
- **Proofs in the source** — preconditions, postconditions, refinements and
  `@theorem`s are checked by a built-in prover.

This wiki is a practical, example-driven guide to the language as it exists in
this repository. The normative material is in [`docs/spec/`](../../docs/spec/README.md);
when this wiki and the spec disagree, the spec wins, and the difference is worth
reporting.

> **Status note.** The repository is under active development. Pages describe
> the current working tree where possible and call out features that are still
> landing. The inclusive range operator `..` is implemented and covered by the
> `range-basic` conformance case; see [syntax](syntax.md#ranges). Remaining gaps
> are collected in [limitations](limitations.md).

## Reading order

If you are new to the language:

1. [Getting started](getting-started.md) — install, compile, run, and edit.
2. [Syntax](syntax.md) — the shape of programs, expressions and patterns.
3. [Types](types.md) — `Nat`/`Int`/`Rat`, unions, structs, tuples, traits.
4. [Functions](functions.md) — definitions, generics, lambdas, recursion.
5. [Contracts](contracts.md) — `<$...>` and `<$ = ...>` specifications.

Then continue with the parts you need:

6. [The prover](prover.md) — propositions, tactics, theorems and limits.
7. [Modules](modules.md) — directories, `.settings`, `::`, scripts.
8. [IO](io.md) — `do`, `<-`, roots, streams and concurrency.
9. [Standard library](stdlib.md) — the v1 API surface.
10. [Tooling](tooling.md) — CLI, LSP, tests and diagnostics.
11. [Examples](examples.md) — guided tour of `examples/`.
12. [Limitations and troubleshooting](limitations.md) — what is missing and how
    to fix common errors.

## The language in one page

```subl
// A recursive ADT.
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]

fun length[T](xs: List[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(_, t) -> 1 + length(t)
}

// A precondition and a postcondition.
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun main(): IO[Null] = do {
    var xs: List[Nat] = Cons(1, Cons(2, Cons(3, Nil)))
    print(toStr(length(xs)))
    print(toStr(safeDiv(10, 2)))
}
```

A few points this snippet illustrates:

- `struct` introduces a nominal constructor; `type ... = A | B` introduces a
  union.
- `when` matches constructors with `is Ctor(...)`; `_` and `else` are wildcards.
- `<$...>` is a precondition; `<$ ...>` after the return type is a
  postcondition. `$` is the return value in a contract.
- `IO[Null]` is the entry point type. `do { ... }` sequences IO actions.
- `print` and `toStr` are builtins. Library functions live under `stdlib::`
  when a `stdlib` module is mounted.

## What each page covers

| Page | Scope |
|---|---|
| [getting-started.md](getting-started.md) | Toolchain, first program, project layout, compile/run loop |
| [syntax.md](syntax.md) | Lexical rules, expressions, `if`/`when`, patterns, lambdas, blocks, ranges |
| [types.md](types.md) | Primitive and nominal types, subtyping, numeric semantics, `is` |
| [functions.md](functions.md) | Functions, generics, extensions, local and mutual recursion, function values |
| [contracts.md](contracts.md) | Pre/postconditions, `$`/`$n`, contract propagation, struct and trait contracts |
| [prover.md](prover.md) | Propositions, facts, proof statements, strategies, `@theorem`, capability matrix |
| [modules.md](modules.md) | Directory modules, `.settings` mounts, qualified names, `.subs` scripts |
| [io.md](io.md) | `IO[T]`, `do`, `<-`, roots, errors, streams, TCP/TLS, structured concurrency |
| [stdlib.md](stdlib.md) | `core`, `list`, `optional`, `result`, `set`, `map`, `math`, `string`, `traits`, `theorems`, `axioms` |
| [tooling.md](tooling.md) | `subl-frontend`, `subl-backend-js`, LSP, conformance, timing |
| [examples.md](examples.md) | Walkthroughs of the runnable programs in `examples/` |
| [limitations.md](limitations.md) | Removed features, prover gaps, LSP gaps, common errors |

## Authority and source material

The wiki is based on:

- [`docs/spec/README.md`](../../docs/spec/README.md) — the overall language model.
- [`docs/spec/grammar.ebnf`](../../docs/spec/grammar.ebnf) — the grammar draft.
- [`docs/spec/decisions.md`](../../docs/spec/decisions.md) — locked decisions.
- [`docs/spec/PROVER.md`](../../docs/spec/PROVER.md) — measured prover capabilities.
- [`docs/spec/CONTEXT.md`](../../docs/spec/CONTEXT.md) — companion propositions.
- [`docs/spec/THEOREMS.md`](../../docs/spec/THEOREMS.md) — theorem library and tactics.
- [`docs/spec/PROGRESS.md`](../../docs/spec/PROGRESS.md) — implementation status.
- [`stdlib/`](../../stdlib/) — the actual v1 standard library.
- [`examples/`](../../examples/README.md) — runnable, checked programs.
- [`tests/conformance/cases/`](../../tests/conformance/README.md) — behavior
  regression cases.

## Conventions used in this wiki

- Code blocks marked `subl` are Sublimation Omega source.
- Snippets are deliberately small and mirror existing examples or conformance
  cases. Some snippets omit `main` for brevity; a runnable program needs a
  `main(): IO[Null]` entry point (or a `.subs` script, which gets one
  automatically).
- Diagnostics are quoted by code, for example `E-NOT-TERMINATING`. Messages are
  usually in Chinese; codes and identifiers are English.
- “Current working tree” means the checkout you are reading, including
  uncommitted changes. “Spec” means `docs/spec/`.

## Related documents

- [Repository README](../../README.md)
- [Language spec overview](../../docs/spec/README.md)
- [Examples index](../../examples/README.md)
- [LSP README](../../crates/subl-lsp/README.md)
- [Conformance harness](../../tests/conformance/README.md)