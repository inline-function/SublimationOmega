# 7. JavaScript backend and Node runtime

Source: `crates/subl-backend-js/src/lib.rs` (2,144 lines; roughly the first
1,200 lines are the embedded `RUNTIME` JavaScript string) and `main.rs`
(59 lines, CLI).

## 7.1 Contract with the IR

The backend is a pure lowering pass (`emit(&IrFile, &Path)`) with no semantic
analysis. Guarantees it relies on from the frontend:

- Every `Call` callee is resolved (`Callee::{Builtin, Def, Root}`).
- Every method call carries a `MethodResolution` (extension or trait) and
  every trait upcast carries its extension list (`ToTrait`) — the backend
  never searches for witnesses.
- Every value has a `TypeId` in `TypeTable` (the backend looks up `IO[..]`,
  struct fields, and opaqueness from it).
- `@theorem` functions still exist in HIR (kind `Theorem`) and must be
  **skipped**; `@opaque` functions get throwing stubs; `@opaque` types get
  no class.

If any of those is missing, the backend bails (`anyhow` → exit 2) — e.g. a
`@root` name without a runtime implementation fails the build with
`后端缺少 @root 实现 \`<name>\`` (“backend lacks @root implementation”) at
emission time, not at Node run time.

## 7.2 Output files

`emit` writes exactly two files into the output directory (created if
needed):

```text
<out>/runtime.mjs   the embedded runtime (verbatim RUNTIME string)
<out>/main.mjs      imports { __io, __num, __ratFromDecimal, __root, __toStr }
                    from "./runtime.mjs", then struct classes, then functions,
                    then (iff an entry exists) `await __io.run(<main-mangled>());`
```

Emission runs on a dedicated thread with a 64 MiB stack
(`std::thread::Builder::stack_size(64 * 1024 * 1024)`) because JS emission
recurses over blocks/binds/expressions and deeply nested user programs
(long `do` blocks, nested binds) would otherwise overflow the default
stack (a real regression case: `deep-do-block` conformance case, 80 binds).

## 7.3 How HIR maps to JavaScript

| HIR | JavaScript |
|---|---|
| `Struct` definition (non-opaque) | `class <mangled> { constructor(f1,…) { this.__tag = "<mangled>"; this.f1 = f1; … } }` — `emit_struct_class` |
| constructor call (`Struct{def,args}`) | `new <mangled>(args…)` |
| field access | `.f` property; pattern `is Ctor(…)` → `__tag` comparison |
| `FunDef` (`Normal`/`Main`) | plain `function <mangled>(params) { return <body>; }` |
| `FunDef` tail-recursive (pure only) | `while (true) { … }` loop with parameter reassignment (`emit_tail_body`: only when *every* recursive call is in tail position; `IO`-returning functions are excluded) |
| `FunDef` (`Theorem`) | *omitted entirely* — proofs never reach the artifact |
| `FunDef` (`Opaque`) | `function <mangled>(…) { throw new Error("opaque function \`<name>\` called at runtime"); }` |
| `Call{Builtin("print")}` | `__io.print(…)` |
| `Call{Builtin("toStr")}` | `__toStr(…)` |
| `Call{Root(name)}` | `__root.<name>(…)` (with tag arguments injected for the `Result`-returning roots — see §7.5) |
| `Call{Def}` / `FunRef` | direct call of the mangled function (`Inst`/`Apply` wrappers for `forall` instantiation and zero-arg → `IO` coercion are emitted before emission, as HIR nodes) |
| `BinOp` | `__num.add/sub/mul/div/mod/eq/…(a, b)` — Rat-aware dispatch lives in the runtime, not the emitter; `&&`/`\|\|`/`!` are native JS |
| `If` | ternary / `if` expression statement form |
| `When` | tag dispatch over arms; guards preserved |
| `Lambda` | arrow function |
| `Block`, `VarDecl` | IIFE-style block or statement sequence with `const` |
| `Then` / `Bind` / `Pure` / `Inst` | `__io.then/bind/pure` and identity |
| `MethodCall` (`Extension`) | direct call of the extension function |
| `MethodCall` (`Trait`) / `ToTrait` / `DictLit` / `DictCall` | wrapper objects with a `__dict` record of member functions; `DictCall` looks the member up in `__dict` and calls it |
| `Tuple` / `TupleIndex` | JS array `[a, b]` / `[i]` |
| `Range` | materialised list (the frontend guarantees `Nat` bounds) |
| `IsType` | runtime type test via tags / `__dict` membership for traits |
| `Prove` / `Assert` / `Axiom` / proof-if/when / `Strategy` | erased (they are compile-time only; the emitter skips them — the `proven` flag is frontend bookkeeping) |

Names are **mangled** by the frontend (`symbols[].mangled`) and only
*sanitised* here (`sanitize`: non-ASCII → `u<hex>`, other unsafe chars →
`_`; JS reserved words — `default`, `delete`, `export`, … — are
underscore-suffixed, hence the `backend-reserved-name` conformance case).
The backend never invents names for user functions.

## 7.4 Value representations

| Sublimation type | JavaScript value |
|---|---|
| `Nat`, `Int` | `BigInt` (`1n`, …) |
| `Rat` with denominator 1 | `BigInt` (the integer itself) |
| `Rat` otherwise | normalised object `{ __rat: true, n: BigInt, d: BigInt }` (`d > 0`, `gcd(|n|, d) = 1`; built via `__rat(n, d)`) |
| `Str` | JS string; `strLength` returns `BigInt(s.length)` (UTF-16 code units!) |
| `Bool` | JS `true`/`false` |
| `Null` | `null` |
| struct | class instance, fields as properties, `__tag` = mangled name |
| `List[T]` | linked cells `{ __tag: <Nil/Cons mangled>, head, tail }` — the tags come from the actual stdlib `Nil`/`Cons` symbols (the runtime looks them up from the IR, never hardcodes) |
| `IO[T]` | thunk object `{ run: async () => …, cancel?: () => … }` — construction is pure |
| trait value | wrapper exposing members via `__dict`; `is Trait` checks `__dict` shape |
| tuple | JS array |
| function | JS function |

Numeric operations route through `__num` in the runtime: if either operand
is a Rat object, both are lifted (`__toRat`) and the operation is exact
rational arithmetic; division `a / b` on two BigInts is BigInt division
(integer division — the frontend’s typing already decided Rat vs integer
division and the emitter picks `__num.div` vs `__num.ratDiv` accordingly).
`__ratFromDecimal("1.25")` builds the exact rational from the literal text.
`__toStr` renders Rats as `n` or `n/d`, everything else via `String()`.

Booleans from user code are `True`/`False` literals → `true`/`false`.

**Print semantics:** `print(s)` logs `String(s)` with a trailing newline
(`console.log`). `toStr` is the pure renderer (numbers → decimal, Rat →
fraction form, strings as-is, booleans via `String(value)`).

## 7.5 The runtime (`runtime.mjs` contract)

Exports: `__rat`, `__ratFromDecimal`, `__num`, `__toStr`, `__io`, `__root`.

### `__num`

`add, sub, mul, div, ratDiv, mod, eq, ne, lt, le, gt, ge` — each takes two
values and returns a BigInt or a normalised Rat object. Comparison
cross-multiplies when Rats are involved. `mod` is JS `%` (sign follows the
dividend — Nat `%` is therefore always non-negative for valid inputs).

### `__io`

The effect system in miniature:

- `print(s)` → action logging `s`.
- `pure(v)` → action returning `v`.
- `then(a, b)` → run `a`, discard, run `b`; `cancel` propagates to both.
- `bind(a, f)` → run `a`, feed to `f`, run the result; cancellation-aware
  (a cancelled bind never starts the continuation: the pending run is
  parked on a promise that never settles, mirroring structured
  cancellation).
- `map(a, f)` → run `a`, transform.
- `run(action)` → `await action.run()` — the single top-level execution
  point emitted after `main()`.

Every composable action optionally implements `cancel()`; combinators must
propagate it (the runtime’s `then`/`bind`/`map` all do). Timeouts and races
in `__root` are built on the same convention.

### `__root` — the `@root` registry

One entry per `@root` declaration in `stdlib/core.subl` (53 functions;
listed in `08-…` §3). Grouped:

- **Pure helpers**: `hostDouble`, `strConcat`, `strLength`, `strCharAt`,
  `strUpper`, `absInt`, `powNat`, `minNat`, `maxNat`, `jsonGet`, `jsonAt`,
  `jsonToStr`.
- **Files**: `readLine` (stdin line reader), `readFile`, `writeFile`,
  `readFileResult`, `writeFileResult` (the `*Result` variants return
  `Result[T, Str]` actions; the emitter injects the `Ok`/`Err`/`Pair`/`StrPair`
  tags of the *program’s* stdlib so result values match the program’s own
  constructors — see `stdlib_type_tag`).
- **Parallelism**: `par2Result`, `par2`, `par2Plain`, `parAll`, `parMap` —
  run actions concurrently (bounded by native promise scheduling), collect
  into `List` values by walking Sublimation lists.
- **Timing/cancellation**: `ioDelay`, `ioTimeout`, `ioCancelAfter`, `now`
  (epoch millis as `Int`), `rand` (`Rat` in `[0,1)`ish), `ioScope` (an
  `AsyncLocalStorage`-tracked cancellation scope: cancelling the scope
  cancels every tracked action inside it — this is the mechanism behind
  `io-scope-cancel`), `race2`, `raceAll`, `ioFinally`.
- **Streams**: `openRead`, `openWrite`, `openStdin`, `readChunk`,
  `writeChunk`, `closeStream`, `withStream`. Handles are `Nat` ids into a
  runtime `Map`; `Chunk(data, eof)` values report EOF. Read buffering uses
  `StringDecoder` so multi-byte UTF-8 splits across chunks are safe.
- **TCP/TLS**: `openTcp`, `openTcpTimeout`, `openTls`, `openTlsTimeout`,
  `listenTcp`, `listenTls`, `acceptTcp`, `acceptTcpTimeout`,
  `acceptTcpMany`, `localPort`, `closeServer`. Timeouts destroy the pending
  socket and yield the `Err("timeout")` arm. Streams and servers are tagged
  objects (`{ __tag, handle }`) so they round-trip through `Stream`/`Server`
  struct values.

A `@root` function whose name has no `__root` entry fails emission
(`后端缺少 @root 实现`). Adding a root is therefore a three-step change:
declare in `core.subl` (trusted stdlib only), implement here, add a
conformance case.

## 7.6 The `main` execution contract

If `header.entry` is set, the emitter appends:

```js
await __io.run(<main-mangled>());
```

Top-level `await` is legal because the artifact is an ES module run by
Node 24. There is no implicit error trapping: an uncaught rejection (e.g.
calling an `@opaque` stub, or a failed file action outside a `Result`
variant) crashes the process with a stack trace — conformance cases expect
exactly this for the error paths they exercise.

## 7.7 Known backend limitations

- `--sourcemap` is parsed and ignored (no source maps are emitted).
- `strLength`/`strCharAt` operate on UTF-16 code units, not Unicode scalar
  values or graphemes — a latent portability wart for non-BMP text.
- Tail-call optimisation covers pure self-recursion where every recursive
  call is in tail position; mutual tail recursion through other functions
  and `IO`-returning recursion are not loop-ified (deep `do` blocks are
  handled by the emitter’s big-stack thread instead).
- No minification, no tree-shaking: every struct/function in the IR is
  emitted, including unused library code.
- Division by zero in Rat arithmetic produces a JS `RangeError`/BigInt
  exception at run time; the language does not define a stuck-value
  semantics for it (checked inputs are the program’s responsibility).
