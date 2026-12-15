# 10. Testing

Three layers: Rust unit/integration tests inside each crate, the
conformance suite (384 black-box cases), and the soundness gate. Plus manual
audits via the CLI (`axioms`, `profiles`, `diverges`, `io-contracts`).

## 10.1 The gates

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`cargo test --workspace` includes the conformance test (it is a normal
`#[test]` in `subl-backend-js/tests/conformance.rs`) and therefore needs
`node` on PATH and takes the longest. For a focused run use the per-target
commands below. Behavioural gates in addition: the soundness case must be
*rejected*, and the full conformance suite must pass.

## 10.2 Conformance suite

Location: `tests/conformance/cases/<name>/`. Current count: **384 case
directories** (341 of them expect successful runs with a stdout file; 139
carry a non-empty `diagnostics.txt`, i.e. expect failures; the remainder are
mixed/overlapping accounting because a case can have neither file content).

### Layout

```text
cases/<name>/
├─ main.subl | main.subs     the program (exactly one)
├─ .settings                optional: project mode (mounts, profile, budgets)
├─ stdin.txt                optional: bytes fed to node's stdin
├─ expect/stdout.txt        expected stdout (exact, trailing newlines trimmed on both sides)
└─ expect/diagnostics.txt   expected error codes, one per line, in emission order
                            (empty file = must compile and run cleanly)
```

### Runner semantics (`crates/subl-backend-js/tests/conformance.rs`)

1. Enumerate `cases/*` sorted; run with up to 8 worker threads
   (`available_parallelism().clamp(1, 8)`), one case per worker at a time.
2. Compile: if `.settings` exists → `compile_project(case)`; else
   `compile_file(main.subl)` or `compile_file(main.subs)`. A compilation
   *error* return (I/O, panic) fails the case; diagnostics do not.
3. Compare the ordered list of `Severity::Error` codes with
   `expect/diagnostics.txt` exactly (warnings are ignored, order matters).
4. If any error was expected → the case ends here; the backend is not run.
5. Otherwise emit to `cases/<name>/out/` and run `node out/main.mjs` with
   `out/` as cwd, feeding `stdin.txt` if present.
6. Node must exit 0; stdout must equal `expect/stdout.txt` after trimming
   trailing whitespace on both sides (so a missing final newline is OK).
7. Progress lines `[conformance] N/M done <case>` are printed to stderr.

Practical notes: `out/` is generated and git-ignored; a failing case reports
the first mismatch (diagnostics list, node exit, or stdout diff). Because the
suite is parallel and each case spawns node, wall time depends heavily on
the machine (historical full runs are in the many-minutes range, and
`scripts/run-conformance.sh` defaults to a 7200 s timeout, logging to
`logs/conformance-<stamp>.log`).

### Adding a case

1. Create `cases/<kebab-name>/main.subl` (or `main.subs`).
2. Add `.settings` only if you need the stdlib or the kernel profile:
   `mount stdlib ../../../../stdlib` (relative to the case dir!) and/or
   `profile kernel`.
3. Add `expect/stdout.txt` (exactly what node prints) for a passing case,
   or `expect/diagnostics.txt` with the exact error codes (in order) for a
   failing one.
4. Add `stdin.txt` if the program reads input.
5. Run just the suite: `cargo test -p subl-backend-js --test conformance --
   --nocapture` (filter by name with `-- <substring>` is *not* supported by
   the runner itself since it enumerates all cases; run the whole suite or
   temporarily move other cases).

Naming conventions observed in the suite: positive cases are plain names
(`hello`, `generic-identity`, `io-sequence`); negative cases end in
`-fail` (`companion-derive-fail`, `flow-narrowing-fail`); feature families
share a prefix (`io-*`, `contract-*`, `companion-*`, `generic-*`,
`extension-*`, `destructure-*`, `forall-*`, `hkt-*`, `lambda-*`, `local-*`).

### What the suite pins (families)

| Family | Examples | Pins |
|---|---|---|
| Baseline | `hello`, `multiple-functions`, `modules` | pipeline end-to-end |
| Generics | `generic-identity`, `generic-struct`, `generic-infer-union[-fail]`, `generic-lambda[-mismatch|-rank2|-uninferred]` | inference + limits |
| Unions/ADTs | `bool-surface`, `generic-union[-nonexhaustive]`, `match-container-length[-fail]` | constructors, exhaustiveness |
| Traits/witnesses | `generic-trait-type[-fail]`, `parent-trait-mapping[-fail]`, `extension-ambiguous`, `stdlib-traits-v1` | structural satisfaction |
| Contracts | `contract-*`, `companion-*`, `extension-pre-post`, `local-function-contract*` | pre/post, companions, `$`/`$n` |
| Proofs | `assert-therefore`, `iff-proof`, `lem`, `induction-*`, `custom-prop-*` | prover surface |
| IO | `io-*` (40+ cases: streams, TCP/TLS, parallel, timeouts, cancellation) | runtime + cancellation |
| Restrictions | `forall-*`, `hkt-*`, `rankn-mismatch` | known-unsupported errors |
| Termination | `mutual-recursion[-nat]`, `mutual-fuel-termination`, `local-function-loop-fail` | structural checker |
| Modules/mounts | `modules`, `module-types`, `kernel-profile-*` | project loader + profiles |

## 10.3 Rust tests in the workspace

21 integration test files plus unit tests (`#[cfg(test)]` modules inside the
crates):

| File | Lines | Covers |
|---|---|---|
| `crates/subl-ir/tests/roundtrip.rs` | 102 | `.sir` serialise→deserialise and determinism; CST pprint roundtrip |
| `crates/subl-frontend/tests/lexer.rs` | 56 | token kinds, unterminated string/comment |
| `crates/subl-frontend/tests/pprint.rs` | 24 | lossless source reconstruction |
| `crates/subl-frontend/tests/parser_recovery.rs` | 93 | recovery nodes and non-cascading diagnostics |
| `crates/subl-frontend/tests/proof_bridge.rs` | 332 | companion bridges, `$`/`$n`, predicate reflection |
| `crates/subl-frontend/tests/p123_features.rs` | 280 | generics/unions/contract features |
| `crates/subl-frontend/tests/prover_purity.rs` | 165 | Prover facade is pure; caches cannot change results |
| `crates/subl-frontend/tests/engine_chain.rs` | 75 | engine passing order (forward → backward → resolution) |
| `crates/subl-frontend/tests/equality_demodulation.rs` | 41 | ground equality rewriting |
| `crates/subl-frontend/tests/equality_demodulation_modes.rs` | 50 | rewrite modes |
| `crates/subl-frontend/tests/obligation_cache.rs` | 50 | obligation-level cache hits |
| `crates/subl-frontend/tests/trailing_lambda.rs` | 36 | Kotlin-style trailing lambda parsing/lowering |
| `crates/subl-frontend/tests/type_diagnostic_notes.rs` | 24 | notes attached to type errors |
| `crates/subl-backend-js/tests/e2e.rs` | 77 | emit + node on a small program |
| `crates/subl-backend-js/tests/conformance.rs` | 169 | the suite runner |
| `crates/subl-lsp/tests/protocol.rs` | 1405 | full JSON-RPC protocol behaviours |
| `crates/subl-lsp/tests/completion_hover.rs` | 260 | completion + hover |
| `crates/subl-lsp/tests/proof_context.rs` | 233 | `subl/proofState`, goal extraction |
| `crates/subl-lsp/tests/proof_bindings.rs` | 124 | proof bindings |
| `crates/subl-lsp/tests/proof_diagnostics.rs` | 46 | proof diagnostics |
| `crates/subl-lsp/tests/semantic_tokens_proof.rs` | 92 | semantic tokens in proofs |

Run subsets with `cargo test -p <crate> [--test <file>] [<filter>]`, e.g.
`cargo test -p subl-frontend --test prover_purity`.

## 10.4 Soundness gate

`tests/soundness/soundness-false-eq/` contains a program asserting a
patently false equality between an empty set and a singleton of itself,
both via `#inst` and via `#decide`:

```subl
@theorem
fun badInst(): Null<myEmpty() = mySingleton(myEmpty())> {
    #inst[myEmpty() = mySingleton(myEmpty())]
}
```

The gate is that the compiler **rejects** it (non-zero exit,
`E-CANNOT-PROVE`/`E-STRATEGY-FAIL` per the expect file). This exists because
a historical unsound fallback in `#inst` could prove it; the fallback was
removed. A compatibility escape hatch `SUBL_UNSOUND_INST_FALLBACK` is
reported in older snapshots; treat any such switch as forbidden in CI and
run the gate with a clean environment. Never “fix” the gate by adding the
axiom.

## 10.5 Examples and manual runs

`examples/` is currently empty at the top level in this checkout (example
programs historically lived there and in a subdirectory; they have since
moved). The runnable corpus today is the conformance suite plus the stdlib
and foundations projects. `scripts/run-examples.ps1` exists for a Windows
PowerShell workflow over an examples tree; `scripts/probe-stdlib.sh` is the
de-axiomed stdlib probe (it strips `axiom` postconditions from the six
container methods in a temp copy and re-checks each one, appending a verdict
row to a proof log).

Manual end-to-end smoke test:

```bash
cargo run -p subl-frontend -- check tests/conformance/cases/hello/main.subl
cargo run -p subl-frontend -- emit tests/conformance/cases/hello/main.subl -o /tmp/hello.sir
cargo run -p subl-backend-js -- build /tmp/hello.sir -o /tmp/hello-out
node /tmp/hello-out/main.mjs        # prints: hello
```

## 10.6 Audits as tests

These CLI commands behave as assertions in practice and are worth running on
every change that touches the stdlib or foundations:

```bash
subl-frontend axioms foundations       # count of top-level axioms (expect 75)
subl-frontend profiles foundations     # expect 0 violations, all modules kernel
subl-frontend diverges stdlib         # expect forever, whileIO
subl-frontend io-contracts stdlib     # IO-returning functions with postconditions
```

Remember the `axioms` blind spot (in-body axioms) when interpreting counts.

## 10.7 A practical test strategy

- Touching the parser: run `subl-frontend` tests + `parser_recovery`, then
  the conformance suite (every parse regression shows up as a code-list
  mismatch).
- Touching the prover: `prover_purity`, `engine_chain`, `proof_bridge`,
  plus the full conformance suite; bump `PROVER_VERSION`; check a negative
  arithmetic case still fails (no over-claiming).
- Touching lowering/type rules: `p123_features`, `type_diagnostic_notes`,
  conformance.
- Touching the backend/runtime: `e2e`, `io-*` conformance cases.
- Touching the LSP: `cargo test -p subl-lsp` (its protocol test is the
  largest single test file).
- Before release: `--fast` over the conformance suite to catch budget
  regressions, then a normal full run, then the soundness gate.
