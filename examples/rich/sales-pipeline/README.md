# Sales pipeline

A small report pipeline that exercises higher-order functions and containers.

- Records and a `Report` trait witness describe sales rows.
- `regionTotal` chains `listFilter`, `listMap` and `listSum`.
- `listSort` + `listFold` produce a stable, readable report string.
- `doubleAll`, `positives` and `applyAll` carry length contracts derived from
  `List.map` / `List.filter`.
- `compose` and `applyTwice` use function values; call sites prove the length
  facts they rely on.

Run:

```powershell
cargo run -q -p subl-frontend -- check examples/rich/sales-pipeline
cargo run -q -p subl-frontend -- emit examples/rich/sales-pipeline -o target/demo.sir
cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist
node target/dist/main.mjs
```