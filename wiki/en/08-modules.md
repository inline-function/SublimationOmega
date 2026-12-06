# Modules and projects

[中文](../zh/08-modules.md) | English

Sublimation Omega has no `import`. The project directory itself is the module
tree; the compiler recursively collects every `.subl` file.

## 1. Single-file mode

When there is no standard library and no other directory, compile one file:

```powershell
target/debug/subl-frontend.exe check hello.subl
target/debug/subl-frontend.exe emit hello.subl -o hello.sir
```

In single-file mode the module name is the empty string, so all declarations
live in the root namespace.

## 2. Project mode

Layout:

```text
my-project/
  .settings
  main.subl
  tool/
    math.subl
    deep/
      util.subl
```

Compile the directory:

```powershell
target/debug/subl-frontend.exe check my-project
target/debug/subl-frontend.exe emit my-project -o demo.sir
```

The compiler reads:

- `.subl` files directly under the root: module name empty
- files under `tool/`: module `tool`
- files under `tool/deep/`: module `tool.deep`

**File names do not determine module names; directories do.** A `fun six` in
`tool/math.subl` is called as:

```subl
tool::six(2)
```

not `tool::math::six(2)`.

All `.subl` files in the same directory share one module namespace and can call
each other without qualification.

## 3. Directories are modules

`tool/math.subl`:

```subl
fun triple(n: Nat): Nat = n * 3

fun six(n: Nat): Nat = triple(n * 2)
```

`main.subl`:

```subl
fun main(): IO[Null] = print(toStr(tool::six(2)))
```

Output:

```text
12
```

Nested directories:

```text
tool/
  util.subl
  deep/
    util.subl
```

Calls:

```subl
tool::base(2)
tool::deep::triple(3)
```

`::` is only for module qualification; fields and methods use `.`. Writing
`tool.deep.triple` reports `E-QUALIFIED-DOT`.

## 4. `.settings` and mounts

`.settings` attaches external directories to the project:

```text
mount stdlib ../../stdlib
```

Meaning:

- `mount` is the keyword.
- `stdlib` is the module name after mounting.
- `../../stdlib` is relative to the directory containing `.settings`.

After mounting, files directly under the target belong to module `stdlib`, and
subdirectories to `stdlib.xxx`. Standard library calls are therefore:

```subl
stdlib::listLength(xs)
stdlib::listMap(xs, f)
```

If you write only:

```text
mount stdlib
```

the default target is `stdlib/` next to `.settings`.

A missing path fails while loading the project.

## 5. A mount is not a copy

A mount adds a directory to the module tree; it does not copy files or generate
source. Editing a mounted file is visible on the next compile.

A project can mount several libraries:

```text
mount stdlib ../../stdlib
mount mylib ../../mylib
```

Calls:

```subl
stdlib::strLength("hello")
mylib::helper(1)
```

## 6. Nested `.settings`

A subdirectory can have its own `.settings`. It only affects collection under
that subdirectory and is useful for splitting a large project into independent
units.

Most projects need only one root configuration. If unsure, start with one.

## 7. `@root` and trusted modules

Standard library IO primitives are declared with `@root` and no body:

```subl
@root fun readLine(): IO[Str]
@root fun writeFile(path: Str, contents: Str): IO[Null]
```

These are supplied by the backend runtime. Only trusted modules (the module
tree mounted as `stdlib`) may declare `@root`.

In an ordinary project:

```subl
@root fun evil(n: Nat): Nat
```

reports `E-ROOT-NOT-TRUSTED`.

`@root` functions can be called by qualified or bare name:

```subl
stdlib::readLine()
readLine()
```

provided the standard library is mounted and the name is visible.

## 8. `.subs` scripts

`.subs` is script mode. Top-level statements are wrapped into `main`:

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

Output:

```text
5
10
```

Normal `.subl` files only allow declarations at the top level; `.subs` is for
one-off scripts and experiments.

## 9. Full project pipeline

```powershell
target/debug/subl-frontend.exe check my-project
target/debug/subl-frontend.exe emit my-project -o demo.sir
target/debug/subl-backend-js.exe build demo.sir -o dist
node dist/main.mjs
```

If the project has `.settings`, `check` and `emit` must receive the directory,
not a single file; otherwise mounts and submodules are not loaded.

## 10. Common module errors

| Error | Cause |
|---|---|
| `E-NAME-UNKNOWN` | missing module qualification, or module not mounted |
| `E-QUALIFIED-DOT` | used `.` for a module |
| `E-ROOT-NOT-TRUSTED` | declared `@root` in an ordinary module |
| `E-DUPLICATE-DEF` | duplicate function/type in one module |
| `E-TYPE-UNKNOWN` | type lives in another module without qualification |

## 11. A practical rule

Ask:

- Does this file share declarations with another file?
- Does it need the standard library?
- Does it need `.settings`?

If any answer is yes, use **project directory + `.settings`**, not the
single-file command.