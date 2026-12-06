# Geometry

Integer-coordinate geometry with arithmetic contracts.

- `clamp` proves `lo <= $ ∧ $ <= hi` from `lo <= hi`.
- `squash` proves `x = y` from `x <= y ∧ y <= x` using linear arithmetic
  (a Farkas-style obligation).
- `between` checks interval membership as a precondition.
- `Rect` has a struct invariant that is checked on construction.
- Manhattan distance, rectangle containment and midpoint keep the example
  grounded in a small but complete geometry API.

Run:

```powershell
cargo run -q -p subl-frontend -- check examples/rich/geometry
cargo run -q -p subl-frontend -- emit examples/rich/geometry -o target/demo.sir
cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist
node target/dist/main.mjs
```