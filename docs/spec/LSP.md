# LSP v2

`crates/subl-lsp` is a stdio JSON-RPC language server. v2 adds an interactive
proof state on top of the existing editing and navigation features.

## Capabilities

| Capability | Method | v2 additions |
|---|---|---|
| Diagnostics | `textDocument/publishDiagnostics`, `textDocument/diagnostic`, `workspace/diagnostic` | proof goal/context notes for `E-CANNOT-PROVE` / `E-STRATEGY-FAIL` |
| Hover | `textDocument/hover` | hovering a `∴` / `∵` statement shows the goal, context and status |
| Completion | `textDocument/completion` | proof snippets: `axiom`, `auto`, `forward`, `backward`, `resolution`, `simp`, `ring`, `linarith`, `peano`, `if-proof`, `when-proof`, `witness` |
| Inlay hints | `textDocument/inlayHint` | `✓` / `✗` goal hints on proof statements |
| Code lens | `textDocument/codeLens` | function proof summary and a per-goal “goal” lens |
| Code actions | `textDocument/codeAction` | “Show proof context” for failed proofs |
| Commands | `workspace/executeCommand` | `subl.showGoal` (goal at a position), `subl.showProofStatus` (document proof summary), `subl.analysisStats` (incremental counters) |
| Interactive proof state | `subl/proofState` | custom v2 request |
| Analysis stats | `subl/analysisStats` | custom v2 request |
| Text sync | `textDocument/didOpen` / `didChange` / `didSave` | incremental UTF-16 edits |

The server advertises the custom entry points under
`capabilities.experimental.subl`.

## Completion and hover

- Engine builtins `print` and `toStr` complete even though they have no source
  declaration; they also have hover text and signature help.
- Inside a `do` block, IO-returning functions and `print` are ranked first.
- Type positions (`param: …`, `var x: …`, return types) only offer type-like
  symbols and primitive types.
- Completion is suppressed inside string literals and comments.
- Trigger characters include `.`, `:`, `#`, `{`, `(`, `,`, `@` and `=`.
- Hover uses the token under the cursor as its range, shows the symbol kind and
  signature, and includes contiguous `//` documentation comments. Hovering an
  identifier inside a proof statement prefers the identifier's own info; the
  full proof state is shown on `∴` / `∵` and on whitespace.
- Hover honors the client's `textDocument.hover.contentFormat`; clients that
  only accept plain text get a Markdown-stripped fallback.

## `subl/proofState`

Request params are the standard `TextDocumentPositionParams`:

```json
{
  "textDocument": { "uri": "file:///.../main.subl" },
  "position": { "line": 4, "character": 8 }
}
```

The result is a proof state (or `null` when the cursor is not inside a
function):

```json
{
  "function": "f",
  "goal": {
    "text": "n > 0",
    "kind": "assert",
    "proven": true,
    "range": { "...": "..." }
  },
  "goals": [ ... ],
  "hypotheses": [
    { "text": "n > 0", "kind": "axiom", "range": { "...": "..." } }
  ],
  "locals": [
    { "text": "n : Nat", "kind": "local (parameter)", "range": null }
  ],
  "preconditions": ["n > 0"],
  "postconditions": ["n + 1 > 0"],
  "solved": true,
  "range": { "...": "..." }
}
```

The same state is rendered as Markdown by proof hover and by the
`subl.showGoal` command.

## Incremental model

- Per-file lex/parse products are cached by `(file id, content hash, script)`.
- A unit is re-lowered only when its content signature changes; a no-op edit
  reuses the previous IR.
- On a real edit, unchanged files reuse cached parses; only the changed file is
  reparsed.
- Per-file diagnostics are cached by `(document version, IR allocation)`, so a
  repeated pull (or a republish on an unrelated event) does not rebuild the
  batch.
- `subl/analysisStats` / `subl.analysisStats` returns counters such as
  `parses`, `parse_hits`, `lowerings`, `signature_reuses`, `units_compiled`,
  `diag_computes`, `diag_hits` and the last parse/lower/compile times.

The regression test
`analysis::tests::parse_cache_reuses_unchanged_files_and_skips_noop_compiles`
checks the one-file-edit and no-op paths.

## Limitations

- Lowering is still whole-unit: a changed project file re-lowers the unit. The
  parse cache avoids re-parsing unchanged files.
- The obligation graph/cache is produced by lowering; a future LSP increment
  plan can use its `invalidate_span` hook for fine-grained invalidation.
- Proof context is a cursor view over HIR/source; it does not re-run the
  prover or expose a tactic state machine.