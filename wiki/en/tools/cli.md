# Command-line tools

[Back to English Wiki](../README.md) | [中文](../../zh/tools/cli.md)

> Every command below was executed; help text comes from actual `--help` output.

## `subl-frontend`

### `check`

```powershell
cargo run -q -p subl-frontend -- check <paths>...
```

- Paths may be a single `.subl` / `.subs` file or a project directory.
- A directory with `.settings` is read as a project, including `mount` lines.
- On success each path prints `ok: <path>`; errors print diagnostics and exit non-zero.

```powershell
cargo run -q -p subl-frontend -- check examples/hello.subl
cargo run -q -p subl-frontend -- check examples/calculator
```

### `emit`

```powershell
cargo run -q -p subl-frontend -- emit <entry> -o <out.sir> [--dump-ir <text>]
```

- `<entry>` may be a file or a directory.
- `-o` writes the binary IR.
- `--dump-ir` additionally writes a readable IR dump for debugging.

```powershell
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt
```

### `dump`

```powershell
cargo run -q -p subl-frontend -- dump <input.sir>
```

Prints a text rendering of the `.sir`, starting like:

```text
Sublimation Omega IR
format: 1
schema: ...
compiler: subl-frontend 0.1.0
...
entry: main
```

### Top-level help

```text
Usage: subl-frontend.exe <COMMAND>

Commands:
  check  Type-check source files and report diagnostics
  emit   Compile a source file into a binary IR package
  dump   Print a deterministic text rendering of an existing IR package
```

## `subl-backend-js`

### `build`

```powershell
cargo run -q -p subl-backend-js -- build <input.sir> -o <out-dir> [--sourcemap]
```

- Emits `main.mjs`, `runtime.mjs`, and related files.
- `--sourcemap` is currently reserved (the help says “Reserved for source map emission”); this wiki does not rely on it.
- Run the result with Node.

```powershell
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

### Top-level help

```text
Usage: subl-backend-js.exe <COMMAND>

Commands:
  build  Lower an IR package into runnable ES modules
```

## Full pipeline

```powershell
cargo run -q -p subl-frontend -- check examples/hello.subl
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

```text
ok: examples/hello.subl
hello.sir
dist
hello
```

## Exit codes

- `0`: success.
- `1`: the frontend reported at least one `Error`, or `emit` refused to write IR.
- `2`: CLI-level failure (for example, a read error or bad arguments).

## Notes

- `cargo run -q` first builds the Rust tools; the first run is slower.
- Arguments after `--` are passed to `subl-frontend` / `subl-backend-js`.
- This wiki does not cover the LSP; its code is in `crates/subl-lsp/`.

## Verified

- `check`, `emit`, `dump`, `build`, and `node` were all executed.
- Help text comes from actual `--help`.
- Probes: `target/wiki-verify/hello/`, `target/wiki-verify/out/hello2.ir.txt`.
