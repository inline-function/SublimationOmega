# subl-backend-llvm

Sublimation Omega LLVM backend: `.sir -> LLVM IR text -> native executable/object/bitcode`.

It reads the same binary IR container as the JS backend (`subl-ir` does all
container parsing: magic, format version, schema fingerprint, section CRCs),
lowers the HIR to LLVM IR assembly, and drives `clang`/`llc` when available.
The backend aims for full parity with the JS backend: the same `.sir` can be
built by either backend and, for the programs in the test suites, produces
identical stdout.

## Build & run

```bash
# 1. source -> binary IR (project dir needs a .settings mounting the stdlib)
cargo run -p subl-frontend -- emit <project-dir> -o out.sir

# 2. IR -> LLVM IR (+ native executable when clang is present)
cargo run -p subl-backend-llvm -- build out.sir -o dist
#    dist/main.ll        LLVM IR text (always written)
#    dist/program        native executable (when clang found)

# 3. run
./dist/program
```

Options (mirroring `subl-backend-js build <input> -o <dir>`):

| Flag          | Effect                                                     |
|---------------|------------------------------------------------------------|
| `--ir-only`   | only write `main.ll`; never invoke clang/llc               |
| `--object`    | also emit `main.o` (via `clang -c` or `llc -filetype=obj`) |
| `--bitcode`   | also emit `main.bc` (via `clang -emit-llvm`)               |

Toolchain discovery: `$SUBL_LLVM_CLANG` / `$SUBL_LLC` overrides, then `clang` /
`llc` on `PATH`. Linking needs `-lpthread` and OpenSSL (`-lssl -lcrypto`) for
the thread/TLS runtime; if only the soname libraries exist (`libssl.so.3`),
the link is retried with `-l:libssl.so.3 -l:libcrypto.so.3`. If no toolchain
exists, `main.ll` (and `main.o` when `llc` exists) is still produced and the
CLI exits non-zero with manual-link instructions (remember the `-lssl` flags).

## Representation

Every language value is one `i64` word:

- `Nat`/`Int`/`Rat` integers: `(n << 3) | 0`. Bool: `4`/`5`. Null: `6`.
- `Str`: pointer tagged `| 1`, pointing at an 8-byte header (`i64 1`) followed
  by NUL-terminated bytes. Literals are headered `private constant` globals.
- Function values: closure heap objects tagged `| 2`:
  `{ kind, ncap, fnptr, capture0, ... }`. A lambda becomes a generated
  function taking `(env, args...)`; calling loads `fnptr` and calls through
  it with the closure as the environment.
- Heap values (structs, tuples, trait values, dictionaries, IO thunks,
  rationals, thread boxes): pointer tagged `| 3`. The first word is a kind
  constant: structs `1000000+tag`, tuples `2000000+arity`, Rat `3000001`,
  IO `4000001`, closures `5000001`, trait values/dicts `6000000/6000001`.
  All fields are `i64` words, so generic containers work by erasure.
- `Rat`: canonical integers are plain tagged ints (like the JS backend);
  non-integers are heap objects `{RAT_KIND, n, d}` with `d > 0` and
  `gcd(|n|, d) = 1`. Arithmetic uses `i128` intermediates and traps on
  overflow of the stored `i64` parts. `/` on a Rat-typed result is exact
  rational division; on Int/Nat it is truncating integer division. Division
  or modulo by zero traps (`RangeError: Division by zero`, exit 1).
- Generic functions are emitted **once**, with type parameters erased to
  `Any`, matching the JS backend's untyped runtime. The same function body
  therefore serves every instantiation (closures included).
- Traits: a trait value is `{ TRAIT_KIND, value, dict }`; a dictionary is
  `{ DICT_KIND, fnptr0, fnptr1, ... }` laid out as the flattened
  (parents-first) member list of the trait. Generic functions expecting a
  dictionary take it as a hidden trailing parameter (the frontend's
  `dict_*` params, `DictLit` and `DictCall` nodes); method calls on trait
  values dispatch through the object's dictionary. Because subtrait
  dictionaries extend the parent prefix, upcasts are free.
- `IO[T]` is a thunk heap object `{ fnptr, payload... }` whose run function
  is a runtime interpreter entry point. Constructing an action is pure;
  effects happen when the action is run (`do` sequencing via `Then`/`Bind`,
  a `var x = <IO action>` binding, or the entry point). This matches the JS
  backend's `{ run }` objects, including `repeatIO`-style combinators.
- Self-tail-recursion in pure functions becomes a `while`-style loop
  (mirroring the JS backend's TCO transform), so deep tail recursion does
  not grow the native stack.

A hand-written LLVM runtime (`src/runtime.rs`, needs only libc + pthread +
OpenSSL) provides: JS-faithful `String(value)` printing (`rt_to_str`:
structs/dicts/IO are `[object Object]`, tuples join with commas, rationals
print as `n` or `n/d`), checked 61-bit integer arithmetic (overflow traps),
exact rationals, UTF-8-aware string operations (`strLength` counts UTF-16
code units like JS, `strCharAt` indexes code points / UTF-16 units,
`strUpper` covers ASCII + Latin-1 + Greek + Cyrillic), a JSON parser
(`jsonGet`/`jsonAt` return the JS-converted value), file and stdin streaming,
pthread-based parallelism (`par2`/`parAll`/`parMap` run children on threads;
`race2`/`raceAll`/`ioTimeout` poll for the winner and cancel losers;
`ioCancelAfter`/`ioScope` mirror the JS cancelability rules), and TCP/TLS
sockets via libc + OpenSSL. `rand` returns a Rat in `[0, 1)` with six
decimal digits, like the JS `Math.random().toFixed(6)`.

## Supported (no longer a subset)

- Everything in the JS backend: closures/lambdas as values (trailing
  lambdas and `$` lower to ordinary `Lambda`/`Apply` nodes in HIR),
  function-typed parameters, recursive local functions, generic functions
  and dictionaries, trait values and dispatch, `is T` runtime tests for
  primitives, structs, unions, tuples and traits, aggregates in
  `print`/`toStr`, the full stdlib `@root` surface (files, JSON, streams,
  TCP, TLS, parallel/race/timeout/scope combinators), and the self-tail
  loop transform.
- Proof-level constructs (`axiom`/`prove`/`assert`/strategies/theorems) are
  erased, matching the JS backend.

## Documented limitations

- **Integer range**: payloads are 61-bit (`[-2^60, 2^60-1]`). The JS backend
  has arbitrary-precision `BigInt`; values outside the range trap with
  `RangeError: integer overflow`. `Nat` literals above the range are a
  compile-time error. Rational numerators/denominators are `i64` (products
  computed in `i128` before normalisation); a normalised result that does
  not fit traps the same way.
- **Strings**: the JS backend uses UTF-16; this backend stores UTF-8 bytes.
  Observable differences are limited to the edges of `strLength`/`strCharAt`
  with astral-plane characters (counted as 2 units, but `strCharAt` returns
  the full code point) and `strUpper` for scripts outside the mapped ranges.
- **Memory**: heap objects and strings are `calloc`/`malloc`ed and never
  freed (process-lifetime leak, like an arena). Programs that allocate
  unboundedly in a loop will exhaust memory eventually.
- **TLS timeouts** use socket timeouts plus the OpenSSL handshake; a TLS
  peer that stalls mid-handshake past the deadline returns the generic
  `"tls handshake failed"` error unless the failure looks like a timeout.
- **Errors** from failing IO actions print the message to stderr and exit 1
  (JS prints a stack trace); unhandled match failure traps the same way.

## Tests

```bash
cargo test -p subl-backend-llvm
```

- `tests/e2e.rs`: compile tiny `.subl` projects with `subl-frontend`,
  round-trip the `.sir` container, build with this backend, execute the
  native binary and compare stdout. Covers hello world, structs/recursion,
  `readLine`, generic lists/results, closures and captures, trait dispatch
  and upcasts, dictionary passing for constrained generics, Rat arithmetic,
  aggregate printing, exact runtime type tests, lazy `do`/`bind` IO,
  recursive local functions, tail recursion depth, and a real-stdlib program
  (`stdlib::listSum`/`listMap`/`listFilter` with lambdas).
- `tests/conformance.rs`: runs the shared conformance corpus
  (`tests/conformance/cases`) through this backend and compares stdout with
  the same expectations the JS backend uses. By default it skips cases that
  mount the stdlib via `.settings`: each such case re-proves the entire
  stdlib (the frontend's persistent proof cache is keyed by a hash of all
  sources, so it never hits across cases) at roughly 1–2 minutes per case on
  a phone-class machine. Set `SUBL_LLVM_CONF_ALL=1` to run the full corpus.
- Differential verification: three real programs using the full stdlib
  (List/Map/Filter/Sort, traits + witnesses, Rat/String/Set/Map/Option/
  Result) were emitted once and built with *both* backends; stdout was
  byte-identical between `node` and the native binaries.
