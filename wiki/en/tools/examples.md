# Examples

[Back to English Wiki](../README.md) | [中文](../../zh/tools/examples.md)

> The commands on this page were executed; `./scripts/run-examples.ps1` reported PASS for every example it discovered during verification.

## Layout

An example directory usually contains:

```text
example/
├─ main.subl
├─ expected.txt
└─ .settings      # optional; often mounts stdlib
```

A single-file example such as `examples/hello.subl` has no `.settings`.

## Tour

| Example | What it shows |
|---|---|
| `examples/hello.subl` | smallest program: prints `hello` |
| `examples/calculator/` | ADT, recursive evaluator, `Result`, `$n` contracts, call-site proof |
| `examples/inventory/` | records, `List`, higher-order functions, `Show` witness |
| `examples/sorting/` | comparators as values, sort/filter/map |
| `examples/traits/` | trait values, witness dispatch, implicit upcast |
| `examples/mutual/` | mutual recursion and termination checking |
| `examples/text-io/` | `IO`, `do`, `<-`, files |
| `examples/proofs/propositional/` | `∵ ∴`, conjunction elimination, strategies |
| `examples/proofs/quantifiers/` | `∀` instantiation, `∃` witness |
| `examples/proofs/linear-arithmetic/` | linear arithmetic over `Int` / `Rat` |
| `examples/proofs/nat-induction/` | automatic Nat induction |
| `examples/proofs/adt-induction/` | structural induction over `List` |
| `examples/proofs/theorem-library/` | `@theorem` registration and reuse |
| `examples/proofs/proof-if/` | proof-level `if` |
| `examples/proofs/case-analysis/` | proof-level `when` case split |
| `examples/proofs/strategies/` | `#simp` / `#linarith` / `#auto` |
| `examples/proofs/context-filter/` | branch context and filter postconditions |
| `examples/proofs/context-tour/` | contracts, contexts, companion facts, branches, strategies |
| `examples/proofs/irrational-power/` | there exist irrational x, y with rational x^y |
| `examples/large-interpreter/` | multi-module interpreter (lexer / parser / eval / pretty) |

## Run one example

Single file:

```powershell
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o hello-dist
node hello-dist/main.mjs
```

Project directory:

```powershell
cargo run -q -p subl-frontend -- check examples/calculator
cargo run -q -p subl-frontend -- emit examples/calculator -o calc.sir
cargo run -q -p subl-backend-js -- build calc.sir -o calc-dist
node calc-dist/main.mjs
```

`calculator` expected output (see `examples/calculator/expected.txt`):

```text
13
error
5
```

## Run everything

```powershell
./scripts/run-examples.ps1
```

The script compiles, builds and runs each example in a temporary directory and compares against `expected.txt`. Verification output:

```text
PASS .\examples\calculator
PASS .\examples\inventory
PASS .\examples\large-interpreter
PASS .\examples\mutual
PASS .\examples\proofs\adt-induction
PASS .\examples\proofs\context-filter
PASS .\examples\proofs\context-tour
PASS .\examples\proofs\irrational-power
PASS .\examples\proofs\linear-arithmetic
PASS .\examples\proofs\nat-induction
PASS .\examples\sorting
PASS .\examples\text-io
PASS .\examples\traits
all examples passed
```

## Verified

- Command: `./scripts/run-examples.ps1`
- Result: `all examples passed`
- Reference: [examples/README.md](../../../examples/README.md)
