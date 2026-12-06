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
| `proofs/propositional/` | manual `∵ ∴`, conjunction elimination, strategies |
| `proofs/quantifiers/` | `∀` instantiation, `∃` witness search |
| `proofs/linear-arithmetic/` | Farkas / linear arithmetic over `Int` and `Rat` |
| `proofs/nat-induction/` | automatic Nat induction for linear goals |
| `proofs/adt-induction/` | structural induction over `List` (append length) |
| `proofs/theorem-library/` | `@theorem` registration and reuse |
| `proofs/proof-if/` | proof-if (`if [P] { ... } else { ... }`) common propositions |
| `proofs/case-analysis/` | proof-when case split (`when [P ∨ Q]`) |
| `proofs/strategies/` | `#simp` / `#linarith` / `#auto` |
| `proofs/context-tour/` | full context tour: natural facts, contracts, `$`/`$n`, companions, branches, struct constraints, theorem reuse, witnesses, strategies, arithmetic/induction |
| `proofs/irrational-power/` | there exist irrational `x, y` with rational `x^y` |

Run everything:

```powershell
./scripts/run-examples.ps1
```