# 8. Standard library, projects, and mounts

Sources: `stdlib/*.subl`, `crates/subl-frontend/src/project.rs`,
`config.rs`, `lower.rs` (trusted-module and `@root` rules), and
`stdlib/core.subl`’s `@root` declarations mirrored by the backend runtime
(`07-…` §7.5).

## 8.1 Single-file vs project compilation

`compile_file(path)` (in `subl-frontend/src/lib.rs`) reads one file and
calls `compile_source`, which builds a one-module world: module `""`
holding that file, no mounts, no trusted modules, no kernel profile, no
project budgets. `compile_project(root)` (`project.rs`) walks a directory
into a module tree and calls `lower` with the project’s trusted set,
kernel-module list, and budget.

Consequences a maintainer must internalise:

- `@root` is illegal in single-file mode (`E-ROOT-NOT-TRUSTED`), because
  trust is granted purely by mount name (§8.3).
- `.settings` is ignored for single files (there is no directory context
  to read it from) — `check foo.subl` never sees `foo`’s neighbours’ mounts.
- Cross-file visibility only exists in project mode.
- A `.subs` script gets a synthetic `main(): IO[Null]` in both modes.

The conformance runner picks the mode per case: if the case directory
contains `.settings`, it runs `compile_project(case)`; otherwise it compiles
`main.subl` or `main.subs` as a single file (`crates/subl-backend-js/tests/conformance.rs`).

## 8.2 How the module tree is built

For project root `R`:

1. `R` itself is module `""` (the root module, displayed as `<root>`).
2. Every subdirectory `R/a/b` that is not skipped becomes module `a.b`
   (dot-separated, relative to root). Skipped: dot-directories, `out`,
   `target`, `node_modules`.
3. Every `mount <name> [<path>]` in a `.settings` attaches the target
   directory (default `R/<name>`) as module `<current module>.<name>`,
   recursively collecting its own subdirectories and nested `.settings`.
   A mount target is not double-collected by the ordinary walk.
4. Files are `.subl` (declarations) and `.subs` (scripts); everything else
   is ignored. Duplicate visits are prevented by canonicalised paths.
5. Modules are numbered in sorted order of names (including implicit
   prefix modules), and `Mount` edges connect each module to its parent
   segment. The root module always exists.

Referencing across modules uses the dotted module name and `::`:
`stdlib::listLength(xs)`, `omega.laws::addComm(a, b)`. A plain name refers
to the current module first, then visible declarations.

Fact visibility across modules (`fact_visible_to` in `lower.rs`): facts
declared in module `M` are visible in `M` and in modules beneath it,
but not in siblings or parents. That is what lets `foundations/zfc.subl`
supply axioms to `foundations/set/*` while keeping unrelated subtrees
(and application code) unpolluted. The same rule governs extension-method
visibility for trait satisfaction (§5.3 of `04-…`).

## 8.3 `.settings` reference

`.settings` is a plain-text file read in every directory of a project.
Lines are whitespace-tokenised; blank lines and `// …` comments are
ignored. Everything else is silently ignored (typos do nothing).

| Line | Where read | Meaning |
|---|---|---|
| `mount <name> [<path>]` | every directory (`read_mounts_in`) | attach `<path>` (default `<name>`) as submodule `<name>`; target must exist as a directory; name must be `stdlib` for the subtree to be *trusted* |
| `profile kernel` | every directory (`read_kernel_profile_in`) | restrict strategies for this module and all nested modules to the kernel profile (§8.5) |
| `budget <ms>` | **root** `.settings` only (`read_budget_in`) | default per-obligation wall-clock budget |
| `steps <n>` | **root** `.settings` only | default per-obligation step budget |

Notes verified in code:

- `mount stdlib ../../stdlib` is the canonical line in conformance cases
  and in any app that wants the standard library and `@root` trust.
- Trusted modules = modules whose name is `stdlib` or starts with
  `stdlib.` **and** whose root mount is literally named `stdlib`. Naming a
  mount `myStd` gives you the code but not the trust.
- Kernel profile is inherited by descendants (`module_has_kernel_profile`:
  `kernel.is_empty() || module == kernel || module.starts_with(kernel + ".")`).
  `foundations/.settings` contains exactly `profile kernel`.
- Budget/precedence: CLI > `SUBL_*` env > `.settings` > defaults
  (`05-…` §5.6). Only fields not pinned by CLI can be overridden by
  `.settings`.
- The file is named `.settings`, not `settings`, and is not hidden-file
  special-cased anywhere else.

## 8.4 Standard library modules (12 files)

Mounted as `stdlib`; every file is in that module tree (file `list.subl` is
`stdlib::list`’s contents, but modules are directories in this scheme, so
all `stdlib/*.subl` files live in module `stdlib` itself). Reference types
and functions with `stdlib::`.

### 8.4.1 `core.subl` (56 lines) — primitive declarations + 53 `@root`s

Structs: `Stream(handle: Nat)`, `Chunk(data: Str, eof: Bool)`,
`Server(handle: Nat)`.

The 53 `@root` declarations are the host surface (implemented in
`runtime.mjs`’s `__root`, `07-…` §7.5). Grouped as declared:

```text
strings/json   strConcat strLength strCharAt strUpper jsonGet jsonAt jsonToStr
numbers        absInt powNat minNat maxNat hostDouble
console/file   readLine readFile writeFile readFileResult writeFileResult
pure/fail      ioPure ioFail ioOk ioResultFail
parallel       par2Result par2Plain par2 parAll parMap
timing/cancel  ioDelay ioTimeout ioCancelAfter now rand
streams        openRead openWrite openStdin readChunk writeChunk closeStream withStream
tcp/tls        openTcp openTcpTimeout openTls openTlsTimeout listenTcp listenTls
               acceptTcp acceptTcpTimeout acceptTcpMany localPort closeServer
scope/race     ioScope race2 raceAll ioFinally
```

Signature highlights (verbatim from source): `ioPure[A](value: A): IO[A]`,
`par2[A, B](a: IO[Result[A, Str]], b: IO[Result[B, Str]]): IO[Result[Pair[A, B], Str]]`,
`parMap[A, B](xs: List[A], f: (A) => IO[Result[B, Str]]): IO[Result[List[B], Str]]`,
`withStream[A](stream: Stream, body: (Stream) => IO[Result[A, Str]]): IO[Result[A, Str]]`,
`ioScope[A](body: IO[A]): IO[A]`.

### 8.4.2 `axioms.subl` (1 line)

```subl
axiom 1 + 1 = 2
axiom 2 + 2 = 4
```

Two top-level axioms (both counted by `subl-frontend axioms stdlib` → 2).

### 8.4.3 `io.subl` (35 lines) — IO loop combinators

`repeatIO(n, step)` (structural recursion), `forever(step)` and
`whileIO(init, cond, step)`, the latter two marked `@diverges`. Design note
from the file: pure functions must be total; anything that may not
terminate lives here explicitly so `subl-frontend diverges` can enumerate
it.

### 8.4.4 `list.subl` (313 lines)

- Data: `List[T] = Nil | Cons[T]`, plus a Nat-specialised `NList`
  (`nlist3`, `nlistSum`, `nlistSize`) as examples.
- Functions: `listLength`, `listAppend`, `listMap`, `listFilter`,
  `listMem` (the `∈` target for lists), `listReverseOnto`, `listReverse`,
  `listRange`, `rangeFrom`, `range`, `listFold`, `listGet`, `listTake`,
  `listDrop`, `listSlice`, `listInsert`, `listSort`, `listIsEmpty`,
  `listHead`, `listTail`, `listLast`, `listConcat`, `listFlatMap`, `listAny`,
  `listAll`, `listElem`, `listSum`, `listRepeat`, `listZip`, `listUpdateAt`,
  `listNonEmpty`.
- Extension methods on `List[T]`: `filter, map, append, reverse, take, drop,
  first, last, get` with contracts.

**Honest status (from the file’s own header, verified against the source):**
`filter` (4 postconditions) and `reverse` (2) are *proven*, relying on the
`@theorem` lemma chain `listFilterMem`, `listReverseOntoMemOf`,
`listReverseMemOf`, `listReverseMem` (all discharged with `#auto`).
`map`, `append`, `take`, `drop` still assert 10 postconditions with in-body
`axiom`s (unproven assumptions). `first`, `last`, `get` deliberately have
*no* contracts because they would need unproven L1–L5 lemmas (ADT
induction limits). `consNotEmpty` / `nilNotEmpty` are simple `#simp`
theorems.

### 8.4.5 `optional.subl` (47 lines)

`NatOpt` (`OptNone | OptSome`) examples, plus generic `Option[T]`
(`NoValue | SomeValue[T]`) with `some`, `none`, `optionGetOr`,
`optionIsSome`, `optionIsNone`, `optionMap`, `optionAndThen`, `optionToList`.

### 8.4.6 `result.subl` (46 lines)

`Result[T, E] = Ok[T] | Err[E]`; `Pair[A, B](first, second)`; `StrPair`;
`NatResult` example; helpers `resOk`, `resOrElse`, `resultGetOr`,
`resultIsOk`, `resultIsErr`, `resultMap`, `resultMapErr`, `resultAndThen`.
`Pair`, `Ok`, `Err`, `StrPair` are also the constructor tags the JS runtime
injects into `@root` result values (`07-…` §7.5).

### 8.4.7 `set.subl` (71 lines)

Two layers: Nat-specialised `NSet` (`NSetNil | NSetCons`) with
`setEmpty`, `setContains`, `setAdd`, `setSize`, `setUnion`; generic
`Set[T]` (`SetNil | SetCons[T]`) with `setNew`, `setHas`, `setInsert`,
`setCount`, `setDelete`, `setToList`, `setFromList`, `setMerge`,
`setIntersect`, `setDifference` (all taking an `eq: (T, T) => Bool`).

### 8.4.8 `map.subl` (70 lines)

Nat-specialised `NMap` (`mapEmpty`, `mapPut`, `mapGet`, `mapSize`) and
generic assoc-list `Map[K, V]` (`mapNew`, `mapInsert`, `mapHas`,
`mapLookup`, `mapCount`, `mapDelete`, `mapKeys`, `mapValues`, `mapToList`,
`mapFromList`). `mapFromList` uses `Pair.first`/`.second`.

### 8.4.9 `math.subl` (28 lines)

`sumTo`, `fact`, `fib`, `isEven`/`isOdd` (mutual), `modNat`, `gcdFrom`,
`gcd`, `natAbsDiff`, `clampNat`, `square`, `cube`, `triangle`. Note
`triangle(n) = (n * (n + 1)) / 2` relies on Nat integer division.

### 8.4.10 `string.subl` (23 lines)

`greet`, `shout`, `strIsEmpty`, `strRepeat`, `strConcatAll`, `strJoin`,
`strSurround` — all built on `strConcat`/`strUpper`/`strLength` roots.

### 8.4.11 `theorems.subl` (26 lines)

Five real `@theorem`s proved with `#ring`: `addComm`, `addAssoc`,
`addZero`, `mulOne`, `mulZero` over `Nat`.

### 8.4.12 `traits.subl` (10 lines)

`trait Show { fun show(): Str }`, `trait Eq[T] { fun eq(other: T): Bool }`,
`trait Ord[T] { fun compare(other: T): Int }` — declarations only; witness
extensions come from user code.

### Module summary table

| File | Lines | Main exports |
|---|---|---|
| core.subl | 56 | Stream/Chunk/Server structs, 53 `@root` functions |
| list.subl | 313 | `List`, ~35 functions, 9 List extensions with contracts |
| axioms.subl | 1 | 2 axioms |
| io.subl | 35 | `repeatIO`, `forever`, `whileIO` |
| map.subl | 70 | `NMap`, `Map`, 15 functions |
| set.subl | 71 | `NSet`, `Set`, 15 functions |
| optional.subl | 47 | `Option`, 9 functions |
| result.subl | 46 | `Result`, `Pair`, `StrPair`, 11 functions |
| math.subl | 28 | 12 arithmetic functions |
| string.subl | 23 | 7 string helpers |
| theorems.subl | 26 | 5 theorems |
| traits.subl | 10 | 3 traits |

## 8.5 Using the stdlib from an application

The minimal app project:

```text
app/
├─ .settings                 mount stdlib ../../stdlib
└─ main.subl
```

```subl
fun main(): IO[Null] = print(stdlib::greet("omega"))
```

- Without the mount, `stdlib::…` names are unknown and `@root`-implemented
  functions do not exist.
- With the mount, all 53 roots are available and the JS backend’s
  `__root` registry covers them.
- `check app/` compiles the app *and* the stdlib sources as one IR unit
  (they become part of every emit), so stdlib errors surface in app builds
  too.
- The stdlib itself has no `.settings`: it is checked as part of a project
  that mounts it, never standalone with `@root`s (hence the
  `E-ROOT-NOT-TRUSTED` when you `check stdlib` directly).

## 8.6 Kernel profile vs default profile

- `default` profile (no `profile kernel`): all 16 strategies usable,
  including `auto` and `blast` (general search).
- `kernel` profile (`foundations/` and anything marked): `auto` and `blast`
  are **errors** (`E-STRATEGY-NOT-IN-PROFILE`), `#decide` is engine-isolated
  (`simp` ∥ bounded `inst(96)`, no Auto fallback), `#apply` cannot fall back
  to full Auto. Audit with `subl-frontend profiles <dir>`; the intended
  result for foundations is 0 violations.

Why: kernel modules are the trusted base of the mathematics library; their
proofs must be locally checkable and reproducible, not dependent on search.

## 8.7 foundations/ (the maths library, `profile kernel`)

14 `.subl` files, 4,442 lines, layered bottom-up (`foundations/README.md`):

```text
logic/classical   LEM as a prop schema (the only classical assumption)
zfc               Set, ∈ (myMem), empty/pair/union/power/subset, Separation schema
typecode          deep type codes (e : #T) avoiding Type : Type
omega             ω, successor, induction schema, laws, order
set/lemmas        membership lemmas (pair/union/successor/injectivity…)
set/common        subset reflexivity, union/intro, empty set, power set…
recur             function sets, iteration, primitive recursion
int               ℤ as difference pairs of ω
rat               ℚ as quotient pairs of ℤ
real/cuts         Dedekind cuts
real/pow          real exponentiation
parity            parity → irrationality of √2
```

`foundations/README.md` states 75 axioms, 311 theorems, and that not every
file has been fully verified in one run (see `11-…` for the honest
limitations). The kernel profile is how the library keeps its proof base
auditable: `#auto` is banned there by construction.

## 8.8 Project loading checklist for maintainers

When a project behaves unexpectedly:

1. `subl-frontend check <dir> --progress` → look at the `project` event:
   it prints the file count and the effective budget.
2. Is the trusted mount named exactly `stdlib`? (`E-ROOT-NOT-TRUSTED` says no.)
3. Is the `.settings` in the right directory? (`mount` is per-directory;
   `budget`/`steps` only at root.)
4. Are you compiling the same directory you edited? Duplicate module names
   across mount and ordinary walk are prevented by canonicalisation, but a
   *sibling copy* of stdlib mounted twice under different names is legal and
   confusing.
5. `subl-frontend profiles <dir>` to see which modules ended up kernel.
6. `subl-frontend axioms <dir>` / `diverges` / `io-contracts` for audits.
