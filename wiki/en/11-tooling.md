# Tooling

[中文](../zh/11-tooling.md) | English

This chapter covers day-to-day commands: build, test, LSP, and debugging
switches.

## 1. Build

From the repository root:

```powershell
cargo build --workspace
```

Outputs:

```text
target/debug/subl-frontend.exe
target/debug/subl-backend-js.exe
target/debug/subl-lsp.exe
```

Build one crate:

```powershell
cargo build -p subl-frontend
cargo build -p subl-backend-js
cargo build -p subl-lsp
```

## 2. Frontend commands

### `check`

```powershell
target/debug/subl-frontend.exe check hello.subl
target/debug/subl-frontend.exe check my-project
```

Runs lexing, parsing, type checking, contracts, and proofs, but emits no `.sir`.

Success:

```text
ok: hello.subl
ok: my-project
```

Failures go to stderr and return a non-zero exit code.

### `emit`

```powershell
target/debug/subl-frontend.exe emit hello.subl -o hello.sir
target/debug/subl-frontend.exe emit my-project -o demo.sir
```

Produces binary IR.

Readable IR:

```powershell
target/debug/subl-frontend.exe emit hello.subl -o hello.sir --dump-ir hello.ir.txt
```

### `dump`

```powershell
target/debug/subl-frontend.exe dump hello.sir
```

Renders an existing `.sir` as text.

## 3. Backend

```powershell
target/debug/subl-backend-js.exe build hello.sir -o dist
node dist/main.mjs
```

The output directory contains `main.mjs` and `runtime.mjs`. The runtime needs
Node 24.

## 4. Tests

All Rust tests:

```powershell
cargo test --workspace
```

Conformance:

```powershell
cargo test -p subl-backend-js --test conformance
```

Each case lives in `tests/conformance/cases/<name>/`:

```text
main.subl
expect/stdout.txt
expect/diagnostics.txt
out/                 # generated
```

Rules:

- With no errors: compile, emit, run, and compare stdout exactly.
- With errors: compare error codes only; do not run.
- Cases that use the standard library mount it through their own `.settings`.

End-to-end examples:

```powershell
.\scripts\run-examples.ps1
```

It runs every project with `main.subl` under `examples/` and compares against
`expected.txt`.

## 5. Formatting and linting

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

There is no separate CLI formatter. The LSP offers limited formatting: trim
trailing whitespace and ensure a final newline.

## 6. LSP

Build:

```powershell
cargo build -p subl-lsp
```

Point your editor’s LSP client at:

```text
target/debug/subl-lsp.exe
```

The server speaks stdio JSON-RPC. Stdout is reserved for protocol frames; logs
go to stderr.

Features:

- push and pull diagnostics
- hover, definition, type definition, references, document highlights
- document and workspace symbols
- scope- and type-aware completion
- signature help for functions and constructors
- rename and prepare rename (global and local)
- call hierarchy
- quick fixes: unknown names, unknown fields/methods, module qualification,
  exhaustiveness, missing `axiom`, strategy switches
- generated function/struct/contract skeletons
- document and range formatting
- semantic tokens
- inlay hints: inferred types, parameter names, constructor fields, `$n`
  contract mapping
- proof-status code lenses
- folding and selection ranges

Not implemented:

- type hierarchy
- a full pretty-printer
- mid-compilation cancellation (cooperative between messages only)

## 7. Incremental analysis

The LSP caches analysis:

- If the whole compilation unit’s content signature is unchanged, the previous
  IR is reused.
- If one file changes, only that file is re-parsed; other lexer/parser results
  are deep-cloned from cache.
- Open unsaved buffers overlay the on-disk versions.

Enable timing:

```powershell
$env:SUBL_TIMING=1
```

The LSP logs parse hits, lowering counts, and timings to stderr.

Note: lowering is still whole-unit. A one-file edit avoids reparsing every
file, but it still lowers the entire unit.

## 8. Performance debugging

The frontend also reads `SUBL_TIMING`:

```powershell
$env:SUBL_TIMING=1
target/debug/subl-frontend.exe check my-project
```

It prints:

```text
timing load=...
timing parse=...
timing lower=...
timing total=...
```

For a large project, check whether parse or lowering dominates.

## 9. Reading diagnostics

Format:

```text
Error[E-CODE]: message
  --> path:line:col
  note: ...
```

Read the code first, then the location, then the notes.

Common order:

1. Does the name exist? Is the module mounted?
2. Do the types match? Can generics be inferred?
3. Is `when` exhaustive?
4. Can the contract be proved?
5. Does recursion decrease?

## 10. Command summary

```powershell
cargo build --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p subl-backend-js --test conformance
.\scripts\run-examples.ps1
```

Requires Rust 1.87, Node 24, and PowerShell for the repository scripts.