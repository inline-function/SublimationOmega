# subl-lsp

A stdio Language Server Protocol implementation for Sublimation Omega.

## Usage

```powershell
cargo build -p subl-lsp
# Point your editor's LSP client at target/debug/subl-lsp.exe
```

The server never writes to stdout except for JSON-RPC frames. Logging and
framing errors go to stderr.

## Implemented protocol surface

- Lifecycle: `initialize`, `initialized`, `shutdown`, `exit`, workspace folders
  and configuration notifications. On `initialized` the server registers
  file watchers for `**/.settings`, `**/*.subl` and `**/*.subs`.
- Documents: open/change/close/save, full and incremental sync, version
  tracking and UTF-16 position mapping.
- Diagnostics: push (`textDocument/publishDiagnostics`) *and* pull
  (`textDocument/diagnostic`, `workspace/diagnostic`) with result IDs, related
  documents and unchanged reports. Compiler severity/code/span and version are
  preserved.
- Navigation: hover, definition, type definition, references, document
  highlights, document symbols and workspace symbols.
- Proof bindings: `axiom p`, `@theorem fun h`, `#simp[...]`, `∀ n. …` /
  `∃ n. …` binders and `∃ x = e, … . prop` witnesses are resolved by
  hover (binding info), go-to-definition (the declaration identifier) and
  references (declaration plus usages).
- Language features: completion (scope- and type-aware, including do-block
  IO ranking), signature help (functions, struct constructors and engine
  builtins `print`/`toStr`), rename + prepare rename (globals and scope-aware
  locals), call hierarchy.
- Hover shows the symbol kind, signature and contiguous `//` documentation,
  uses the token under the cursor as its range, and falls back to plain text
  when the client does not accept Markdown. `print`/`toStr` and primitive types
  have built-in explanations. Hovering an identifier inside a proof statement
  shows that identifier's info instead of the whole proof state.
- Editing: diagnostic-driven quick fixes (unknown names/fields/methods,
  module-qualified names, exhaustiveness, missing `axiom`, proof-strategy
  switches), generated function/struct/contract skeletons, document and range
  formatting (trailing whitespace / final newline), optional format-on-save via
  `workspace/applyEdit`.
- Editor features: semantic tokens (full), inlay hints (inferred types,
  parameter names, constructor fields, `$n` contract mapping), proof-status code
  lenses, folding ranges and selection ranges.

## Design notes

- Compilation is delegated to `subl-frontend`'s public lexer, parser and
  lowering APIs. `analysis.rs` assembles a project from in-memory buffers so
  unsaved editor buffers are overlaid without writing to disk.
- **Incremental analysis** (`incremental.rs`):
  - every compilation unit has a content signature (file hashes,
    `.settings`/mount metadata and trusted modules); if the signature is
    unchanged the previous IR is reused without lowering;
  - per-file lexer/parser products are cached by `(file id, content hash)` and
    deep-cloned on reuse, so a one-file edit only reparses that file;
  - counters (`parses`, `parse_hits`, `lowerings`, `signature_reuses`,
    timings) are available through `AnalysisHost::stats()` and are logged to
    stderr when `SUBL_TIMING=1` is set.
- Local rename and completion scoping are reconstructed from the public AST
  plus token spans (`locals.rs`); ambiguous bindings cause a clear error rather
  than a wrong edit.
- Type-aware completion/hints use only the public IR (`TypeTable`, HIR symbol
  table, `Resolutions`); `typeinfo.rs` contains the best-effort expected-type
  and receiver-type analysis.
- Hover, navigation and workspace symbols are built from the IR symbol table,
  HIR types and CST spans. Document symbols and locals use the frontend AST.

## Known gaps

- Lowering is still whole-unit: an edit re-lowers its compilation unit even
  when only one file changed. The parse cache (and signature short-circuit)
  removes lexing/parsing work and all work for no-op edits, but there is no
  per-file lowering API in `subl-frontend` to reuse.
- Hover covers the engine builtins `print`/`toStr`; other host `@root` builtins
  are resolved when they appear in the IR symbol table (for example after
  mounting `stdlib`).
- Formatting intentionally normalizes only trailing whitespace and the final
  newline; it is not a full pretty-printer.
- Cancellation is cooperative between messages (the server is single-threaded),
  not mid-compilation.
- Type hierarchy is not implemented (call hierarchy is).