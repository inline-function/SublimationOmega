# CLI tools

[中文版](../../zh/tools/cli.md) · [Getting started](../getting-started.md) · [Error codes](../guides/errors.md)

There are three binaries. The first two are invoked through `cargo run`;
the third (LSP) is usually started by your editor.

## `subl-frontend` — source → IR

```text
subl-frontend <COMMAND>

Commands:
  check         Type-check source files and report diagnostics
  emit          Compile a source file into a binary IR package
  dump          Print a deterministic text rendering of an existing IR package
  axioms        List axioms declared by a source file or project
  profiles      Audit strategy usage against each module's declared profile
  diverges      List `@diverges` functions (may not terminate) in a project
  io-contracts  Audit postconditions written on `IO[...]`-returning functions
```

### `check [OPTIONS] <PATHS>...`

```sh
cargo run -p subl-frontend -- check myproj
# ok: myproj
```

Accepts files or project directories. Options:

| Flag | Effect |
|---|---|
| `--budget-ms <N>` | wall-clock budget per proof obligation (ms) |
| `--steps <N>` | step budget per obligation |
| `--progress` | emit `[progress]` events on stderr (for TUI/GUI) |
| `--progress-bar` | live proof progress bar on stderr (implies `--progress`) |
| `--fast` | tiny budgets (500 ms / 20k steps); timeout becomes an error |
| `--unlimited` | no budget — run until proved or refuted (Ctrl-C to stop) |

Budget sources, strongest first: CLI flags > environment > project's
`.settings` (`budget`/`steps`) > defaults (8 s / 200k steps).

### `emit <ENTRY> -o <OUT> [--dump-ir <FILE>]`

Compiles a file or project directory into a `.sir`. `--dump-ir` also
writes the deterministic text dump.

### `dump <INPUT.sir>`

Prints the text rendering of an existing IR package:

```text
Sublimation Omega IR
format: 2
schema: 0x…
compiler: subl-frontend 0.1.0
…
```

### The four audit commands

```sh
cargo run -p subl-frontend -- axioms stdlib
# axioms.subl:axiom#1
# axioms.subl:axiom#2
# axioms: 2
```

- `axioms <path>` — counts/lists top-level `axiom` declarations
  (note: in-body axioms are not listed today; see
  [Limitations](../guides/limitations.md)).
- `profiles <dir>` — prints each module's profile (`kernel`/`default`)
  and any out-of-profile strategy uses. Exit code 1 if violations exist.
- `diverges <path>` — lists `@diverges` functions, e.g. in stdlib:
  `forever`, `whileIO` (count: 2).
- `io-contracts <path>` — lists postconditions on `IO[...]`-returning
  functions.

## `subl-backend-js` — IR → JavaScript

```text
subl-backend-js build <INPUT.sir> -o <OUTDIR> [--sourcemap]
```

`--sourcemap` is reserved (accepted, not yet implemented). The output
directory receives `main.mjs` plus `runtime.mjs`; run it with Node 24:

```sh
cargo run -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

## `subl-lsp` — language server

A stdio JSON-RPC server (no subcommands):

```sh
cargo run -p subl-lsp
```

Point your editor at the binary. Provided features include diagnostics
(publish + pull), hover, definition/type-definition, references,
document/workspace symbols, completion, signature help, rename,
code actions (quick fixes), formatting/range formatting, code lens,
call hierarchy, inlay hints, folding ranges, selection ranges, and
semantic tokens. Custom extensions:

- `subl/proofState` — current interactive proof goals/context
  (goal hover and proof-status hints build on it)
- `subl/analysisStats` — analysis cache statistics
- Commands such as `subl/showGoal` for surfacing the current goal

## `subl` — build tool and package manager

`subl` builds projects and manages dependencies (`cargo build -p subl-cli`).
A project is a directory with a `Subl.toml` manifest.

```text
subl [--project <DIR>] <COMMAND>

Commands:
  init [name]     Create a new project
  build           Compile and drive a backend (--backend js|llvm, --release, --locked)
  run             Build, then run (-- args forwarded)
  test            Run every test under tests/
  add <spec>      Add a dependency (name[@version], --path)
  check           Type-check without building a backend
  clean           Remove target/
  tree            Print the resolved dependency tree
```

```sh
subl init demo && cd demo
subl add mylib            # from ~/.subl/registry (override with SUBL_HOME)
subl build --backend js
subl run
subl test
```

Dependencies are resolved into `Subl.lock` and mounted as modules at build
time; `.settings` is still the per-directory compiler config. More:
[`docs/12-builder-and-package-manager.md`](https://github.com/inline-function/SublimationOmega/blob/main/docs/12-builder-and-package-manager.md).

## Development commands (repository)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Requires Rust 1.87 and Node 24.
