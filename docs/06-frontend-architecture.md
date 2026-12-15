# 6. Frontend architecture and the `.sir` format

Sources: `crates/subl-frontend/src/{lib,main,config,lexer,parser,project,lower,obligations,prove,prove2,strategy,terminate}.rs`,
`prover/`, `prove2/engines.rs`, and `crates/subl-ir/src/*`.

## 6.1 Crate map and responsibilities

| Crate | Lines (this checkout) | Owns | Must not do |
|---|---|---|---|
| `subl-ir` | ~2,700 | The shared semantic data model (`Hir`, `TypeTable`, `Proofs`, `Modules`, `Scopes`, `Resolutions`, `SymbolTable`, `Sources`, `Syntax`), the binary container, the deterministic text dump, `Diagnostic`/`Span`/ids | Type-check or prove anything |
| `subl-frontend` | ~43,500 | Lexing, parsing, project loading, all semantic analysis (lowering), proving, termination, `.sir` packing, the CLI | Emit JavaScript |
| `subl-backend-js` | ~2,200 | `.sir` → `main.mjs` + `runtime.mjs`; owns the Node runtime source | Re-resolve names, re-unify, re-prove |
| `subl-lsp` | ~7,600 | JSON-RPC stdio server, document store, incremental analysis host, navigation/editing/structure handlers, proof-state features | Duplicate compiler semantics (it calls the frontend) |

The workspace depends one-way: `subl-frontend → subl-ir`,
`subl-backend-js → subl-ir`, `subl-lsp → subl-frontend` (+ `subl-ir`).
`crates/subl-ir/build.rs` hashes all `.rs` sources under `src/` with BLAKE3
and embeds the first 8 bytes as `SCHEMA_FINGERPRINT` (`0x…` u64) into the
build output; every `.sir` records this fingerprint so an IR built by an
older schema is rejected rather than misread.

## 6.2 The pipeline, stage by stage

```text
text ──lex──► tokens (all trivia kept) ──parse──► AST + lossless CST + diagnostics
     ──project──► merged AST over module tree (+ .settings: mounts, profiles, budgets)
     ──lower──► HIR + TypeTable + Symbols + Proofs + Modules + Scopes + Resolutions + diags
     ──pack──► .sir (11 sections, postcard + CRC32 per section + schema fingerprint)
     ──backend-js──► main.mjs + runtime.mjs ──node──► output
```

### 6.2.1 Lexer (`lexer.rs`)

`lex(file, src) -> LexResult { tokens, diags }`. Hand-written character
scanner producing `TokenKind` including `Whitespace`, `Newline`, `Comment`,
ending with a single `Eof`. Details in `02-…` §2.1. Losslessness is the
design constraint: the token spans tile the source exactly, which the
roundtrip test (`subl-ir/tests/roundtrip.rs`, and frontend `tests/lexer.rs`)
enforces via `Syntax::pprint`.

### 6.2.2 Parser (`parser.rs`)

`parse(file, tokens, diags) -> ParseResult { tokens, nodes, root, ast, diags }`
and `parse_script` (same, script mode). Recursive descent with:

- a Pratt-style precedence climb for expressions (`parse_binary(min_prec)`);
- separate prop parser (`parse_prop_*`) for propositions;
- a context-sensitive `stop_at_dot` mode for qualified-name tail parsing;
- **error recovery**: `recover_top_level` skips to the next declaration
  start, `recover_statement` to the next statement boundary; an `Error`
  CST node is recorded and `recovered_errors` increments. A `FunAst` whose
  body suffered recovery gets `has_errors = true`, and lowering skips it
  entirely (no cascaded semantic errors from a half-parsed body).
- HKT/rank-N reporting is *once per file* (`hkt_reported`, `rankn_reported`)
  to avoid diagnostic floods; the constructs are accepted into the AST but
  rejected semantically.

The AST (`Ast { funs, structs, unions, aliases, traits, axioms, defs, set_defs }`)
stores spans on every node and keeps sugar (e.g. `p<args>` stays as
`PropAst::Custom` until lowering decides companion vs Bool-sugar).

The **CST** (`subl-ir::Syntax`) is arena-backed: `nodes: Vec<CstNode>`,
`tokens: Vec<Token>`, `root: NodeId`; `CstNode { kind: SyntaxKind, span,
children: Vec<Element> }` with `Element::{Node, Token}`. HIR nodes keep
`NodeId`s pointing into it (via symbols/spans), so source text is stored
once. `pprint` walks it to reconstruct the file.

### 6.2.3 Project loader (`project.rs`)

`load_project(root) -> Project { files, mounts, trusted, kernel_modules, budget_ms, budget_steps }`,
`compile_project(root) -> IrFile`.

- **Directory = module.** Recursively collects `.subl` (declarations) and
  `.subs` (script) files; a subdirectory `a/b` becomes module `a.b` relative
  to the root (root module is `""`). Skipped directories: any dot-dir, plus
  `out`, `target`, `node_modules`. Symlinked/duplicate directories are
  visited once (canonicalised `seen_dirs`), files once (`seen_files`).
- **`.settings` mounts** (`read_mounts_in`): each `mount <name> [<path>]`
  line attaches a directory as submodule `<name>` (path defaults to
  `<name>`); mounts recurse, nested mounts compose, and a mount target is
  not re-collected by the ordinary walk. Missing target directory is a hard
  error. Mounts are what make `stdlib` *trusted*: `load_project` marks every
  file whose module is `stdlib` or `stdlib.*` as trusted (mount name must be
  exactly `stdlib`).
- **Kernel profile** (`read_kernel_profile_in`,
  `module_has_kernel_profile`): a directory whose `.settings` contains the
  exact line `profile kernel` puts that module (and all its nested modules,
  `m` and `m.*`) in the restricted strategy profile. The root declaration
  covers everything. `foundations/.settings` is just `profile kernel`.
- **Budgets** (`read_budget_in`): `budget <ms>` and `steps <n>` in the
  *root* `.settings` become defaults for the run.
- **Deterministic merge**: files are sorted by relative path; each is
  lexed/parsed (in parallel chunks, up to 8 workers, for ≥4 files), and results
  are merged in sorted order with node/token id offsets adjusted, so the
  resulting IR is byte-identical regardless of worker count. Module ids are
  assigned in sorted order of all module names and their prefixes; `Mount`
  edges connect parent → child.
- `source_hash` = BLAKE3 over each file’s `relative path \0 text \0` in
  order, embedded in the header.

### 6.2.4 Lowering (`lower.rs`)

`lower(source_hash, sources, syntax, ast, modules, trusted: BTreeSet<String>,
kernel_modules: Vec<String>, diags) -> IrFile`. The `Lowerer` keeps:

- `hir: Hir`, `types: TypeTable`, `symbols: SymbolTable`, `proofs: Proofs`,
  `modules: Modules`, `scopes: Scopes`, `resolutions: Resolutions`;
- `facts: Vec<Prop>` (the proof context), `locals: BTreeMap<String, TypeId>`,
  local name sets, extension scopes, local contract/companion/field-contract
  stacks, `do_depth`, kernel flag, and the obligation graph.

Order of work is described in `04-…` §4.1. Notable mechanisms maintained
here: companion registration (`register_lambda_companion`,
`register_companion_alias`), contract application (`apply_contract`),
natural-fact injection, method resolution (`lookup_extension`,
`trait_extensions`), dictionary construction (`build_dict_arg`), refinement
of a function’s return type from proved postconditions (`refine_return`),
and the final entry-point selection. HIR construction is bottom-up with
`ExprIds`; every expression records its `TypeId` and `Span`.

### 6.2.5 Termination (`terminate.rs`)

Runs on the complete HIR: builds the call graph (calls through function
parameters are not edges), checks `@diverges` propagation, Tarjan SCCs,
and for each recursive SCC requires a structurally decreasing argument on
every back edge. Diagnostics: `E-NOT-TERMINATING` (richest messages in the
frontend), `E-DIVERGES-CALLED-FROM-PURE`.

### 6.2.6 Packing (`.sir`)

`IrFile::to_bytes()` serialises each section with `postcard`, feeds them to
`container::write(sections, SCHEMA_FINGERPRINT, flags)`. Deterministic:
field order fixed, ids assigned in source order, no hash-map iteration in
output, types interned in first-use order with the 8 primitives pre-seeded.
A unit test asserts two emits are byte-identical.

## 6.3 The `.sir` container format

`crates/subl-ir/src/container.rs`:

```text
magic "SUBLIR\0\0" | format u16 | schema u64 | flags u32 | count u16
[ id u16 | offset u64 | len u64 | crc32 u32 ] * count      (directory)
payload bytes, in the same order as the directory entries
```

- Header 24 bytes = 8 magic + 2 format + 8 schema + 4 flags + 2 count.
- Directory entry 22 bytes, little-endian throughout.
- `FORMAT_VERSION = 2` (`MAGIC = b"SUBLIR\0\0"`).
- Every section payload is CRC32-checked on read; overlapping/out-of-bounds
  directory entries are rejected (`IrError::Corrupt`), unknown section ids
  are `IrError::UnknownSection`, wrong magic `BadMagic`, version mismatch
  `FormatMismatch`, schema mismatch `SchemaMismatch` (checked twice: on the
  container meta and on `Header.schema`).
- `flags` is currently written as `0`.

The eleven sections (`SectionId`, stable numeric ids 1–11):

| Id | Section | Rust type | Contents |
|---|---|---|---|
| 1 | Header | `Header` | format, schema, compiler string (`subl-frontend <ver>`), flags, `source_hash: [u8;32]`, `entry: Option<DefId>`, `stdlib_trusted: bool` |
| 2 | Sources | `Sources` | every file’s relative path + full text |
| 3 | Syntax | `Syntax` | lossless CST (nodes, tokens, root) |
| 4 | Hir | `Hir` | expression arena + function definitions (`FunDef { params, ret, body, kind, type_params, pre, post }`) |
| 5 | Types | `TypeTable` | interned `Type`s + `StructDef`/`UnionDef`/`AliasDef`/`TraitDef`/`ContractDef` |
| 6 | Symbols | `SymbolTable` | `DefInfo { name, mangled, kind, span }` per `DefId` |
| 7 | Proofs | `Proofs` | props, facts, obligations, Farkas certificates (never read by the JS backend) |
| 8 | Modules | `Modules` | module list, mount edges, entry |
| 9 | Scopes | `Scopes` | lexical scope tree with visible extensions per scope |
| 10 | Resolutions | `Resolutions` | witnesses (trait dictionaries) and dict uses |
| 11 | Diagnostics | `Vec<Diagnostic>` | codes, severities, messages, spans, notes |

Why binary everything: the backend and the LSP consume IR in-process, the
`.sir` is a reproducible artifact for tooling (`dump`), and carrying the
CST + sources + proof data makes downstream tools (formatters, proof-state
UI) possible without re-running the frontend.

## 6.4 The deterministic text dump

`dump::dump(&IrFile) -> String` (`subl-ir/src/dump.rs`, ~950 lines) is the human-readable rendering used by `emit --dump-ir` and
`subl-frontend dump`. It prints, in order: a title plus `format`, `schema`
(hex), `compiler`, `source_hash`, `stdlib_trusted`, `entry` (symbol name or
`<none>`); the `sources` list with byte sizes; a `syntax:` line with node /
token counts and root id; the interned `types:` (index → rendered type using
the symbol table); `structs:`, unions, aliases, traits; symbols; HIR
functions with their expressions and facts; modules/mounts; and proof
records. It is designed for golden tests, so ordering is fully specified and
no Rust `Debug` format leaks into it.

## 6.5 Configuration and global knobs (`config.rs`)

- Budget atomics (`BUDGET_MS`, `BUDGET_STEPS`, `UNLIMITED`, `FAST`,
  `PROGRESS`, `PROGRESS_BAR`, `CLI_MS`, `CLI_STEPS`) with the four-level
  priority chain (`05-…` §5.6).
- `[progress]` event stream: `event(tag, detail)` prints
  `[progress] <tag>\t<detail>`; tags include `start`, `project`,
  `obligation-done` (with `proved=… failed=… cached=… obligations=P/≈E
  functions=a/b`); the bar renderer parses those fields.
- Nat-returning registry (`NAT_RETURNING`, `register_nat_returning`,
  `is_nat_returning`, snapshot/clear) consumed by the prover to add
  `0 ≤ f(args)` facts; registration is derived from declared return types
  during lowering (sound), and `clear_nat_returning` scopes it per project.

## 6.6 Obligations (`obligations.rs`)

`ObligationGraph` nodes (`ObligationId`, `kind`, `goal` text, `span`,
`dependencies`, `result`, `cached_from`) plus a cache map
`key → (result, ObligationId)`. `record` bumps process-wide counters
(`obligation_stats() -> (nodes, hits, edges)`). `invalidate_span(file,
start, end)` removes overlapping nodes and their cache entries and is the
designed hook for incremental invalidation (currently unused by the LSP,
which invalidates whole units).

## 6.7 CLI composition and exit codes

Covered in `01-…` §1.5, but the code-level facts: `main` parses with clap,
runs `run(command)`, and maps `anyhow` errors to exit code 2 with
`error: {:#}` on stderr; `check` returns 1 iff any error-severity diagnostic
was printed (`report`), `emit` returns 1 on diagnostics before writing,
`profiles` returns 1 iff violations. Diagnostics render as
`{Severity:?}[{code}]: {message}` + optional `--> path:line:col` + notes;
line/col are computed from byte offsets against the source text stored in
the IR (1-based line, 1-based column).

## 6.8 Determinism and reproducibility invariants

1. Same sources + same settings ⇒ same `.sir` bytes (sorted file order,
   fixed primitive type order, source-ordered ids, no hash-map iteration in
   serialized structures).
2. Parallel parsing cannot change output (ordered merge).
3. Schema changes invalidate old `.sir` files (fingerprint mismatch) rather
   than silently misreading them.
4. The prover is deterministic for a given input (search order is fixed;
   caches cannot alter results).
5. Text dump is deterministic and golden-testable.

Violate any of these and a test should fail: `subl-ir/tests/roundtrip.rs`,
`subl-frontend/tests/{pprint,prover_purity,engine_chain}.rs`,
`subl-backend-js/tests/{conformance,e2e}.rs`.

## 6.9 Source file index (line counts)

Rust sources, `wc -l` on this checkout:

```text
crates/subl-frontend/src/lower.rs                 15278
crates/subl-frontend/src/prove2.rs                12796
crates/subl-frontend/src/prove.rs                  5147
crates/subl-frontend/src/parser.rs                 5079
crates/subl-frontend/src/prove2/engines.rs         1704
crates/subl-frontend/src/terminate.rs               868
crates/subl-frontend/src/prover/cache.rs            613
crates/subl-frontend/src/project.rs                 564
crates/subl-frontend/src/main.rs                    448
crates/subl-frontend/src/prover/context.rs          464
crates/subl-frontend/src/lexer.rs                   333
crates/subl-frontend/src/strategy.rs                240
crates/subl-frontend/src/config.rs                  210
crates/subl-frontend/src/prover/fact_index.rs       149
crates/subl-frontend/src/obligations.rs             117
crates/subl-frontend/src/prover/config.rs            90
crates/subl-frontend/src/prover/mod.rs               86
crates/subl-frontend/src/lib.rs                      67
crates/subl-frontend/src/prover/outcome.rs          107
crates/subl-backend-js/src/lib.rs                  2144   (incl. embedded JS runtime)
crates/subl-backend-js/src/main.rs                   59
crates/subl-lsp/src/analysis.rs                    2753
crates/subl-lsp/src/server.rs                      1214
crates/subl-lsp/src/handlers/navigation.rs         1255
crates/subl-lsp/src/locals.rs                       929
crates/subl-lsp/src/incremental.rs                  804
crates/subl-lsp/src/handlers/editing.rs              700
crates/subl-lsp/src/typeinfo.rs                     589
crates/subl-lsp/src/context.rs                      431
crates/subl-lsp/src/documents.rs                    360
crates/subl-lsp/src/transport.rs                    298
crates/subl-lsp/src/handlers/structure.rs           237
crates/subl-lsp/src/handlers/hierarchy.rs            177
crates/subl-lsp/src/uri.rs                          102
crates/subl-lsp/src/builtins.rs                      46
crates/subl-lsp/src/lib.rs                           19
crates/subl-lsp/src/main.rs                          15
crates/subl-ir/src/dump.rs                          950
crates/subl-ir/src/types.rs                         370
crates/subl-ir/src/hir.rs                          280
crates/subl-ir/src/syntax.rs                        230
crates/subl-ir/src/proof.rs                         189
crates/subl-ir/src/lib.rs                           169
crates/subl-ir/src/container.rs                     142
crates/subl-ir/src/modules.rs                        48
crates/subl-ir/src/diag.rs                           45
crates/subl-ir/src/header.rs                         41
crates/subl-ir/src/sources.rs                        35
crates/subl-ir/src/ids.rs                            32
crates/subl-ir/src/error.rs                          31
crates/subl-ir/src/resolutions.rs                    29
crates/subl-ir/src/span.rs                           26
crates/subl-ir/src/scopes.rs                         18
crates/subl-ir/build.rs                              52
```

Crate totals: `subl-frontend` ≈ 43,500; `subl-lsp` ≈ 7,600;
`subl-ir` ≈ 2,700; `subl-backend-js` ≈ 2,200; workspace ≈ 59,200.

## 6.10 Where to change what (frontend cheat sheet)

| Change | Touch | Also |
|---|---|---|
| New syntax token/keyword | `lexer.rs`, `subl-ir/src/syntax.rs` (`TokenKind`), `parser.rs` | conformance case; LSP semantic-token mapping if highlighted |
| New declaration form | `parser.rs` (`Ast`, `parse_*`), `lower.rs` (registration + lowering) | `subl-ir` HIR/TypeTable if it must reach the backend |
| New type rule | `lower.rs` (`coerce`, `is_subtype_with`, `unify*`) | `04-…` docs; `crates/subl-frontend/tests/*` |
| New diagnostic | Emit site + `04-…` catalogue | conformance `expect/diagnostics.txt` |
| New strategy | `strategy.rs` registry + dispatch in `lower.rs` | `05-…` table |
| New prover rule | `prove.rs`/`prove2.rs`/`engines.rs` | bump `PROVER_VERSION`; positive+negative cases |
| New IR field | `subl-ir` struct + `dump.rs` | schema fingerprint auto-changes; re-run roundtrip test |
| New `.settings` key | `project.rs` | `08-…` docs |
| New backend feature | `subl-backend-js/src/lib.rs` | `07-…` docs; e2e test |
