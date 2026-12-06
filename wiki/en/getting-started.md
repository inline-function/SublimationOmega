[中文](../zh/getting-started.md) | English

# Getting started

This page takes you from a checkout to a running program, then shows the
smallest useful examples of types, contracts and proofs.

## 1. Prerequisites

- **Rust 1.87** (see [`rust-toolchain.toml`](../../rust-toolchain.toml)).
- **Node.js 24** for running the JavaScript output and the conformance suite.

From the repository root:

```powershell
cargo build --workspace
node --version
```

## 2. The smallest program

[`examples/hello.subl`](../../examples/hello.subl) is:

```subl
// M0 sample: the smallest program that exercises the whole pipeline.
fun main(): IO[Null] = print("hello")
```

A program needs an entry point of type `IO[Null]`. `print` is a builtin with
signature `(Str) => IO[Null]`; `toStr` is the other universal builtin and has
type `(Any) => Str`.

Compile and run it:

```powershell
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

Expected output:

```text
hello
```

The intermediate file is a binary IR package. The backend also emits
`dist/runtime.mjs`; `dist/main.mjs` is the file you run. The commands are
documented in [tooling](tooling.md).

## 3. Check without emitting

During development, type-check first:

```powershell
cargo run -p subl-frontend -- check examples/hello.subl
```

Output on success:

```text
ok: examples/hello.subl
```

`check` accepts one or more files or directories. A directory is compiled as a
project; a file is compiled as a single compilation unit. To inspect the IR:

```powershell
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt
cargo run -p subl-frontend -- dump hello.sir
```

## 4. Using the standard library

Most useful programs need `stdlib`. A single file does not automatically see
it; mount it in a project. Create a directory (for example at the repository root) with a `.settings`
file. Mount paths are relative to the directory containing `.settings`, so a
project directly under the repository root uses `../stdlib`; the examples under
`examples/<name>/` use `../../stdlib`.

```text
my-project/
├─ .settings
└─ main.subl
```

`.settings`:

```text
mount stdlib ../stdlib
```

`main.subl`:

```subl
fun main(): IO[Null] = do {
    print(stdlib::strConcat("sum=", toStr(stdlib::sumTo(4))))
    print(toStr(stdlib::listSum(stdlib::range(1, 5))))
}
```

Compile the **directory**, not the file, so the mount is seen:

```powershell
cargo run -p subl-frontend -- check my-project
cargo run -p subl-frontend -- emit my-project -o demo.sir
cargo run -p subl-backend-js -- build demo.sir -o dist
node dist/main.mjs
```

Expected output:

```text
sum=10
15
```

Module rules are explained in [modules](modules.md). The complete v1 API is in
[stdlib](stdlib.md).

## 5. A first data type and match

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]

fun length[T](xs: List[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(_, tail) -> 1 + length(tail)
}

fun main(): IO[Null] = do {
    var xs: List[Nat] = Cons(1, Cons(2, Cons(3, Nil)))
    print(toStr(length(xs)))
}
```

`is Cons(_, tail)` tests the constructor and binds its fields. The `_` pattern
discards a field. `when` must be exhaustive; `Nil` plus `Cons` covers the union.
See [syntax](syntax.md#when-and-patterns) and [types](types.md#unions).

## 6. A first contract

```subl
fun safeDiv(a: Int, b: Int)<$2 != 0>: Int = a / b

fun main(): IO[Null] = do {
    print(toStr(safeDiv(10, 2)))
}
```

`<$2 != 0>` is a precondition on the second parameter. The call
`safeDiv(10, 2)` is accepted because the prover can establish `2 != 0`.
A call with an unknown divisor fails with `E-CANNOT-PROVE` unless the caller
supplies a fact:

```subl
fun demo(b: Int)<b != 0>: Int = safeDiv(10, b)
```

See [contracts](contracts.md) for `$`, `$n`, postconditions and contract
propagation.

## 7. A first proof

Proofs are ordinary statements in a block:

```subl
fun main(): IO[Null] {
    axiom p
    axiom p → q
    ∵ p ∴ q
    print("ok")
}
```

`∵ p ∴ q` means “from `p`, conclude `q`”. The automatic prover handles
implication, conjunction, linear arithmetic, quantifier instantiation and more.
See [prover](prover.md).

## 8. Script mode

A `.subs` file can contain top-level statements. They are wrapped into a
`main` automatically:

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

This is the [`script-mode`](../../tests/conformance/cases/script-mode/main.subs)
conformance case; its output is `5` then `10`. Scripts still require a project
directory to see mounted modules.

## 9. The development loop

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/run-examples.ps1
```

`run-examples.ps1` compiles and runs every example and compares output with its
`expected.txt`. The conformance suite is separate:

```powershell
cargo test -p subl-backend-js --test conformance
```

For editor support, build the language server:

```powershell
cargo build -p subl-lsp
# point your LSP client at target/debug/subl-lsp.exe
```

See [tooling](tooling.md) for the full feature list.

## 10. Where to go next

- Learn the grammar: [syntax](syntax.md).
- Understand numeric behaviour: [types](types.md#numbers).
- Write libraries: [functions](functions.md) and [modules](modules.md).
- Specify and prove: [contracts](contracts.md) and [prover](prover.md).
- Fix an error: [limitations and troubleshooting](limitations.md#troubleshooting).