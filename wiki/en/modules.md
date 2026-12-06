[中文](../zh/modules.md) | English

# Modules

Sublimation Omega has **no import statements**. Modules are directories, and
visibility is determined by the project layout and `.settings` mounts. Every
`.subl` file in a module belongs to that module; file names do not create
submodules.

## Directory modules

A project is a directory tree:

```text
my-app/
├─ .settings
├─ main.subl
├─ util.subl
└─ tool/
   └─ math.subl
```

If `.settings` contains:

```text
mount tool
```

then `tool/` is the module `tool`. `main.subl` and `util.subl` are both in the
root module. Qualified access uses `::`:

```subl
fun main(): IO[Null] = print(toStr(tool::six(2)))
```

```subl
// tool/math.subl
fun triple(n: Nat): Nat = n * 3
fun six(n: Nat): Nat = triple(n * 2)
```

The conformance case
[`modules`](../../tests/conformance/cases/modules/main.subl) uses exactly this
layout and prints `12`.

Root subdirectories also become modules when the project is compiled as a
directory. A `.settings` file is needed mainly to **mount** directories from
outside the tree (such as `stdlib`) or to rename a directory.

### Nested modules

Mounts are recursive. A module directory can have its own `.settings`:

```text
nested-settings/
├─ .settings            mount app
└─ app/
   ├─ .settings         mount core
   ├─ base.subl
   └─ core/
      ├─ .settings      mount deep ./nested
      ├─ core.subl
      └─ nested/
         ├─ .settings   mount leaf ./sub
         ├─ ops.subl
         └─ sub/
            └─ leaf.subl
```

Names nest with `::`:

```subl
app::base(1)
app::core::value()
app::core::deep::inc(4)
app::core::deep::leaf::twice(6)
```

This is
[`nested-settings`](../../tests/conformance/cases/nested-settings/main.subl).

## `.settings`

The format is line-oriented:

```text
// comment
mount stdlib ../../stdlib
mount tool
mount app ./src/app
```

A `mount` line has:

```text
mount <name> [<path>]
```

- `<name>` becomes the module name (or the child segment under the current
  module).
- `<path>` is relative to the directory containing the `.settings` file.
- If `<path>` is omitted, it defaults to a sibling directory with the same name
  as `<name>`.
- The target must exist; otherwise project loading fails.
- Blank lines and lines starting with `//` are ignored.
- Duplicate mount names in one file are ignored after the first.

The compiler skips hidden directories and the conventional build directories
`out`, `target` and `node_modules`. A directory that is already mounted is not
also collected as an automatic module.

## Project mode vs single-file mode

The frontend chooses project mode when you pass a **directory**:

```powershell
cargo run -p subl-frontend -- check my-app
cargo run -p subl-frontend -- emit my-app -o app.sir
```

If you pass a single file, only that compilation unit is compiled:

```powershell
cargo run -p subl-frontend -- check examples/hello.subl
```

A single file cannot see sibling files or mounted modules. That is why examples
that use `stdlib` contain a `.settings` file and are compiled as directories by
the example runner. Some projects use an empty/comment-only `.settings` just to
force project mode:

```text
// Force project mode so root subdirectories become modules.
```

This is how
[`module-types`](../../tests/conformance/cases/module-types/main.subl) keeps
its two `a` and `b` modules.

## Qualified names

`::` is the only module qualifier:

```subl
stdlib::listLength(xs)
tool::deep::triple(3)
a::User("x")
```

Using `.` for module qualification is `E-QUALIFIED-DOT`:

```subl
stdlib.List      // error: use stdlib::List
```

Qualified names work for:

- functions: `tool::six(2)`;
- function values: `var f = tool::base`;
- types: `var u: a::User = a::make()`;
- constructors: `a::User("c")`;
- patterns: `is a::User(n)`;
- axioms and custom propositions.

### Module-scoped type names

Two modules may define the same type name:

```subl
// a/user.subl
struct User(name: Str)

// b/user.subl
struct User(name: Str, age: Nat)
```

`a::User` and `b::User` are distinct. Inside a module, the unqualified name
resolves in this order:

1. the current module;
2. enclosing modules (parent, then root);
3. an explicitly qualified name if written.

See
[`module-types`](../../tests/conformance/cases/module-types/main.subl), which
prints `a`, `b`, `2`, `c`.

Top-level `axiom`s belong to the module where they are declared, and their
types resolve in that module.

## Script mode (`.subs`)

A `.subs` file is a script. It may contain both declarations and top-level
statements; the compiler wraps the statements into a `main` and sequences them
like a `do` block:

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

This is
[`script-mode/main.subs`](../../tests/conformance/cases/script-mode/main.subs).
Scripts can still be part of a project and see mounted modules, because module
visibility is project-wide.

## The trusted `stdlib` mount

Only a mount **named `stdlib` at the project root** creates trusted modules.
The standard library declares host primitives with `@root`; user code cannot:

```subl
@root fun myEffect(): IO[Null]   // E-ROOT-NOT-TRUSTED in user code
```

The usual mount (paths are relative to the project directory; this one is from
an example under `examples/<name>/`) is:

```text
mount stdlib ../../stdlib
```

It makes `stdlib::readLine`, `stdlib::List`, `stdlib::Cons`, etc. available.
`@root` primitives can also be called by bare name (`readLine()`), and generic
roots can be used as values (`ioPure[Nat]`). See [IO](io.md#roots) and
[stdlib](stdlib.md).

## Common module errors

| Code | Cause |
|---|---|
| `E-QUALIFIED-DOT` | Used `.` instead of `::` |
| `E-UNKNOWN-FIELD` / `E-UNKNOWN-METHOD` | A name that looks qualified is not a module or field |
| `E-ROOT-NOT-TRUSTED` | `@root` outside a trusted `stdlib` mount |
| `E-NAME-UNKNOWN` | Missing mount, wrong module name, or unqualified name outside its module |
| `E-DUPLICATE-DEF` | Two declarations with the same qualified name |
| `E-ALIAS-CYCLE` | Type aliases form a cycle across the project |

If a project compiles alone but not as part of a directory, check whether you
are accidentally compiling a single file instead of the project directory.