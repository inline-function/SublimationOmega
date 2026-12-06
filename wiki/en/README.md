# Sublimation Omega Language Wiki

[中文](../zh/README.md) | English

Sublimation Omega is a small, statically typed functional language built around
three ideas:

- **Pure functions**: no hidden effects; inputs determine outputs.
- **Totality**: recursion must make some argument structurally smaller, and the
  compiler checks it.
- **Contracts in the source**: preconditions, postconditions, struct
  constraints, and `@theorem`s are checked by a built-in prover.

Effects live in `IO[T]`. `var` binds once, there is no assignment, and there are
no `for` or `while` loops.

## What you can do after this wiki

- Install the toolchain, compile, and run your first program.
- Read and write `struct`s, unions, generics, `trait`s, lambdas, and patterns.
- Describe functions with pre/postconditions and know when the prover can
  discharge them.
- Organize multi-module projects, use the standard library, and work with
  files, concurrency, and streams.
- Know where to look when the compiler reports an error.

## Reading order

1. [Getting started](01-getting-started.md) — toolchain, first program, project layout
2. [Syntax](02-syntax.md) — literals, expressions, statements, patterns, precedence
3. [Types](03-types.md) — `Nat`/`Int`/`Rat`, subtyping, unions, generics
4. [Functions and traits](04-functions.md) — functions, lambdas, recursion, extensions, traits
5. [Data and patterns](05-data-and-patterns.md) — `struct`s, unions, `when`, exhaustiveness
6. [Contracts](06-contracts.md) — preconditions, postconditions, `$`, `$n`
7. [Proofs](07-proofs.md) — propositions, strategies, induction, theorems
8. [Modules and projects](08-modules.md) — directory modules, `.settings`, `.subs`
9. [IO](09-io.md) — `IO[T]`, `do`, `<-`, files, concurrency, streams
10. [Standard library](10-stdlib.md) — List, Option, Result, Set, Map, Math, String
11. [Tooling](11-tooling.md) — CLI, tests, LSP, incremental analysis
12. [Examples](12-examples.md) — what each example demonstrates
13. [Errors and limits](13-errors-and-limits.md) — common errors, checklist, boundaries

## Two conventions

- `stdlib::` means the standard library. Projects that use it must mount
  `stdlib`; the next chapter shows how.
- `print` and `toStr` are compiler builtins. They do not require the standard
  library.

## A complete program

```subl
struct Item(name: Str, price: Nat)

fun total(items: stdlib::List[Item]): Nat =
    stdlib::listSum(stdlib::listMap(items, { item => item.price }))

fun main(): IO[Null] = do {
    var items = stdlib::Cons(
        Item("apple", 3),
        stdlib::Cons(Item("pear", 5), stdlib::Nil),
    )
    print(toStr(total(items)))
    print(toStr(stdlib::listSum(1..5)))
}
```

Output:

```text
8
15
```

Do not worry if some symbols are still unfamiliar. Every chapter starts from a
small example and explains the pieces.