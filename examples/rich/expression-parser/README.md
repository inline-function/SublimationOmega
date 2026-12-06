# Expression parser

A token-level parser and pretty-printer for expressions with `+` and `*`.

- `Token`, `Expr` and `ParseError` are all ADTs.
- `parseAtom` / `parseTerm` / `parseExpr` form a mutually recursive descent
  parser; the explicit `fuel` parameter decreases on recursive calls so the
  termination checker accepts the cycle.
- `parseAll` rejects trailing tokens; every failure is a `ParseError` value.
- `render` produces fully parenthesized output, making precedence explicit.

Run:

```powershell
cargo run -q -p subl-frontend -- check examples/rich/expression-parser
cargo run -q -p subl-frontend -- emit examples/rich/expression-parser -o target/demo.sir
cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist
node target/dist/main.mjs
```