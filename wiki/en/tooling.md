[中文](../zh/tooling.md) | English

# Tooling

The repository ships four crates:

| Crate | Role |
|---|---|
| `subl-ir` | Shared IR data model, binary container, deterministic dump |
| `subl-frontend` | Lexer, parser, lowering, type/proof checking, `.sir` writer |
| `subl-backend-js` | `.sir` → runnable ES modules |
| `subl-lsp` | Stdio Language Server Protocol implementation |

## Command-line workflow

### Check

```powershell
cargo run -p subl-frontend -- check examples/hello.subl
cargo run -p subl-frontend -- check examples/calculator
```

A path may be a file or a directory. Directories are compiled as projects.
On success the frontend prints `ok: <path>`. Diagnostics go to stderr.

Exit codes:

- `0` — success;
- `1` — diagnostics with errors;
- `2` — I/O or IR error.

### Emit

```powershell
cargo run -p subl-frontend -- emit examples/calculator -o calculator.sir
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt
```

`emit` writes a binary `.sir` package. `--dump-ir` additionally writes a
deterministic text rendering. The IR is a rich semantic package: CST, HIR,
types, symbols, proofs, modules, scopes, resolutions and diagnostics. The
binary container has a magic/format/schema header and CRC; a schema mismatch is
rejected instead of silently misread.

### Dump

```powershell
cargo run -p subl-frontend -- dump calculator.sir
```

`dump` prints the text rendering of an existing IR package. It is useful for
reviewing what the frontend inferred and for golden tests.

### Build

```powershell
cargo run -p subl-backend-js -- build calculator.sir -o dist
node dist/main.mjs
```

`build` writes `dist/main.mjs` and `dist/runtime.mjs`. The `--sourcemap` flag is
currently reserved and has no effect.

## Diagnostics

Diagnostics have the form:

```text
Error[E-NOT-TERMINATING]: ...
  --> path:line:col
  note: ...
```

Messages are typically Chinese; codes and identifiers are English (D-020).
Codes are stable; message text may evolve. Warnings include `W-UNUSED-IO`,
`W-ARROW-BLOCK` and `W-NO-COMMON-PROP`.

The conformance harness compares only `Severity::Error` codes, in production
order. A warning never fails a conformance case by itself.

## Language server

Build:

```powershell
cargo build -p subl-lsp
# point your editor's LSP client at target/debug/subl-lsp.exe
```

The server speaks JSON-RPC over stdio and never writes non-protocol data to
stdout; logs and framing errors go to stderr. See
[`crates/subl-lsp/README.md`](../../crates/subl-lsp/README.md).

### Protocol surface

- Lifecycle: `initialize`, `initialized`, `shutdown`, `exit`, workspace folders
  and configuration notifications. On `initialized` it registers watchers for
  `**/.settings`, `**/*.subl` and `**/*.subs`.
- Documents: open/change/close/save, full and incremental sync, version
  tracking, UTF-16 position mapping.
- Diagnostics: push (`textDocument/publishDiagnostics`) and pull
  (`textDocument/diagnostic`, `workspace/diagnostic`) with result IDs, related
  documents and unchanged reports. Compiler severity, code, span and version
  are preserved.
- Navigation: hover, definition, type definition, references, document
  highlights, document symbols, workspace symbols.
- Language features: scope- and type-aware completion, signature help for
  functions and struct constructors, rename + prepare rename (globals and
  scope-aware locals), call hierarchy.
- Editing: diagnostic-driven quick fixes (unknown names/fields/methods,
  module-qualified names, exhaustiveness, missing `axiom`, proof-strategy
  switches), generated function/struct/contract skeletons, document and range
  formatting (trailing whitespace / final newline), optional format-on-save via
  `workspace/applyEdit`.
- Editor features: semantic tokens (full), inlay hints (inferred types,
  parameter names, constructor fields, `$n` contract mapping), proof-status
  code lenses, folding ranges, selection ranges.
- Incremental analysis: compilation units have a content signature (file
  hashes, `.settings`/mount metadata, trusted modules). An unchanged signature
  reuses the previous IR. Per-file lexer/parser products are cached by
  `(file id, content hash)` and deep-cloned on reuse, so a one-file edit only
  reparses that file. Counters (`parses`, `parse_hits`, `lowerings`,
  `signature_reuses`, timings) are exposed through `AnalysisHost::stats()` and
  logged when `SUBL_TIMING=1`.

### Known LSP gaps

- Lowering is whole-unit: an edit re-lowers its compilation unit even when only
  one file changed. There is no per-file lowering API yet.
- Hover does not resolve host `@root` builtins unless they appear in the IR
  symbol table.
- Formatting normalizes only trailing whitespace and the final newline; it is
  not a full pretty-printer.
- Cancellation is cooperative between messages (single-threaded server), not
  mid-compilation.
- Type hierarchy is not implemented; call hierarchy is.

## Tests

### Unit/integration tests

```powershell
cargo test --workspace
```

### Conformance suite

Each case is a directory:

```text
tests/conformance/cases/<name>/
├─ main.subl
├─ expect/stdout.txt        # exact stdout, including final newline
├─ expect/diagnostics.txt   # error codes, one per line
└─ out/                     # generated, ignored
```

`diagnostics.txt` is compared only for `Severity::Error`, in production order.
If any error is produced, the backend is not run and only diagnostics are
compared. A case with an empty `diagnostics.txt` must compile and run.

Run:

```powershell
cargo test -p subl-backend-js --test conformance
```

The harness compiles, emits, builds and runs cases with bounded parallelism
(up to 8 workers). Independent cases can run concurrently.

### Example runner

```powershell
./scripts/run-examples.ps1
```

The runner finds every `examples/**/main.subl`, compiles it (as a project if a
`.settings` exists, otherwise as a file), builds it, runs `node dist/main.mjs`,
and compares stdout with `expected.txt`. It prints `PASS`/`FAIL` per example.

## Timing and performance

Enable phase timing with:

```powershell
$env:SUBL_TIMING = "1"
cargo run -p subl-frontend -- check examples/large-interpreter
```

The frontend logs project load, parse, lower and total timings, plus individual
function/extension timings above a threshold. The LSP also logs incremental
analysis counters when this variable is set. See
[`docs/spec/PERF.md`](../../docs/spec/PERF.md).

## Formatting and linting

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

The language's own formatter is intentionally minimal (trailing whitespace and
final newline only). Use the repository's Rust tooling for Rust code.

## Practical workflow

1. `check` the project for parse/type/proof errors.
2. Add a focused conformance case if you change semantics.
3. `emit --dump-ir` when you need to inspect types, symbols or proof facts.
4. `build` and run `node dist/main.mjs` for behavior.
5. Run the full conformance suite and `scripts/run-examples.ps1` before
   committing.

No `git commit` is performed by this wiki; the repository state is left for the
maintainer to review.