# 12. Builder and package manager (`subl`)

Source: `crates/subl-cli/` (library modules `manifest.rs`, `resolve.rs`,
`registry.rs`, `lock.rs`, `build.rs` and the clap shell `main.rs`). This
chapter documents the tool as implemented; where a behaviour is a deliberate
limitation it is marked as such.

## 12.1 What `subl` is

`subl` is the build tool and package manager for Sublimation Omega projects
(the cargo of this ecosystem). It does four things:

1. reads a project manifest (`Subl.toml`),
2. resolves the dependency graph against a local registry,
3. records it in a lockfile (`Subl.lock`),
4. mounts the dependencies as modules, compiles the project with the
   frontend (`subl_frontend::project::compile_project`) and drives a backend
   (JavaScript or LLVM).

The CLI is installed by `cargo build -p subl-cli`; the binary is
`target/debug/subl` (`target/release/subl`).

`.settings` is unchanged by `subl`: it stays the per-directory compiler
configuration (`mount`, `profile kernel`, `budget`, `steps`) documented in
`08-stdlib-projects-and-mounts.md` §8.3. `subl` *reads* it and merges it into
the temporary build root; it never rewrites the user's file.

## 12.2 Project layout

```text
myproj/
  Subl.toml         # manifest (required to build with `subl`)
  Subl.lock         # generated lockfile (commit it)
  .settings         # optional per-directory compiler config (unchanged)
  main.subl         # entry point (or whatever [build] entry names)
  src/              # optional: any .subl files are part of the root module
  tests/            # optional: `subl test` runs every .subl/.subs here
  target/           # build output (gitignore it)
    js/             # main.mjs, runtime.mjs, main.sir
    llvm/           # main.ll, main.o, main.bc, program
    .subl/project/  # temporary merged project used for the build
```

The project root is the current directory, or `--project <DIR>` (a global
flag accepted by every subcommand).

`target/` is skipped by the compiler's project walk and by the registry hash,
so build output never contaminates a package hash.

## 12.3 Manifest format (`Subl.toml`)

The `toml` crate is not available in the offline build environment, so
`subl` implements the TOML subset a manifest needs. Supported syntax:

- table headers `[package]`, `[dependencies]`, `[scripts]`, `[build]`
- `key = value` lines where the value is a basic string (`"..."`), an
  integer, a boolean, an array of strings (`["a", "b"]`) or an inline table
  (`{ path = "../x" }`)
- `#` comments to end of line, blank lines

Anything outside this subset is a parse error (never silently ignored), as is
an unknown key inside a known table or an unknown table.

```toml
[package]
name = "demo"                    # required; letters, digits, - and _
version = "0.1.0"                 # optional; must parse as major.minor.patch
edition = "2021"                 # optional, informational
description = "A demo package"   # optional

[dependencies]
mylib = "1.0"                    # a version requirement
other = { path = "../other" }     # a path dependency

[scripts]
run = "subl run"                 # recorded; `subl` does not run scripts itself

[build]
backend = "js"                   # "js" (default) or "llvm"
entry = "main.subl"              # informational default entry
```

Validation performed at parse time:

- `[package] name` is required and must be
  `[A-Za-z0-9_-]+`;
- `[package] version`, when present, must parse as a version;
- every version requirement in `[dependencies]` must parse;
- `[build] backend` must be `js` or `llvm`.

## 12.4 Version semantics

Versions are `major.minor.patch`; a missing component is `0` (`1.2` is
`1.2.0`). Requirements:

| Written      | Meaning |
|--------------|---------|
| `1.2.3`      | exactly `1.2.3` |
| `^1.2.3`     | `>=1.2.3, <2.0.0` (same major, because major > 0) |
| `^0.2.3`     | `>=0.2.3, <0.3.0` (minor is the boundary for 0.x) |
| `^0.0.3`     | exactly `0.0.3` |
| `1.2`        | `^1.2.0` (bare `major.minor`) |
| `1`          | `^1.0.0` (bare major) |
| `>=1.0, <2`  | conjunction of bounds (comma-separated) |
| `*`          | any version |

Resolution rules (`resolve.rs::resolve`):

- For each package, collect every requirement placed on it (from the root
  and from other packages), then pick the **highest available version that
  satisfies all of them**.
- The graph holds **one version per package name**. There is no
  side-by-side version duplication; that is what makes the lockfile
  unambiguous and conflicts visible.
- If a package is already resolved and a later requirement arrives that the
  chosen version does not satisfy, resolution fails with
  `version conflict for \`name\`: ...`.
- Path dependencies are pinned to their directory; their manifest is read
  for further dependencies (transitive path dependencies work).
- Resolution has a depth guard so a dependency cycle is a clean error, not
  an infinite loop.

## 12.5 Registry layout

The local filesystem registry lives at `$SUBL_HOME/registry`
(`$SUBL_HOME` defaults to `~/.subl`; override it for tests or hermetic
builds):

```text
~/.subl/registry/
  mylib/
    1.0.0/
      Subl.toml        # required
      lib.subl
      .settings        # optional; its mounts are hoisted (see 12.7)
    1.1.0/
      ...
  otherlib/
    0.1.0/
      ...
```

A directory counts as a package version when it is named like a version and
contains a `Subl.toml`. Malformed entries are skipped when scanning.

### Package hashes

`registry::package_hash` is the blake3 digest over the whole package
directory:

- every regular file is visited in sorted path order;
- hidden directories (except `.settings` files), `target/`, `out/` and
  `node_modules/` are skipped;
- for each file the hasher is fed the relative path, a NUL byte, the file
  length (little-endian `u64`) and the file bytes.

A rename therefore changes the hash, and build output never does. The hash
is recorded in `Subl.lock` and checked by `--locked` builds and by
`Lock::verify_hashes`.

There is no `publish` subcommand; packages are placed in the registry by
copying a directory into `~/.subl/registry/<name>/<version>/` (or via the
library API `Registry::publish`). This is a deliberate scope limitation.

## 12.6 Lockfile format (`Subl.lock`)

Line-oriented and diff-friendly:

```text
# Sublimation Omega lockfile v1
# Generated by `subl`; do not edit by hand.

[root]
name = demo
version = 0.1.0
deps = mylib

[[package]]
name = mylib
version = 1.0.0
path = /home/you/.subl/registry/mylib/1.0.0
hash = 505bcb...3763
```

- `[root]` records the package name/version and the root's direct
  dependencies.
- One `[[package]]` block per resolved package: exact `version`, the on-disk
  `path`, the content `hash` and its own `deps` (comma-separated names).
- Values are everything after `key = ` to end of line, so paths with spaces
  round-trip. Unknown keys are a parse error (the format is versioned by the
  header line).

Behaviour:

- A normal build resolves, then rewrites `Subl.lock` only when it changed;
  it warns if an older lock's hashes no longer verify.
- `--locked` refuses to write: it fails when the lockfile is missing, when a
  resolved version differs, when a package hash changed, or when the lock
  lists a package that is no longer required.

## 12.7 The build pipeline

`subl build`:

1. `Manifest::load(root)`.
2. `Registry::open()` (`$SUBL_HOME/registry`).
3. `resolve_graph`: build resolver candidates from the registry plus any
   path dependencies, resolve (12.4), then hash every resolved package.
4. Lockfile handling (12.6).
5. `prepare`: when the project has dependencies, a `.settings` file or a
   `tests/` directory, copy the project (minus `target/`, `out/`,
   `node_modules/`, hidden dirs and `tests/`) into
   `target/.subl/project/` and write a merged `.settings`:
   - the project's own lines, with relative `mount` paths rewritten
     absolute;
   - each dependency's own mounts hoisted to the root namespace, then
     `mount <dep-name> <dep-path>` for every resolved package.

   Hoisting matters: a mount declared inside a mounted package would
   otherwise be namespaced (`mylib.stdlib`). Hoisted mounts are written
   **first** so the root-level `mount stdlib ...` wins the canonical-path
   dedupe and stays trusted (`@root` is only legal in a trusted `stdlib`).
6. `subl_frontend::project::compile_project(prepared_dir)`, printing
   diagnostics in the same `Error[CODE]: message` format as the frontend.
7. Write `target/<backend>/main.sir`, then the backend:
   - `js`: `subl_backend_js::emit` → `main.mjs` + `runtime.mjs`;
   - `llvm`: `subl_backend_llvm::build` with `ir_only` in debug mode (just
     `main.ll`) or `object` + `bitcode` in `--release`, plus the linked
     `program` executable when clang is available.

`tests/` is never part of a build: each test file declares its own `main`,
which would collide with the program entry point.

## 12.8 Command reference

```text
subl [--project <DIR>] <COMMAND>
```

| Command | What it does |
|---------|--------------|
| `subl init [name] [--package-name N]` | Create `Subl.toml`, `main.subl`, `.settings`, `.gitignore` and `tests/smoke.subl` in the current dir or a new `name/` dir. |
| `subl build [--backend js\|llvm] [--release] [--locked] [-v]` | Resolve, lock, compile, run the backend. |
| `subl run [--backend ...] [-- args]` | Build, then execute with `node` (JS) or the native binary (LLVM), forwarding args. Exit code is the program's. |
| `subl test [--backend js]` | Run every `tests/**/*.subl`/`*.subs`: each is compiled against the package (and its dependencies) mounted by name and executed; a test passes when it exits 0. Prints `N passed, M failed`. |
| `subl add <name>[@version] [--path P]` | Add/update a `[dependencies]` entry, verifying it exists in the registry first. |
| `subl check [--locked]` | Resolve, lock and type-check without running a backend; prints file/error/warning counts. |
| `subl clean` | Remove `target/`. |
| `subl tree` | Print the resolved dependency graph. |

Exit codes: `0` success, `1` failing tests or a program's non-zero exit,
`2` any error (`error: ...` on stderr).

## 12.9 Examples

```sh
# package a library into the registry
mkdir -p ~/.subl/registry/mylib/1.0.0
cp lib.subl Subl.toml ~/.subl/registry/mylib/1.0.0/

# consumer
subl init demo
cd demo
# edit Subl.toml: [dependencies] mylib = "^1.0"
subl build --backend js
subl run
# hello, Sublimation Omega
subl tree
# demo v(root)
# └── mylib v1.0.0
```

A dependency that mounts the standard library:

```toml
# ~/.subl/registry/mylib/1.0.0/.settings
mount stdlib /path/to/SublimationOmega/stdlib
```

`subl build` hoists that mount to the root, so `stdlib` stays trusted and
`@root` declarations in the standard library compile.

## 12.10 Design choices and limitations

- **TOML subset, hand-written.** No `toml` crate offline; the parser is
  ~450 lines with its own tests. Multi-line arrays, dotted keys and dates
  are unsupported.
- **One version per package.** No duplicate versions of one package in the
  graph (like Go modules rather than Cargo). A diamond that needs two
  incompatible majors is a reported conflict.
- **Local registry only.** No network fetch, no publish command; packages
  are placed on disk. `Registry::publish` exists as a library API.
- **Merged build root.** Dependencies are mounted through a temporary
  `.settings` copy rather than by editing the project; relative mounts are
  made absolute so they keep working from the temporary location.
- **Hash covers the package directory**, not a separate checksum file.
  Build outputs are excluded so a package hashes the same before and after
  being built.
- **LLVM release mode** emits object and bitcode; without clang, `build`
  reports the path to `main.ll` and fails to link an executable.
- **`subl test` runs scripts as programs**, not a test framework: there are
  no assertions beyond the process exit code, and a test that prints is
  expected to exit 0.
