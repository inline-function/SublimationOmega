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
  and configuration notifications.
- Documents: open/change/close/save, full and incremental sync, version
  tracking and UTF-16 position mapping.
- Diagnostics: `textDocument/publishDiagnostics`, compiler severity/code/span,
  version-aware and project-wide when `.settings` mounts exist.
- Navigation: hover, definition, references, document symbols, workspace
  symbols.
- Language features: completion, signature help, rename + prepare rename.
- Editing: diagnostic-driven quick fixes for unknown names and deterministic
  trailing-whitespace/EOF formatting.
- Editor features: semantic tokens (full), inlay hints, folding ranges and
  selection ranges.
- Protocol robustness: `Content-Length` framing, request cancellation,
  unknown notification tolerance, JSON-RPC error responses.

## Design notes

- Compilation is delegated to `subl-frontend`'s public lexer, parser and
  lowering APIs. `analysis.rs` contains a small project-assembly adapter that
  mirrors `compile_project` so unsaved editor buffers can be overlaid without
  writing to disk. It is the only duplicated compiler orchestration.
- Analysis is cached per compilation unit (one file, or one `.settings`
  project) and invalidated on edits/watched-file events.
- Hover, navigation and workspace symbols are built from the IR symbol table,
  HIR types and CST spans. Document symbols and locals use the frontend AST.

## Known gaps

- Rename currently handles global declarations and their textual references;
  local variables/parameters are not renamed.
- Completion is symbol/local/keyword based and not scope- or type-aware.
- Hover does not resolve host `@root` builtins unless they appear in the IR
  symbol table.
- Formatting intentionally normalizes only trailing whitespace and the final
  newline; it is not a full pretty-printer.
- Pull diagnostics (`textDocument/diagnostic`) are not implemented; diagnostics
  are pushed.
- Cancellation is cooperative between messages (the server is single-threaded),
  not mid-compilation.