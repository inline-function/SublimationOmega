# Theorem kit

Reusable `@theorem` declarations plus proof-driven call sites.

- `mirrorSize` / `mirrorTotal`: structural induction over a binary tree.
- `mapLength` / `filterBound`: container lemmas over `stdlib::List`.
- `doublePositive`: pre/post theorem reused with `∵ ... ∴ ...`.
- `squeeze`: linear arithmetic (Farkas) turns `x <= y ∧ y <= x` into `x = y`.
- The existential goal `∃ m. m + 1 = 3` is discharged by witness search.

Run:

```powershell
cargo run -q -p subl-frontend -- check examples/rich/theorem-kit
cargo run -q -p subl-frontend -- emit examples/rich/theorem-kit -o target/demo.sir
cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist
node target/dist/main.mjs
```