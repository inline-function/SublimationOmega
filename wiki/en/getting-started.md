# Getting started

[Back to English Wiki](README.md) | [中文](../zh/getting-started.md)

## Requirements

- Rust **1.87** (`rustc --version` was 1.87.0 in verification)
- Cargo (installed with Rust)
- Node.js **24** (v24.21.0 in verification)

The current pipeline has three stages:

```text
.subl source ──subl-frontend──▶ .sir IR ──subl-backend-js──▶ ES modules ──node──▶ run
```

## Your first program

`examples/hello.subl` contains one line:

```subl
fun main(): IO[Null] = print("hello")
```

From the repository root:

```powershell
cargo run -q -p subl-frontend -- check examples/hello.subl
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

Expected output:

```text
ok: examples/hello.subl
hello.sir
dist
hello
```

> `check` type-checks only. `emit` writes a `.sir`. `build` turns the `.sir` into `dist/main.mjs` and a runtime module. Node runs the result.

## Project directories

A directory with a `.settings` file is compiled as a project and may mount the standard library or child modules:

```text
examples/calculator/
├─ .settings        # mount stdlib ../../stdlib
└─ main.subl
```

Check and run the whole project:

```powershell
cargo run -q -p subl-frontend -- check examples/calculator
cargo run -q -p subl-frontend -- emit examples/calculator -o calc.sir
cargo run -q -p subl-backend-js -- build calc.sir -o calc-dist
node calc-dist/main.mjs
```

Expected output (matches `examples/calculator/expected.txt`):

```text
13
error
5
```

Paths in `.settings` are relative to that directory. For example, `examples/calculator/.settings` contains:

```text
mount stdlib ../../stdlib
```

## Where next

- Syntax: [Basics](language/basics.md)
- Functions: [Functions](language/functions.md)
- Standard library: [Standard library](guides/standard-library.md)
- Diagnostics: [Common errors](guides/errors.md)

## Verified

- Probes: `target/wiki-verify/hello/`, `target/wiki-verify/basics/`
- The four commands above were executed; output matched this page.
- Environment: `rustc 1.87.0`, `node v24.21.0`.
