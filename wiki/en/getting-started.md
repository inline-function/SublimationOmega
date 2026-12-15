# Getting started

[中文版](../zh/getting-started.md) · [Wiki home](README.md)

## What you need

- Rust 1.87 or newer (`cargo --version`)
- Node.js 24 (`node --version`) — needed to *run* the generated JavaScript
- A terminal. Commands below work the same in PowerShell, bash, or zsh.

You do **not** need any package installation step: the compiler is three
crates in this repository, built with `cargo run`.

## Step 1: make a tiny project

Create a directory, say `hello/`, with one file `main.subl`:

```subl
fun main(): IO[Null] = print("hello")
```

That is the whole program. Breakdown:

- `fun main()` declares a function named `main` — the entry point.
- `: IO[Null]` says "the result is an IO action that produces `Null`
  (no useful value)".
- `print("hello")` builds that action. Nothing has been printed yet;
  printing happens when the runtime executes `main`'s result.

## Step 2: compile (source → IR → JavaScript)

From the repository root:

```sh
# 1. frontend: .subl -> binary IR (.sir)
cargo run -p subl-frontend -- emit hello -o hello.sir

# 2. JS backend: .sir -> ES modules in a folder
cargo run -p subl-backend-js -- build hello.sir -o dist
```

Notes:

- `emit` takes a **directory** (a project) or a single file. Use the
  directory form whenever your program has more than one file, mounts the
  standard library, or uses modules — a single file knows nothing about
  `.settings`, so `stdlib::...` names will not resolve (see
  [Modules](language/modules.md)).
- The first `cargo run` builds the compiler; later runs are fast.
- Optional: `emit ... --dump-ir hello.ir.txt` also writes a readable text
  dump of the IR. And `dump hello.sir` prints that dump later.

## Step 3: run

```sh
node dist/main.mjs
```

Expected output:

```text
hello
```

`dist/` contains `main.mjs` (your program) plus `runtime.mjs` (the small
JS runtime that executes IO actions).

## Just type-checking (no code generation)

```sh
cargo run -p subl-frontend -- check hello
```

You should see `ok: hello`. `check` reports type errors, unprovable
contracts, and non-termination problems without emitting anything.
Use it while editing; use `emit` when you actually want to run.

## Try functions right away

```subl
fun fib(n: Nat): Nat = if (n < 2) n else fib(n - 1) + fib(n - 2)

fun main(): IO[Null] = print(toStr(fib(10)))
```

Output:

```text
55
```

- `toStr` is a built-in that turns any value into a `Str`.
- `print` only accepts `Str` and returns an IO action.

That's the whole loop. Next: [Basics](language/basics.md).

## Script mode (`.subs`) — for quick experiments

A `.subs` file needs no `main`: top-level statements run in order.

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

```text
5
10
```

Compile it exactly like a `.subl` file. Handy for trying a snippet before
turning it into a real program.

## Common first-day hiccups

| Symptom | Likely cause |
|---|---|
| `未知函数 stdlib.xxx` / `E-NAME-UNKNOWN` | You emitted a single file instead of the project directory, or the standard library is not mounted. See [Modules](language/modules.md). |
| `node` says module not found | The backend step didn't run, or you ran `node` in the wrong folder. Run `node dist/main.mjs` from where `dist/` was created. |
| Type error on `if` without `else` | An `if` without `else` must have `Null` branches — it is a statement-like construct. Give both branches a value to use it as an expression. |
