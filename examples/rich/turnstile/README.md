# Turnstile

A deterministic gate/workflow simulation.

- `Gate` and `Event` are ADTs; `step` is a pure transition function returning
  `Result[Gate, Str]`.
- `replay` folds a list of events, short-circuiting on the first bad transition.
- `insertCoin`, `groupPass` and `closeGate` carry `$` / `$1` / `$2`
  postconditions, proved at the call sites.
- `Describe` is a trait implemented by `Gate` and `Event` through extension
  functions; values are used through the trait type.
- `do` sequences the final IO trace.

Run:

```powershell
cargo run -q -p subl-frontend -- check examples/rich/turnstile
cargo run -q -p subl-frontend -- emit examples/rich/turnstile -o target/demo.sir
cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist
node target/dist/main.mjs
```