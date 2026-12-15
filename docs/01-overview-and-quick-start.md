# 1. Project overview and quick start

## 1.1 What the project is

Sublimation Omega is a compiler project with four Rust crates, a standard
library written in the language itself, a mathematics library
(`foundations/`, ~4,442 lines of `.subl`), a Lean 4 formalisation of the core
calculus (`formal/`, not built by Cargo), 384 conformance cases, and a Node
runtime emitted by the JavaScript backend.

The language in one sentence: a pure, total, immutable functional language
where function contracts (preconditions and postconditions) are propositions
checked at compile time by a built-in theorem prover, and effects are
confined to an `IO[T]` action type executed by the host.

The pipeline:

```text
.subl / .subs ──► subl-frontend ──► .sir (binary IR) ──► subl-backend-js ──► main.mjs + runtime.mjs ──► node
                   lexer → parser → project → lowering       │  (only the JS backend exists today)
                   (type-check + prove + terminate)          ▼
                                                      subl-lsp (stdio JSON-RPC) shares the frontend
```

Everything the backend needs is decided by the frontend and stored in the
IR: there is no name resolution, unification, or proving in the backend —
it is a purely syntactic lowering of HIR to JavaScript (with a fixed
runtime). Conversely, the LSP reuses the frontend’s in-memory compilation
(`compile_source` / `compile_project`) and never shells out to the binaries.

## 1.2 Repository layout (the parts a maintainer touches)

```text
Cargo.toml                 workspace: 4 members, edition 2021, version 0.1.0
rust-toolchain.toml        pins Rust 1.87.0 (+ rustfmt, clippy components)
package.json               only the docs/showcase site scripts (build/serve); no compiler role
crates/
  subl-ir/                 shared IR: data model, .sir container, text dump (no logic beyond (de)serialisation)
    build.rs               generates SCHEMA_FINGERPRINT (BLAKE3 of sorted .rs sources) at build time
  subl-frontend/           lexer, parser, project loader, lowering (type-check/prove), prover, termination
  subl-backend-js/         .sir → ES modules; owns the embedded Node runtime string
  subl-lsp/                language server over the frontend; JSON-RPC stdio transport
stdlib/                    12 .subl files, 726 lines (core.subl … theorems.subl); mounted as `stdlib`
foundations/               math library in .subl (ZFC → ω → ℤ → ℚ → ℝ → √2); `profile kernel`
tests/
  conformance/cases/       384 cases: main.subl|subs + expect/{stdout,diagnostics}.txt (+ optional .settings, stdin.txt)
  soundness/               soundness-false-eq gate (a false prop must be rejected)
scripts/
  run-conformance.sh       full conformance run → logs/conformance-<stamp>.log (default timeout 7200 s)
  probe-stdlib.sh          de-axiomed stdlib probe (strips in-body axiom postconditions, re-checks)
  build-site.js etc.       showcase site only
formal/proofs/             Lean 4 core (Syntax/Subtyping/Typing/Semantics/Contract/Companion/ProofSoundness/TypeSoundness)
examples/                  currently empty at the top level; runnable programs live in the conformance cases
docs/                      ← this documentation set
```

Size orientation (`wc -l`, this checkout): `crates/` ≈ 59,200 lines of Rust.
The three giants are `subl-frontend/src/lower.rs` (~15,278),
`prove2.rs` (~12,796), and `prove.rs` (~5,147); `parser.rs` is ~5,079.
`subl-lsp/src/analysis.rs` is ~2,753 and `subl-backend-js/src/lib.rs` ~2,144
(the latter includes a ~1,200-line embedded JavaScript runtime string).
Full per-file counts: `06-frontend-architecture.md` §9.

## 1.3 Toolchain requirements

| Tool | Version | Why |
|---|---|---|
| Rust | 1.87.0 (pinned by `rust-toolchain.toml`) | All four crates |
| Node.js | 24 | Conformance/end-to-end tests shell out to `node`; the emitted program is an ES module |
| Cargo registry | crates.io (workspace deps: serde, postcard ~1.1, clap 4, thiserror 2, anyhow 1, blake3 1, crc32fast 1, unicode-ident 1, serde_json 1, lsp-types 0.95.1, url 2.5.0) | `Cargo.lock` is committed |

Workspace facts (`Cargo.toml`): resolver 2, edition 2021, `version = "0.1.0"`
for every member, release profile uses thin LTO. There is no `.cargo/config`
requirement; a plain `cargo build` works.

## 1.4 The canonical pipeline (verified end-to-end shape)

```powershell
# 1. source → binary IR (.sir)            [frontend binary]
cargo run -p subl-frontend -- emit hello.subl -o hello.sir --dump-ir hello.ir.txt

# 2. IR → JavaScript                      [backend binary]
cargo run -p subl-backend-js -- build hello.sir -o dist

# 3. run
node dist/main.mjs
```

(`--dump-ir` is optional; it writes the deterministic text rendering — the
same text `subl-frontend dump` prints later.) Everything is also available
as release binaries after `cargo build --release`:
`target/release/subl-frontend[.exe]`, `target/release/subl-backend-js[.exe]`,
`target/release/subl-lsp[.exe]`.

A multi-file program is a *project*: pass a directory to `check`/`emit` and
the frontend compiles the whole module tree in one IR package
(`08-stdlib-projects-and-mounts.md`). Single files are compiled with an
implicit single module named `""`.

## 1.5 `subl-frontend` CLI reference (verified against `src/main.rs`)

Binary name `subl-frontend`, about-text “Sublimation Omega frontend:
`.subl` -> `.sir`”. Exit codes: `0` success; `1` compilation reported at
least one `Severity::Error` diagnostic (or a `profiles` audit found
violations); `2` I/O or anyhow-level failure (message on stderr as
`error: …`). Warnings never fail the build.

### `check` — type-check and prove, print diagnostics

```text
subl-frontend check <PATH...> [--budget-ms N] [--steps N]
                              [--progress] [--progress-bar]
                              [--fast | --unlimited]
```

- Each `PATH` is a `.subl`/`.subs` file or a project directory; files use
  `compile_file`, directories use `compile_project`.
- Diagnostics render to **stderr** as `Error[E-CODE]: message`, followed by
  `  --> path:line:col` when a span is known and one `  note: …` line per
  attached note. A clean target prints `ok: <path>` to stdout.
- `--budget-ms N` / `--steps N`: per-obligation wall-clock/step budgets.
  Highest priority in the budget chain (CLI > env > `.settings` > default).
- `--progress`: emit `[progress]\t<tag>\t<detail>` lines on stderr
  (`start`, `project`, `obligation-done`, …) for TUI/GUI consumers.
- `--progress-bar`: like `--progress` plus an in-place `proof [████░░] …`
  bar redrawn on each `obligation-done` event.
- `--fast`: every obligation gets 100 ms / 5,000 steps (constants
  `FAST_BUDGET_MS`/`FAST_BUDGET_STEPS` in `config.rs`); exceeding the budget
  is an *error*, not a silent failure. Conflicts with `--unlimited`.
  (Earlier docs described fast mode as 500 ms/20k; the code says 100/5,000 —
  trust the code.)
- `--unlimited`: removes both ceilings (budget = `u64::MAX/4`); run until
  every goal is proved or refuted. Interrupt with Ctrl-C.

### `emit` — compile to `.sir`

```text
subl-frontend emit <ENTRY> -o <OUT.sir> [--dump-ir <PATH>]
```

`ENTRY` is a file or a project directory. If compilation produced any error
diagnostic, `emit` prints them and exits 1 *without writing the package*.
On success it prints the output path to stdout. `-o`/`--out` is required.

### `dump` — print the text rendering of an existing `.sir`

```text
subl-frontend dump <INPUT.sir>
```

Reads the container, verifies magic/format/schema/CRCs, prints
`subl_ir::dump::dump` to stdout. Deterministic; safe for golden files.

### `axioms` — audit top-level axioms

```text
subl-frontend axioms <PATH>        # file or project directory
```
Prints `<path>:axiom#<n>` per top-level `axiom` declaration, then
`axioms: <total>`. **Known blind spot:** `axiom` *statements inside function
bodies* are not counted (see `08-…` §6 — stdlib has 10 such unproven
postconditions that this command cannot see).

### `profiles` — audit strategy usage against module profiles

```text
subl-frontend profiles <PATH>      # project directory
```
Loads the project, determines kernel-profile modules from `.settings`,
walks every function body for `#strategy[…]` statements, and reports each
use of a non-kernel strategy (`auto`/`blast`) inside a kernel module as
`<path>:<line>:<col>: out-of-profile \`#name\` in kernel module \`m\``, then a
per-module `profile kernel|default <module>` table (`<root>` for the root
module) and `profile-violations: <n>`. Exit 1 iff violations > 0.

### `diverges` — list `@diverges` functions

```text
subl-frontend diverges <PATH>      # file or project directory
```
Prints `<path>:diverges#<name>` for each `@diverges`-annotated function,
then `diverges: <total>`. (stdlib: `forever`, `whileIO` → 2.)

### `io-contracts` — audit postconditions on `IO`-returning functions

```text
subl-frontend io-contracts <PATH>  # file or project directory
```
Counts functions whose declared return type is `IO[…]` *and* which carry a
postcondition; prints `<path>:io-post#<name>` lines and
`io-postconditions: <total>`. This is a lint/audit only — an `IO` function
with a postcondition is legal; the point is visibility into where guarantees
attach to effectful signatures.

## 1.6 `subl-backend-js` CLI reference (verified against `src/main.rs`)

Binary name `subl-backend-js`, about-text “…: `.sir` -> ES modules”.

```text
subl-backend-js build <INPUT.sir> -o <OUT_DIR> [--sourcemap]
```

`--sourcemap` is accepted but **currently a no-op** (“Reserved for source map
emission”; the flag value is discarded). `build` reads and validates the
`.sir`, calls `subl_backend_js::emit`, prints the output directory, exits 0;
any anyhow failure exits 2. Output directory contents are exactly
`runtime.mjs` (the embedded runtime) and `main.mjs` (your program).
Details: `07-js-backend-and-node-runtime.md`.

## 1.7 `subl-lsp` — no CLI flags

`subl-lsp` (binary from `crates/subl-lsp/src/main.rs`) reads protocol
messages from stdin and writes responses to stdout; logs go to stderr.
There are no user-facing subcommands or flags — launch it from your editor’s
LSP configuration (`cargo run -p subl-lsp` for manual testing).
See `09-lsp.md`.

## 1.8 Choosing single-file vs project mode

| | Single file | Project (directory) |
|---|---|---|
| Command | `check f.subl`, `emit f.subl …` | `check dir/`, `emit dir/ …` |
| Modules | one implicit module `""` | directory tree = module tree; subdirectories become `parent.child` modules |
| `.settings` | ignored (no directory context) | read in every directory: `mount`, `profile kernel`, `budget`, `steps` |
| Trusted `@root` | impossible (no mount named `stdlib`) — `E-ROOT-NOT-TRUSTED` | a subtree mounted as `stdlib` is trusted |
| `.subs` scripts | `parse_script` wraps top-level statements into `main(): IO[Null]` | same, per file |
| Entry point | function named `main` | function named `main` (module-qualified lookup) |

Consequence worth remembering: `subl-frontend check stdlib` *by itself*
fails with `E-ROOT-NOT-TRUSTED` — that is by design. The stdlib is meant to
be mounted (`mount stdlib <path>`) by a consuming project; only then is
`@root` declaration permitted there (`08-…` §3).

## 1.9 Environment variables at a glance

The full catalogue (budgets, prover switches, trace flags, cache controls)
is `05-prover.md` §8. The ones everyone reaches for first:

| Variable | Effect |
|---|---|
| `SUBL_PROOF_BUDGET_MS` | Per-obligation wall-clock budget in ms (overrides `.settings`/default, not CLI) |
| `SUBL_PROOF_STEPS` | Per-obligation step budget |
| `SUBL_PROVER` | `forward` \| `backward` \| `resolution` \| `legacy` — force one engine (default: Auto) |
| `SUBL_PROGRESS` | Enable `[progress]` events without the flag |
| `SUBL_NO_PROOF_CACHE=1` | Disable the persistent proof cache |
| `SUBL_TIMING=1` | Print per-phase timings (`load`/`parse`/`lower`/`total`) on stderr |

## 1.10 Developer gates (before you push)

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Plus the behavioural gates: the conformance suite
(`cargo test -p subl-backend-js --test conformance`, see `10-testing.md`)
and the soundness gate (`tests/soundness/soundness-false-eq` must be
*rejected*). Historical note: published snapshots variously describe the
LSP crate as uncompilable and `cargo fmt` as dirty — those were
point-in-time observations; always re-run the gates on your checkout
(`11-decisions-and-limitations.md` §4).

## 1.11 Where to go next

- Writing code → `02-language-reference.md`, then `03-proof-system-language.md`.
- Hitting an error code → `04-type-checking-and-diagnostics.md` §5.
- A proof that should pass but doesn’t → `05-prover.md` §9 (triage ladder).
- Changing the compiler → `06-frontend-architecture.md`.
- Releasing/CI → `10-testing.md`.
