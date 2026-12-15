# Sublimation Omega

[中文](README-CH.md) | [English](README-EN.md)

A language where guarantees live in the source and are checked by the compiler.
The current compiler is written in Rust: the frontend packs source into a binary
IR (`.sir`), and the backend turns that IR into a target artifact (currently
JavaScript).

Live site: <https://inline-function.github.io/SublimationOmega/>

## Quick start

```powershell
# 1. source -> binary IR
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt

# 2. IR -> JavaScript
cargo run -p subl-backend-js -- build hello.sir -o dist

# 3. run
node dist/main.mjs
```

Expected output:

```text
hello
```

## Layout

```text
crates/subl-ir/          # shared IR model, container, dump
crates/subl-frontend/    # lexer, parser, type checker, prover, .sir packing
crates/subl-backend-js/  # .sir -> ES modules + Node runtime
crates/subl-lsp/         # language server (stdio JSON-RPC)
docs/                    # English maintainer docs (exhaustive reference)
wiki/                    # bilingual language wiki (user-facing)
examples/                # example programs
stdlib/                  # standard library
tests/conformance/       # conformance cases
foundations/             # foundations: ZFC / ω / Int / Rat / Real / parity
formal/proofs/           # Lean 4  core formalization
scripts/                 # conformance and site build scripts
site/                    # live showcase site
```

## CLI: `subl`

`subl` is the build tool and package manager (`cargo build -p subl-cli`).

```sh
subl init demo            # new project (Subl.toml, main.subl, tests/)
cd demo
subl add mylib            # add a dependency from the local registry
subl build --backend js   # compile + emit target/js/main.mjs
subl run                  # build, then run
subl test                 # run everything under tests/
subl tree                 # print the resolved dependency graph
```

Dependencies come from the local registry at `~/.subl/registry/<name>/<version>/`
(override with `SUBL_HOME`), are recorded in `Subl.lock`, and are mounted as
modules at build time. Full reference:
[`docs/12-builder-and-package-manager.md`](docs/12-builder-and-package-manager.md).

## Status

- Frontend / IR / JS backend / Node runtime pipeline is complete
- Full stdlib v1: `List` / `Option` / `Result` / `Set` / `Map` / `Math` / `String` / traits
- Generics, unions, traits with witnesses, extensions, module mounts, `.subs` scripts
- Pre/postconditions, `$` / `$n`, companion propositions, aliases, predicate bridge
- Prover v2: three independent engines — forward chaining, backward chaining and
  resolution — plus an Auto scheduler (NNF / Skolem / CNF, typed unification, unit
  propagation, hyperresolution, SLD backtracking and memo, binary resolution,
  relevance filtering, trace), with native arithmetic/Farkas, type, definitional,
  quantifier, Nat/ADT induction, and companion rules
- Structural and mutual-recursion termination checking with detailed diagnostics
- Inclusive Nat range syntax: `1..10`
- Kotlin-style trailing lambdas: `xs.filter { $ != 0 }`, `f(x) { ... }`
- `/` defaults to `Rat` (`3 / 2` is `3/2`); `Int`/`Nat` expected contexts keep integer division
- LSP: diagnostics, completion, hover, go-to-definition, rename, quick fixes, inlay
  hints, code lens, call hierarchy, incremental analysis; interactive proof state
  (`subl/proofState`), goal hover, proof-status inlay hints, proof-context diagnostics,
  proof-strategy snippets and the `subl/showGoal` command, with proof bindings
  (`axiom` / `@theorem` / strategies / quantifiers) wired into hover / definition / references
- `foundations/` library: ZFC-style sets, type codes, PA on ω, ℤ/ℚ/ℝ (Dedekind cuts),
  irrationality of √2, and the target theorem "there exist irrational x, y with rational x^y"
- 341 conformance cases and end-to-end examples

## Documentation

- [Maintainer docs (English, exhaustive reference)](docs/README.md)
- [语言 Wiki（中文）](wiki/zh/README.md)
- [Language Wiki (English)](wiki/en/README.md)
- [Example programs](examples/README.md)

## Development

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Requires Rust 1.87 and Node 24 (conformance and examples invoke `node`).
