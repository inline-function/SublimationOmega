# 11. Decisions and known limitations

This chapter records (a) the design decisions that shape the codebase,
reconstructed from code comments, module docs, `foundations/README.md`, and
`RESEARCH.md` as of this checkout; (b) known limitations, each tied to
observable behaviour; and (c) honest gaps between documentation snapshots.
Decision IDs of the form **D-xxx** appear in code comments (e.g. “SINGLE-EXPR
D-S10” in `parser.rs`); they were assigned by the project over its history.
If a decision below disagrees with a newer code comment, trust the code.

## 11.1 Design decisions

| ID / area | Decision | Consequence you will trip over |
|---|---|---|
| D-001 purity | Pure + total + immutable; effects only inside `IO[T]`; non-terminating loops only via `@diverges` in the IO layer | pure function cannot call `forever` (`E-DIVERGES-CALLED-FROM-PURE`) |
| D-002 guarantees | Preconditions are caller obligations; postconditions are callee obligations; both checked by one prover | contract failures are compile errors, including for `theorem`-shaped code |
| D-003 diagnostics | Diagnostics are codes in a flat list, rendered deterministically; conformance pins ordered `E-*` codes only | renaming a code breaks the suite; warnings never fail a build |
| D-009–D-012 traits | Traits are structural + lexical-scope witnesses; no `impl`, no global registry, no default members | trait satisfaction depends on which module’s extensions are visible |
| D-015 / witness dictionaries | Trait values carry a `__dict`; sub-trait dictionaries forward to parents | `is Trait` is a runtime dictionary check |
| D-018/D-019 IR | Frontend and backend share one self-describing `.sir`; schema fingerprint gates compatibility | old `.sir` files are refused after schema changes, on purpose |
| D-020/.settings | Projects are directory trees; `.settings` lines are `mount`, `profile kernel`, `budget`, `steps` | trust is by mount *name* (`stdlib`), no config file format beyond that |
| Budgets | Default 8,000 ms / 200,000 steps per obligation; CLI > env > `.settings` > default | “works locally, times out in CI” is usually an env var difference |
| Prover versioning | `PROVER_VERSION` in `prover/cache.rs` (currently 9) is bumped whenever provability can change | forgetting the bump can replay stale successes from `target/.subl-proof-cache` |
| Kernel profile | Foundations modules get `profile kernel`: no `auto`/`blast`, `#decide` isolated | proofs there must be explicit, tactic-by-tactic |
| SINGLE-EXPR D-S10/S11 | Union types in type position; receiver function types `T.(A) => B` | `A \| B` is a normalised union type; dots after a paren group mean receiver syntax in that context |
| Numerics | `/` defaults to exact `Rat`; `Nat`/`Int` expected contexts use integer division | `3 / 2` is `3/2`; `var x: Int = 3 / 2` truncates by typing |
| Rank polymorphism | No rank-N, no HKT at the surface (parser rejects once per file) | write prenex generics; spell fmap/map by hand or via dict traits |
| @root trust | Only the subtree mounted as `stdlib` may declare `@root` | `check stdlib` alone fails by design |
| No proof terms | Proofs produce outcomes (+ Farkas certificates), never checkable proof objects | trust rests on the prover + the Lean calculus formalisation, not on certificates |

## 11.2 Known limitations (behaviour you can reproduce)

### Prover limits

- **Trailing-`∀` facts are not matched.** `ENABLE_TRAILING_FORALL = false`
  (`prove2.rs:10894`); a fact whose conclusion still has a universal
  quantifier after the matched prefix will not be consumed by generic search
  (this is why set-library lemmas like subset transitivity were hard to
  discharge automatically).
- **Nonlinear arithmetic** (`n * n`, variable×variable) is outside the
  linear/Farkas fragment; such goals fail with `E-CANNOT-PROVE`.
- **Automatic induction is narrow.** Nat induction (`prove_by_induction`) and
  ADT structural induction (`prove_by_adt_induction`) exist, but they only
  recognise the specific goal shapes (quantified Nat/ADT statement). They do
  not invent auxiliary accumulator lemmas, strengthen hypotheses, or do
  induction on arbitrary recursive functions.
- **No proof terms.** See §11.1; results are boolean outcomes.
- **Search is linear in fact count** for fact matching, with interleaved
  retries; large fact contexts are the main performance cliff. Budgets and
  relevance filtering are mitigations, not cures.

### Language limits

- **No rank-N, no HKT** (`E-RANK-N-UNSUPPORTED`, `E-HKT-UNSUPPORTED`,
  reported once per file — a second offence in the same file adds no new
  diagnostic).
- **No operator overloading for values**; custom infix symbols are prop-only.
- **Quantifier domain syntax is fixed**: `∀ x. (x : T) → P` (not
  `∀ x : T. P`).
- **`var … <-` cannot destructure** (`E-DESTRUCTURE-BIND`).
- **Destructured lambda parameters cannot carry type annotations**
  (`E-DESTRUCTURE-TYPE`); `var` destructuring can.
- **Strange but true**: `Null<p<args> = False>` does not mean what it looks
  like; write `p(args) = False`.

### Library limits

- **10 unproven postconditions** in stdlib `List` extensions (`map`, `append`,
  `take`, `drop`) are in-body `axiom`s, and `first`/`last`/`get` have no
  contracts. The `axioms` CLI does not count in-body axioms, so audits show
  2 for stdlib unless you read the file headers.
- **foundations/** is large (4,442 lines) and not verified in one end-to-end
  run in any single documented pass; `foundations/README.md` itself lists
  which modules are verified vs outstanding, including recursor uniqueness
  being blocked by prover limits (kept as honest Skolemised axioms).
- **Examples**: the checked-in top-level `examples/` currently has no
  runnable programs in this checkout, so the conformance suite carries the
  end-to-end weight (`10-testing.md` §10.5).

### Backend/runtime limits

- `--sourcemap` is a no-op (accepted, discarded).
- `strLength` counts UTF-16 code units.
- Tail-call optimisation only covers pure functions whose every recursive
  call is in tail position; `IO` recursion and mutual tail recursion are not
  loop-converted.
- An uncaught IO failure (e.g. calling an `@opaque` stub) crashes node with a
  stack trace — there is no top-level recovery at the generated entry point.

### LSP limits

- Whole-unit lowering on change (no obligation-span invalidation yet).
- Stale completion snippets: `forward[...]`, `backward[...]`, `resolution[...]`,
  `peano[...]` still offered (`handlers/navigation.rs` `SNIPPETS`); they are
  rejected with `E-STRATEGY-UNKNOWN` if inserted.

## 11.3 Historical snapshots you should not over-trust

Older project notes (in `RESEARCH.md` and elsewhere) recorded a period when:

- the LSP crate did not compile (frontend interface drift around
  `lower(...)`, `Ast::defs/set_defs`, `FunAst::is_diverges`,
  `StmtAst::Strategy::occurrence`, new prop variants) — the drift points are
  listed in `09-lsp.md` §9.12 so you can recognise a recurrence;
- `cargo fmt --check` was dirty and `obligation_cache` had a failing test
  (the test now disables the persistent cache to isolate the in-memory
  obligation graph, see `crates/subl-frontend/tests/obligation_cache.rs`);
- published case counts lagged the tree (readmes said 341 conformance cases
  at times; the tree currently has 384 — always count, don’t quote).

Rule of thumb: line counts, case counts, and “verified/unverified” module
lists in any note (including these docs) decay. Re-run:
`ls tests/conformance/cases | wc -l`, `cargo test --workspace`,
`subl-frontend axioms foundations`, `subl-frontend profiles foundations`.

## 11.4 Working-tree reality (this checkout)

The tree you are reading has extensive uncommitted changes (renames into an
archive area, modified LSP sources, new tests, untracked docs/wiki trees,
and `README.md`/`RESEARCH.md` deleted from the worktree in favour of split
readmes). Nothing here depends on that state, but do commit before
undertaking large refactors: `lower.rs` and `prove2.rs` are single points of
failure, and the project lost work that way before.

## 11.5 Maintenance guidance distilled

1. **Codes are API.** Add new codes in the existing families; never reuse a
   code for a different meaning; update `expect/diagnostics.txt` deliberately.
2. **Bump `PROVER_VERSION`** for any provability-changing edit.
3. **Generics discipline**: prenex only; if a design needs rank-N/HKT, it
   needs a decision record first.
4. **Trust boundaries**: only `stdlib` mounts get `@root`; only kernel
   modules are held to the no-search discipline. Keep both boundaries sharp.
5. **Perf**: fact matching is the cliff. Index, don’t scan; budget matches,
   not just proofs.
6. **Docs drift**: numbers in these files were measured at write time and
   will decay; the counters and commands in §11.3 are the source of truth.
