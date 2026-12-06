# Sublimation Omega examples

Each directory contains a `main.subl` and an `expected.txt`. Directories with a
`.settings` file are compiled as a project (usually to mount `stdlib`); the rest
are single-file programs.

| Example | What it exercises |
|---|---|
| `calculator/` | ADT, recursive evaluator, `Result`, `$n` contracts, call-site proof |
| `inventory/` | records, `List`, higher-order functions, `Show` witness |
| `sorting/` | comparators as values, `listSort` / `listFilter` / `listMap` |
| `traits/` | trait values, witness dispatch, implicit upcast |
| `mutual/` | mutually recursive functions and size-change termination |
| `text-io/` | `IO`, `do`, `<-`, file roots |
| `proofs/linear-arithmetic/` | Farkas / linear arithmetic over `Int` and `Rat` |
| `proofs/nat-induction/` | automatic Nat induction for linear goals |
| `proofs/adt-induction/` | structural induction over `List` (append length) |
| `proofs/context-tour/` | full context tour: natural facts, contracts, `$`/`$n`, companions, branches, struct constraints, theorem reuse, witnesses, strategies, arithmetic/induction |
| `proofs/irrational-power/` | there exist irrational `x, y` with rational `x^y` |
| `proofs/context-filter/` | function-value companion and `filter` membership bridge |

## Rich programs

`rich/` contains larger, end-to-end programs. Each has a `README.md`, a
`.settings` that mounts `stdlib`, and a reproducible `expected.txt`.

| Example | What it exercises |
|---|---|
| `rich/stack-vm/` | stack VM: `Instr`/`VmError` ADTs, recursive interpreter, `Result`, exhaustive `when`, `codeLength` postcondition |
| `rich/ledger/` | contract-rich ledger: struct invariant, `$`/`$1`/`$2`, transaction ADT, branch facts, call-site arithmetic |
| `rich/theorem-kit/` | reusable theorem library: structural induction on trees and lists, `∵`/`∴`, witnesses, Farkas arithmetic |
| `rich/turnstile/` | state machine: ADTs, `Result` short-circuiting, transition postconditions, trait extension, generics, `do` IO |
| `rich/expression-parser/` | recursive-descent parser and serializer: precedence, fuel-based termination, error values |
| `rich/geometry/` | integer geometry and linear-arithmetic contracts: interval postconditions, Farkas equality, struct invariants |
| `rich/sales-pipeline/` | higher-order pipelines: records, trait witnesses, lambdas, `filter`/`map`/`fold`/`sort`, function values |

Small retired demos live in `lasatong/` at the repository root. They are kept for
history but are not part of the example test suite.

Run everything:

```powershell
./scripts/run-examples.ps1
```