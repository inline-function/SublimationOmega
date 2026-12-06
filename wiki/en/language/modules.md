# Modules and mounts

[Back to English Wiki](../README.md) | [中文](../../zh/language/modules.md)

> The code on this page was run from `target/wiki-verify/modules/` and `target/wiki-verify/script/`.

## A directory is a module

There is no `import`. A directory maps to a module, and the directory name is the module name:

```text
app/
├─ .settings          # mount tool
├─ main.subl          # root module
└─ tool/
   ├─ math.subl       # module tool
   └─ deep/
      ├─ more.subl    # module tool.deep
      └─ util.subl    # module tool.deep
```

- Several `.subl` files in one directory belong to the same module.
- Functions in the same module may be called by their bare names.
- Other modules are called as `module::function`.
- Nested modules use `tool::deep::triple`.

## `.settings`

Each line mounts something:

```text
mount tool
```

This mounts the `tool/` directory as module `tool`.

A path may be given explicitly:

```text
mount stdlib ../../../stdlib
```

Paths are relative to the directory containing `.settings`.

## Example

`target/wiki-verify/modules/.settings`:

```text
mount tool
```

`tool/math.subl`:

```subl
fun six(n: Nat): Nat = tool::deep::triple(n * 2)
```

`tool/deep/more.subl`:

```subl
fun base(x: Nat): Nat = x + 1
```

`tool/deep/util.subl`:

```subl
fun triple(n: Nat): Nat = n * 3

fun describe(x: Nat): Str = toStr(base(x) + triple(x))
```

`main.subl`:

```subl
fun main(): IO[Null] = do {
    print(toStr(tool::six(2)))
    print(toStr(tool::deep::triple(3)))
    print(tool::deep::describe(2))
    var f = tool::deep::triple
    print(toStr(f(5)))
}
```

Expected output:

```text
12
9
9
15
```

`describe` calls `base` and `triple` directly. They live in different files but both belong to module `tool.deep`.

## Compile the whole project

A directory with `.settings` must be compiled as a project:

```powershell
cargo run -q -p subl-frontend -- check target/wiki-verify/modules
cargo run -q -p subl-frontend -- emit target/wiki-verify/modules -o modules.sir
```

Passing only `main.subl` as a single file will not mount `tool::...`, so those names are unknown.

## `.subs` scripts

A `.subs` file accepts top-level statements:

```subl
print("script start")
var x = 2 + 3
print(toStr(x))
```

Compile and run:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/script/main.subs -o script.sir
cargo run -q -p subl-backend-js -- build script.sir -o script-dist
node script-dist/main.mjs
```

Expected output:

```text
script start
5
```

`.subs` is convenient for small scripts; normal programs should still use `main` and modules.

## Verified

- Probes: `target/wiki-verify/modules/` (with `.settings` and subdirectories), `target/wiki-verify/script/main.subs`
- Commands are shown above; project output was `12 / 9 / 9 / 15`, script output was `script start / 5`.
