# 9. Language server (`subl-lsp`)

Source: `crates/subl-lsp/src/` (~7,600 lines): `main.rs` (15),
`server.rs` (1,214), `transport.rs` (298), `documents.rs` (360),
`analysis.rs` (2,753), `incremental.rs` (804), `locals.rs` (929),
`typeinfo.rs` (589), `context.rs` (431), `builtins.rs` (46), `uri.rs` (102),
`handlers/{navigation 1,255, editing 700, structure 237, hierarchy 177, mod 16}`.

## 9.1 Launch and transport

`subl-lsp` takes no flags: it reads JSON-RPC from stdin and writes to stdout
(`main.rs` constructs `Server::new(reader, writer)` and runs it). Logs and
timing lines go to stderr. `transport.rs` implements framing
(`Content-Length` headers), message read/write, and error mapping into
JSON-RPC error objects (`INVALID_PARAMS`, `METHOD_NOT_FOUND`, …).
`position_encoding` is advertised as **UTF-16**, matching LSP defaults and
`documents.rs`’s `LineIndex` mapping between byte offsets and
`Position{line, character}`.

## 9.2 Method support (from the dispatch in `server.rs`)

**Lifecycle / workspace**

| Method | Direction | Notes |
|---|---|---|
| `initialize` | client → server | once only (“initialize may only be sent once”); capabilities below |
| `initialized` | notification | registers `workspace/didChangeWatchedFiles` for `**/*.subl` |
| `shutdown` / `exit` | client → server | clean stop; exit code from `server.exit_code()` |
| `$/cancelRequest` | notification | cancels in-flight work by id |
| `workspace/didChangeConfiguration` | notification | honours `subl.formatOnSave` / `sublimation.formatOnSave` |
| `workspace/didChangeWorkspaceFolders` | notification | add/remove project roots |
| `workspace/didChangeWatchedFiles` | notification | re-index external edits |

**Documents**

`textDocument/didOpen`, `didChange` (incremental sync), `didClose`,
`didSave` (may trigger format-on-save → `workspace/applyEdit` when enabled).
The store (`DocumentStore`) keeps open buffers as an overlay over disk.

**Language features** (`textDocument/…` unless noted)

| Method | Handler module |
|---|---|
| `hover` | navigation |
| `completion` (resolve: false; triggers `. : # { ( , @ =`) | navigation |
| `signatureHelp` (triggers `(`, `,`) | navigation |
| `definition`, `typeDefinition` | navigation |
| `documentHighlight`, `references` | navigation |
| `documentSymbol`, `workspace/symbol` | navigation |
| `prepareRename`, `rename` | navigation |
| `codeAction` (quickfix + refactor kinds) | editing |
| `formatting`, `rangeFormatting` | editing |
| `codeLens` (no resolve) | structure |
| `prepareCallHierarchy`, `callHierarchy/incomingCalls`, `callHierarchy/outgoingCalls` | hierarchy |
| `semanticTokens/full` (legend from `analysis::SEMANTIC_TOKEN_TYPES` / `_MODIFIERS`, range: false) | structure |
| `inlayHint` (no resolve) | structure |
| `foldingRange`, `selectionRange` | structure |
| `diagnostic` (pull), plus `workspace/diagnostic` | analysis |
| `publishDiagnostics` (push, server → client) | both channels supported |

**Custom (`subl/…` and commands)**

| Name | Kind | Purpose |
|---|---|---|
| `subl/proofState` | request | interactive proof state at a position (goal, context, status) |
| `subl/analysisStats` | request | the `AnalysisStats` report string |
| command `subl.showProofStatus` | `workspace/executeCommand` | proof summary for a document URI (or stats if no URI) |
| command `subl.showGoal` | `workspace/executeCommand` | proof state at `(uri, position)` |
| command `subl.analysisStats` | `workspace/executeCommand` | stats string |

Capabilities are advertised in `initialize`’s result (verified list:
UTF-16 positions; incremental sync with save; hover/definition/
typeDefinition/documentHighlight/references/documentSymbol/completion/
signatureHelp/rename (with prepare)/codeAction/formatting (full + range)/
codeLens/callHierarchy/workspaceSymbol/semanticTokens full/inlayHint/
foldingRange/selectionRange/diagnostic provider/executeCommand commands
`[subl.analysisStats, subl.showProofStatus, subl.showGoal]`; workspace
folders supported. `experimental.subl` advertises
`{ proofState: true, analysisStats: true, commands: [...] }`.

## 9.3 Diagnostic channels

Two channels are implemented:

- **Push** (`textDocument/publishDiagnostics`): sent by the server whenever
  a document is analysed and its diagnostics change (`forget_diagnostics`
  clears stale ones on close).
- **Pull** (`textDocument/diagnostic`, `workspace/diagnostic`): the modern
  request/response channel, enabled because the capability declares a
  diagnostic provider with `identifier: "subl"`, `interFileDependencies:
  true`, `workspaceDiagnostics: true`.

Diagnostics come from the frontend’s `IrFile.diags`, mapped to LSP ranges by
`analysis::range_for_span`/`range_in_document`, then decorated
(`to_lsp_diagnostic` in `analysis.rs`, plus `handlers/editing.rs` mapping
codes to quick fixes): `E-NOT-EXHAUSTIVE` offers an “add missing arms”
action, `E-UNKNOWN-FIELD` suggests the closest field, `E-UNBOUND-NAME` /
`E-NAME-UNKNOWN` / `E-TYPE-UNKNOWN` offer “did you mean” candidates from
`closest_symbol`, `E-CANNOT-PROVE`/`E-STRATEGY-FAIL` offer proof-context
actions and strategy snippets, and proof-related diagnostics carry related
information pointing at the proof bindings they mention. Parse failures from
the LSP’s own overlay (e.g. a file currently being edited) surface as a
synthetic `compile_error_diagnostic`.

## 9.4 Analysis host and the incremental model

`AnalysisHost` (`analysis.rs`) owns a per-unit cache. Units are
`UnitKey::Project { root }` (a workspace folder/directory) or
`UnitKey::Single { file }` (a lone file without project context).

`ensure(unit, docs)`:

1. If the cached unit is clean, return it.
2. **Fast signature reuse**: for project units with a cached manifest,
   recompute the unit signature from the manifest and open-document overlay;
   if it equals the cached signature, reuse the entire previous `IrFile`
   (`signature_reuses`).
3. Otherwise compile: project units via `compile_project_with_cache`,
   single files via `compile_single`, using the **parse cache**
   (`incremental::ParseCache`, keyed by content hash: identical text →
   identical parsed AST/CST/diags, `parse_hits`), then whole-unit lowering.
4. Store the result + signature + manifest.

Stats (`AnalysisStats`, surfaced by `subl/analysisStats`) report
`parses`, `parse_hits`, `lowerings`, `signature_reuses`, `units_compiled`,
timings (`last_parse`, `last_lower`, `last_compile`, `total_lower` in
µs/ms), `diag_computes`, `diag_hits`; `parse_reuse_ratio()` is derived.
Invalidation: `invalidate_path`, `invalidate_document`, `invalidate_all`
(called on watched-file changes, folder changes, and didChange/didClose).

What is *coarse*: a changed file invalidates the whole unit and re-runs
whole-unit lowering; the frontend’s `ObligationGraph::invalidate_span`
hook is not wired into this loop (`06-…` §6.6). The parse cache and
signature reuse are the current mitigations.

## 9.10 Proof-state features (the v2 additions)

These make the prover visible inside the editor:

- **`subl/proofState`** (request) and the **`subl.showGoal`** command:
  `context::proof_state(ir, unit, doc, position)` finds the proof binding at
  the cursor (an `axiom`, a `#strategy`, a `∀/∃`, or a `@theorem` name),
  reconstructs the goal/context around it and returns a structured state
  (goal prop text, hypotheses/facts, ✓/✗ proved status). Use it from an
  editor with a custom command binding; plain editors get it through
  hover/inlay hints.
- **`subl.showProofStatus`**: `context::proof_summary(ir, unit, doc)` for a
  whole document (counts and statuses of obligations/proof bindings).
- **Goal hover** (`handlers/navigation.rs::hover`): hovering a prop or a
  `$`/`$n` inside a contract shows its rendered proposition and whether it
  is an obligation that was proved.
- **Proof-status inlay hints** (`handlers/structure.rs::inlay_hints`):
  ✓/✗ marks next to proof obligations (configurable client-side by hint
  kind).
- **Proof-context diagnostics**: diagnostics on `E-CANNOT-PROVE` /
  `E-STRATEGY-FAIL` include the goal and fact context in related info; the
  LSP tests `proof_context.rs`, `proof_diagnostics.rs`, `proof_bindings.rs`,
  `semantic_tokens_proof.rs` pin them.
- **Proof snippets** (completion items in `handlers/navigation.rs`,
  `SNIPPETS` table): `axiom`, `∴`, `∵ … ∴`, `simp[…]`, `ring[…]`,
  `linarith[…]`, `if-proof`/`when-proof` skeletons, `witness` (`∃ x = t . P`)
  — plus, **stale entries**
  `auto[…]`, `forward[…]`, `backward[…]`, `resolution[…]`, `peano[…]`
  whose names the registry no longer accepts (`E-STRATEGY-UNKNOWN`).
  Removing/replacing them is a known small fix (`11-…` §3).
- **Proof bindings** (`analysis::proof_bindings`, `proof_binding_at`):
  the local proof names (`axiom`s, strategy labels, quantifier binders,
  `@theorem` names) extracted from the token stream, used for go-to
  definition, highlight, rename, and semantic tokens inside proof blocks.
- **Semantic tokens** classify proof tokens (`SEMANTIC_TOKEN_TYPES` legend
  includes proof-specific types) so `∀ @theorem #strategy axiom` all colour
  distinctly.

`locals.rs` (929 lines) recovers local variable/proof bindings from CST
structure for scoping-aware completion and rename; `typeinfo.rs` renders type
labels; `builtins.rs` adds `print`/`toStr` (which have no source
declaration) to completion/hover/signature help.

## 9.11 Configuration

- `formatOnSave`: read from `workspace/didChangeConfiguration` settings
  under `subl.formatOnSave` (fallback key `sublimation.formatOnSave`).
  When true, `textDocument/didSave` formats the document and sends a
  `workspace/applyEdit` request to the client.
- Workspace folders determine project roots; files outside any folder use
  single-file units.
- Unknown methods return `METHOD_NOT_FOUND`; malformed params return
  `INVALID_PARAMS` (pinned by `server.rs` unit tests).

## 9.12 Testing the LSP

`crates/subl-lsp/tests/`: `protocol.rs` (1,405 lines; end-to-end framing and
method dispatch over an in-memory pipe), `completion_hover.rs`,
`proof_context.rs`, `proof_diagnostics.rs`, `proof_bindings.rs`,
`semantic_tokens_proof.rs`. Run `cargo test -p subl-lsp`.

Historical caveat: at one point in the project’s history the LSP crate did
not compile because frontend interfaces had drifted (the `lower()` signature,
new AST vectors, `FunAst::is_diverges`, `StmtAst::Strategy::occurrence`, new
prop variants). The interface is large and changes often: if `subl-lsp`
breaks after a frontend change, grep the frontend for the changed
signature/enum and update `analysis.rs`/`incremental.rs` first
(`11-…` §3).
