# Sublimation Omega — Maintainer Documentation

This directory is the maintainer-facing reference for the Sublimation Omega
compiler. It was written from scratch from the Rust sources under `crates/`,
the standard library under `stdlib/`, the conformance cases under
`tests/conformance/`, and the top-level `README-ch.md` / `README-en.md`, and
`foundations/README.md`. Every behavioural claim below was checked against
the implementation (`grep`/direct reading) at the time of writing; where a
published note and the source disagree, the source wins and the discrepancy
is flagged in `10-decisions-and-limitations.md`.

> **Audience.** A brand-new maintainer (human or AI) with zero prior knowledge
> of this project. You should be able to (a) build and run a program,
> (b) write every construct the language has, (c) explain how a proof is
> checked, and (d) locate any feature in the codebase — from these files
> alone.

## What this language is, in one paragraph

Sublimation Omega is a pure, total, immutable functional language whose
distinguishing feature is that **guarantees are written in the source and
checked by the compiler**. A function may declare a precondition
(`<P>`, proved by every caller) and a postcondition (`T<P>`, proved by the
function body). Each such obligation is discharged by a built-in first-order
prover (three independent engines plus an `Auto` scheduler). The compiler is
written in Rust: the frontend compiles `.subl` / `.subs` source to a binary
IR package (`.sir`), and the JavaScript backend lowers that IR to ES modules
that run under Node. A language server (`subl-lsp`) provides editor features,
including interactive proof-state inspection.

## Reading order

| # | File | What it covers | Read it when… |
|---|---|---|---|
| 1 | [`01-overview-and-quick-start.md`](01-overview-and-quick-start.md) | Project layout, toolchain, the `emit → build → node` pipeline, both CLIs, every subcommand and flag, exit codes | You are setting up or running anything |
| 2 | [`02-language-reference.md`](02-language-reference.md) | Lexing, full syntax summary, declarations, the type system, expressions, operators and precedence, pattern matching, blocks / `do` / `IO` | You write or review `.subl` code |
| 3 | [`03-proof-system-language.md`](03-proof-system-language.md) | Propositions, `$` / `$n`, companions, proof chains, strategy statements, witness statements, `def` / `defset`, facts and obligations | You write contracts or proof blocks |
| 4 | [`04-type-checking-and-diagnostics.md`](04-type-checking-and-diagnostics.md) | How checking works, subtyping/variance/unification, and the complete error/warning code catalogue | You hit a compile error or change diagnostics |
| 5 | [`05-prover.md`](05-prover.md) | The three engines, the `Auto` scheduler, the rule inventory, budgets, caching, and every `SUBL_*` environment variable | You touch `prove.rs` / `prove2.rs` or debug a failed proof |
| 6 | [`06-frontend-architecture.md`](06-frontend-architecture.md) | Crate map, lexer → lossless CST → parser → project loader → lowering, and the `.sir` container format section by section | You work on the frontend or the IR |
| 7 | [`07-js-backend-and-node-runtime.md`](07-js-backend-and-node-runtime.md) | IR → `main.mjs` + `runtime.mjs`, value representations, `IO[T]`, the `@root` registry, tail calls | You work on codegen or the runtime |
| 8 | [`08-stdlib-projects-and-mounts.md`](08-stdlib-projects-and-mounts.md) | Every stdlib module, `.settings` (`mount`, `profile kernel`, `budget`, `steps`), single-file vs project compilation | You consume or extend the standard library |
| 9 | [`09-lsp.md`](09-lsp.md) | Transport, documents, incremental analysis, the full method/capability table, proof-state features | You work on editor support |
| 10 | [`10-testing.md`](10-testing.md) | Conformance suite layout and runner semantics, unit/integration tests, soundness gate, examples, CI-style gates | You add a case or run the gates |
| 11 | [`11-decisions-and-limitations.md`](11-decisions-and-limitations.md) | Design decisions (D-series, reconstructed from code comments), known limitations, honest gaps | You plan a change or triage a bug |
| 12 | [`12-builder-and-package-manager.md`](12-builder-and-package-manager.md) | `subl`: manifest (`Subl.toml`), lockfile, local registry, version resolution, build pipeline, every subcommand | You build a project, add a dependency, or work on the CLI |
| 13 | [`style-guide.md`](style-guide.md) | Layout rules: indentation, spacing, wrapping, trailing commas, naming, comments, proof-code layout | You write or review `.subl` code |
| 14 | [`idioms.md`](idioms.md) | Programming philosophy: modeling with sum types, contracts as intent, small total functions, proof habits, anti-patterns, refactoring drills | You design new code or learn the language's taste |

Appendices embedded in the topic files: a consolidated grammar
(`02-language-reference.md` §13), the diagnostic code catalogue
(`04-type-checking-and-diagnostics.md` §5), the environment-variable catalogue
(`05-prover.md` §8), and a source-file index (`06-frontend-architecture.md` §9).

## The 60-second version of everything

```bash
# 0. Toolchain: Rust 1.87 (rust-toolchain.toml pins 1.87.0), Node 24
cargo build --workspace

# 1. Type-check (+ prove) a file or a project directory
cargo run -p subl-frontend -- check hello.subl
cargo run -p subl-frontend -- check foundations/          # a project

# 2. Compile to binary IR (.sir), optionally with a text dump
cargo run -p subl-frontend -- emit hello.subl -o hello.sir --dump-ir hello.ir.txt

# 3. Lower IR to JavaScript ES modules
cargo run -p subl-backend-js -- build hello.sir -o dist

# 4. Run it
node dist/main.mjs
```

The smallest useful program:

```subl
fun main(): IO[Null] = print("hello")
```

`main` is special: the frontend records it as the IR entry point and the
backend emits a top-level `await __io.run(main())`. `print` is a compiler
builtin (`fun print(value: Str): IO[Null]`); constructing the action is pure,
executing it is the host's job — that split is the whole `IO` story
(`07-js-backend-and-node-runtime.md` §4).

## Glossary (the five words you cannot avoid)

| Term | Meaning (one line) | Deep dive |
|---|---|---|
| **Prop** | A proposition: a statement that can be proved (`x = y`, `∀ x. … → P`, `f PREDS…`). Props live in `subl-ir::PropKind`. | `03-…` §2 |
| **Fact** | A prop already established in the current proof context. The prover knows *only* its facts. | `03-…` §3 |
| **Obligation** | One “must be proved” goal the lowering pass generated (a postcondition, a call-site precondition, a strategy statement, a theorem conclusion…). | `03-…` §4, `06-…` §5 |
| **Companion** | The structured prop `f<args>` meaning “the call `f(args)` satisfies `f`’s contract”. Calling `f` records the companion fact; the prover bridges `f<args> → post`. | `03-…` §5 |
| **Strategy** | A `#name[prop]` statement (`#simp`, `#ring`, `#inst`, `#auto`, …) telling the prover how to close one obligation. 16 names, two profiles. | `03-…` §7, `05-…` §5 |

Two more that recur everywhere: **witness** — both the trait dictionary that
proves a type satisfies a trait *and* an existential proof term
(`∃ x = v . P`); and **mount** — a `.settings` line that attaches an external
directory as a named submodule (`mount stdlib ../../stdlib`).

## Conventions used in these docs

- Source paths are workspace-relative (`crates/subl-frontend/src/lower.rs`).
- Line counts were measured with `wc -l` on this checkout; treat them as
  approximate (± the drift of your checkout).
- “Verified” means the claim was matched to a definition or call site in the
  Rust sources, not merely repeated from prose. Unverified historical claims
  are labelled as such in `11-decisions-and-limitations.md`.
- Error/warning codes are written exactly as emitted (`E-CANNOT-PROVE`,
  `W-UNUSED-IO`, …). The catalogue in `04-…` §5 lists every code string in
  `crates/`.
- Code examples are valid `.subl` unless introduced as pseudocode. Cases
  marked *(conformance)* exist under `tests/conformance/cases/<name>/`.
