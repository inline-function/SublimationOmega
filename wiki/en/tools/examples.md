# Examples tour

[中文版](../../zh/tools/examples.md) · [Getting started](../getting-started.md)

The most honest "example programs" in this repository are the
conformance cases: `tests/conformance/cases/<name>/` each holds a tiny
program (`main.subl`), sometimes a `.settings` mount and a stdin file,
and the expected results in `expect/stdout.txt` (exact output) and
`expect/diagnostics.txt` (expected error codes; empty means "must
compile"). Every case below can be run by hand:

```sh
cargo run -p subl-frontend -- emit tests/conformance/cases/hello -o /tmp/hello.sir
cargo run -p subl-backend-js -- build /tmp/hello.sir -o /tmp/hello-out
node /tmp/hello-out/main.mjs     # hello
```

## Start here (basics)

| Case | What it shows | Output |
|---|---|---|
| `hello` | entry point, `print` | `hello` |
| `params` | plain function + `toStr` | `5` |
| `fib` | recursion | `55` |
| `fact` | if-expression recursion | `120` |
| `range-basic` | `1..10` inclusive range, stdlib | `10 55 0 1 5 14 1` (one per line) |
| `rat-ops` | `Rat` arithmetic & comparison | `2 1 3/4 3 3/2 gt eq` |
| `bool-surface` | `Bool = True \| False` surface form, `is True` | `true` |
| `field-access` | struct fields | `小明` |

## Types & functions

| Case | What it shows |
|---|---|
| `generic-identity` | `identity[T]` inference |
| `generic-struct` | `Box[T]`, explicit `Box[Nat]` vs inferred |
| `tuple-type-v1` | tuple types, destructure, tuple `is` patterns |
| `var-destructure-v1` | `var (a, b) = p` |
| `shadowing-v1` | `var` shadowing; inner block scopes |
| `numeric-is-narrowing` | `is Nat`/`is Int` on `Rat`; context-sensitive `/` |
| `lambda-syntax-v1` | every lambda spelling |
| `lambda-implicit-dollar` | `{ $ * 2 }` |
| `lambda-zero` | zero-argument lambda `{ 1 }` |
| `apply-receiver` / `run-receiver` | receiver blocks with `self` |
| `local-function-recursion` | recursive local functions in `do` |
| `if-is-v1` | `is` binding constructors, tuples, traits, types in `if` |

## Pattern matching & flow

| Case | What it shows |
|---|---|
| `flow-narrowing` | field access after `is Circle(r)` narrowing |
| `bool-when-exhaustive` | `when` over `Bool` and over `x == 0` |
| `qualified-pattern` | `a::User(n)` patterns across modules |

## Traits & generics

| Case | What it shows |
|---|---|
| `generic-show` | `[T: Show]` constraint + extension method |
| `extension-top` | plain extension-method calls |
| `extension-pre-post` | contracts on extension methods |

## Contracts & proofs

| Case | What it shows |
|---|---|
| `precondition` | `<b ≠ 0>` precondition discharged by `axiom` |
| `contract-param-refs` | `$1` parameter references, companion facts |
| `refine-nat` | `Int<$ >= 0>` used where `Nat` is expected |
| `proof-basic` | `axiom p`, `axiom p → q`, `∴ q` |
| `prove-farkas` | inconsistent arithmetic hypotheses → `False` |
| `prove-induction` | `∀ n. (n:Nat) → …` goal with trivial body |
| `prove-quantifiers` | `∀`/`∃` propositions |
| `assert-therefore` | `axiom` + `∴` inside `do` |
| `natural-definition-eq` | `∴ inc(2) = 3` — definitions usable as facts |
| `defset-basic` | `defset` set definitions with opaque membership |

## IO

| Case | What it shows |
|---|---|
| `io-sequence` | ordered `print`s in `do` |
| `io-do-readline` | prompt + `readLine()` (`stdin.txt` drives it) |
| `io-bind` | `<-` binding; write/read a file; `do {}` lifting |
| `io-parallel` | `par2Result` over files, `Ok`/`Err` handling |
| `io-result` | `Result`-returning IO |

## Modules & stdlib

| Case | What it shows |
|---|---|
| `modules` | `mount tool`, qualified `tool::six(2)` → `12` |
| `nested-modules` | `tool::deep::triple(3)`; function as value |
| `root-stdlib` | a project-local `stdlib/` (one `@root`) mounted by name → `8` |
| `stdlib-collections` | `setAdd`/`setSize`, `mapPut`/`mapGet` |
| `stdlib-list-index-slice-sort` | `listGet`, `listSlice`, `listSort` over a hand-built list |
| `match-container-length` | proving facts about a user-made list type |

## Breaking things on purpose (negative cases)

Each of these has a non-empty `expect/diagnostics.txt`:

| Case | Expected code |
|---|---|
| `not-exhaustive` | `E-NOT-EXHAUSTIVE` |
| `proof-failing` | `E-CANNOT-PROVE` |
| `precondition-failing` | `E-CANNOT-PROVE` |
| `local-function-loop-fail` | `E-NOT-TERMINATING` |
| `unbound-name` | `E-UNBOUND-NAME` |
| `kernel-profile-strategy` | `E-STRATEGY-NOT-IN-PROFILE` (`#auto` in kernel) |
| `root-untrusted` | `E-ROOT-NOT-TRUSTED` |
| `extension-ambiguous` | `E-AMBIGUOUS-EXTENSION` |

## How to use the tour

1. Pick a case, read `main.subl` (usually under 30 lines).
2. Read `expect/stdout.txt` — that is the promise; run the pipeline
   above and compare.
3. For failing cases, read `expect/diagnostics.txt`, then
   [Error codes](../guides/errors.md) for the fix.
4. Copy the shape into your own project — remember to compile the
   directory, not the file.
