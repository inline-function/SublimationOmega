# Getting started

[中文](../zh/01-getting-started.md) | English

This chapter gets code running and explains what each command does.

## 1. Environment

- Rust 1.87
- Node.js 24

Check versions:

```powershell
rustc --version
node --version
```

Build once from the repository root:

```powershell
cargo build --workspace
```

You get:

```text
target/debug/subl-frontend.exe
target/debug/subl-backend-js.exe
target/debug/subl-lsp.exe
```

Using `target/debug/...` directly is faster than `cargo run` every time.

## 2. The smallest program

Create `hello.subl`:

```subl
fun main(): IO[Null] = print("hello")
```

Three points:

- The entry point is `main`.
- `main` must have type `IO[Null]`.
- `print` already returns `IO[Null]`, so no `do` is needed here.

## 3. Compile and run

Sublimation Omega has two stages:

```text
.subl source
   │  subl-frontend emit
   ▼
.sir binary IR
   │  subl-backend-js build
   ▼
JavaScript + Node runtime
```

Commands:

```powershell
# 1. source -> binary IR
target/debug/subl-frontend.exe emit hello.subl -o hello.sir

# 2. IR -> JavaScript
target/debug/subl-backend-js.exe build hello.sir -o dist

# 3. run
node dist/main.mjs
```

Output:

```text
hello
```

`.sir` is binary. To see a readable rendering:

```powershell
target/debug/subl-frontend.exe emit hello.subl -o hello.sir --dump-ir hello.ir.txt
```

You can also dump an existing package:

```powershell
target/debug/subl-frontend.exe dump hello.sir
```

## 4. Type-check only

```powershell
target/debug/subl-frontend.exe check hello.subl
```

Success:

```text
ok: hello.subl
```

Failure includes an error code, file, line, column, and message:

```text
Error[E-NAME-UNKNOWN]: 未知函数 `prnt`
  --> hello.subl:1:29
```

`check` does not emit `.sir`; it is the fast feedback loop.

## 5. A project that uses the standard library

As soon as code uses `stdlib::` or `1..10`, the project must mount the standard
library.

Layout:

```text
my-project/
  .settings
  main.subl
```

`.settings`:

```text
mount stdlib ../../stdlib
```

The path is relative to `my-project/`.

`main.subl`:

```subl
struct Item(name: Str, price: Nat)

fun total(items: stdlib::List[Item]): Nat =
    stdlib::listSum(stdlib::listMap(items, { item => item.price }))

fun main(): IO[Null] = do {
    var items = stdlib::Cons(
        Item("apple", 3),
        stdlib::Cons(Item("pear", 5), stdlib::Nil),
    )
    print(toStr(total(items)))
}
```

Compile the **directory**, not only `main.subl`, or `.settings` will not be
read:

```powershell
target/debug/subl-frontend.exe check my-project
target/debug/subl-frontend.exe emit my-project -o demo.sir
target/debug/subl-backend-js.exe build demo.sir -o dist
node dist/main.mjs
```

Output:

```text
8
```

## 6. Mounting in one sentence

- Single file, no modules, no standard library: `check file.subl` is enough.
- `stdlib::`, directory modules, or `.settings`: `check project-directory`.

In project mode the compiler recursively collects `.subl` files. A subdirectory
becomes a module automatically: `tool/math.subl` is called as `tool::...`.
There is no `import`.

## 7. Run the repository examples

```powershell
.\scripts\run-examples.ps1
```

The script compiles, emits, and runs every project under `examples/`, then
compares the output with `expected.txt`. The last line is:

```text
all examples passed
```

## 8. Next

- Syntax first: [Syntax](02-syntax.md)
- Numbers and types: [Types](03-types.md)
- A complete program: [Data and patterns](05-data-and-patterns.md)
- Contracts: [Contracts](06-contracts.md)