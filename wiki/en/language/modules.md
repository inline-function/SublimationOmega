# Modules

[中文版](../../zh/language/modules.md) · [Getting started](../getting-started.md)

## Directory = module

A project is a directory. The directory you pass to `emit` (or `check`)
is compiled as a whole project. Subdirectories become submodules
automatically, and files inside one directory can see each other.

Layout example:

```text
myproj/
  .settings          (mount lines, see below)
  main.subl
  tool/
    math.subl
    deep/
      util.subl
```

Refer to submodule items with `::` qualification:

```subl
fun main(): IO[Null] = print(toStr(tool::six(2)))
```

where `tool/math.subl` contains:

```subl
fun triple(n: Nat): Nat = n * 3
fun six(n: Nat): Nat = triple(n * 2)
```

Output:

```text
12
```

Nesting works the same way: `tool::deep::triple(3)`.

## `.settings` and `mount`

The project's `.settings` file declares mounts — external directories
made available under a name:

```text
mount stdlib ../../stdlib
```

Mounting is how the standard library becomes `stdlib::listLength(...)`
etc. Path is relative to the directory containing `.settings`. A mount
without a second argument (`mount tool`) mounts the sibling directory
of that name.

**Important:** compile the *directory*, not a single file:

```sh
cargo run -p subl-frontend -- emit myproj -o out.sir   # correct
cargo run -p subl-frontend -- emit myproj/main.subl -o out.sir  # mounts ignored!
```

Emitting a single file compiles just that file with no project settings —
`stdlib::...` and module qualifiers will be unknown
(`E-NAME-UNKNOWN`). This is the most common first-day surprise.

## Qualified names everywhere

Modules qualify functions, types, constructors, and patterns alike:
`stdlib::List[Nat]`, `stdlib::Cons(1, stdlib::Nil)`,
`is stdlib::Ok(v) -> ...`.

A plain `.` is for fields/methods on a value (`u.name`, `xs.filter`);
`::` is for module qualification. Writing `stdlib.listLength` gives
`E-QUALIFIED-DOT`.

## Profiles and budgets in `.settings`

Two more lines you may meet:

```text
profile kernel
budget 8000
steps 200000
```

- `profile kernel` restricts proof strategies in this module subtree
  (no heavy search strategies like `#auto`/`#blast`) — see
  [Proofs](proofs.md).
- `budget`/`steps` set the prover's wall-clock/step budget for the
  project (CLI flags of `check` override them).

## Trusted stdlib and `@root`

Only code mounted under the name `stdlib` is trusted to declare `@root`
(host primitives). Declaring `@root` elsewhere fails with
`E-ROOT-NOT-TRUSTED`. This is by design: it keeps host capabilities
auditable. See the [standard library tour](../guides/standard-library.md).

## Pitfalls

- Emitting one file instead of the project directory (above).
- Namespace qualified with `.` instead of `::` (`E-QUALIFIED-DOT`).
- Duplicate top-level definitions across files in a mount:
  `E-DUPLICATE-DEF`.
- Referring to a submodule that isn't a subdirectory of the project
  (or mounted): names simply won't resolve (`E-NAME-UNKNOWN`).
