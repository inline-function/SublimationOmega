# 5. The prover

Sources: `crates/subl-frontend/src/prove.rs` (~5,147 lines, v1 core and
decision procedures), `prove2.rs` (~12,796 lines, v2 scheduler, clausifier,
typed unifier, compatibility layer), `prove2/engines.rs` (~1,704 lines, the
three engines), `prover/{mod,config,context,cache,fact_index,outcome}.rs`
(~1,500 lines, the pure facade, configuration, context, caches), and
`strategy.rs` (240 lines, the strategy registry).

## 5.1 Two layers, one entry point

```text
lowering ──► prove::prove_with_types ──► (SUBL_PROVER=legacy? prove.rs core : prove2)
                                              │
                                              └─► prove2::prove_with_types
                                                   └─► Prover::prove(ProofTask)   [prover/mod.rs]
                                                        ├─ session cache lookup
                                                        ├─ ProofCtx::new(config, task)
                                                        └─ prove_in_ctx(ctx, task)
                                                             └─ prove_with_strategy → scheduler
                                                                  ├─ theory fast paths  (prove_theory)
                                                                  ├─ forward engine     (engines.rs)
                                                                  ├─ backward engine    (engines.rs)
                                                                  └─ resolution engine  (engines.rs)
```

Key public entry points (`prove2.rs`):

| Function | Strategy | Used by |
|---|---|---|
| `prove_with_types(types, facts, goal, self, nat_ty)` | Auto | normal lowering path |
| `prove_with_strategy(strategy, types, …)` | explicit | strategy dispatch, tests |
| `prove(facts, goal, self, nat_ty)` | Auto | compatibility (no type table) |
| `prove_forward_only` / `prove_backward_only` / `prove_resolution_only` | single engine | `SUBL_PROVER=forward|backward|resolution` |
| `prove_task(&Prover, &ProofTask)` / `Prover::prove` | task’s strategy | the pure facade |
| `prove_by_universal_instantiation(fact, premises, conclusion)` | special | `#inst` implementation |
| `prove_by_explicit_application(facts, goal)` | special | `#apply` implementation |

`Strategy` is `{Auto, Forward, Backward, Resolution}`. `SUBL_PROVER` selects
an engine *without* touching source code: `forward`, `backward`,
`resolution` map to the single-engine entry points; `legacy` runs the old
`prove.rs` core (`legacy_prove_with_types`); anything else (or unset) runs
Auto. This is a debugging switch, not a language feature.

The facade’s contract (`prover/mod.rs` doc comment, enforced by
`prover_purity.rs` tests): inputs are `ProofTask` (facts, goal, types,
δ-rules, Nat type id, Nat-returning names, `$` term, strategy); output is
`Outcome` (`Status::{Proved, Exhausted, BudgetExceeded}`, optional Farkas
certificate, per-engine traces, stats, failure info). `Prover::prove(&self)`
reads no process-wide mutable state; its caches are memoisation only and
deleting them cannot change a result.

## 5.2 Pre-search normalisation (what the prover “sees”)

Before any engine runs, the scheduler rewrites the goal and facts:

- **NNF**: `Not`, `Implies`, `Iff` are pushed inward to negation-normal form
  (`¬∀` → `∃¬`, `¬(P → Q)` → `P ∧ ¬Q`, …).
- **Skolemisation** of existential premises / universal conclusions where
  refutation requires it; fresh symbols are generated per run.
- **CNF clausification**: facts and the negated goal become clauses
  (`clausify_fact`, `Clause { lits, source: ClauseSource }`,
  `Literal` = prop or negated prop). Resolution and parts of forward
  chaining use the clause set; backward chaining works on the structured
  rules directly (`BackwardRule` collected from implications and
  consequents, renamed apart per use).
- **Ground type facts** for literals occurring in the task (§5.4).
- **Typed unification** (`unify_prop`): syntactic matching of props with
  type-indexed variables (fresh renaming per rule instantiation), respecting `TypeOf` domain hypotheses.
- **Relevance filtering**: facts whose predicate head shares nothing with
  the goal’s head set are dropped for the resolution engine
  (`SUBL_NO_RELEVANCE` disables). Forward/backward get the full fact set
  because the Horn bridge needs intermediate heads.
- **δ-rule registration**: non-opaque `fun` definitions become rewrite
  rules `name(params) → body` (bounded by `rewrite_steps` = 128 and
  `rewrite_size` = 512 by default).

## 5.3 The three engines

All three live in `prove2/engines.rs` and share the clause form, the typed
unifier and the `Limits` struct; **none of them delegates to another
engine**. `EngineReport { proved, inferences, steps }` makes each engine’s
work observable.

### 5.3.1 Forward chaining (`forward_engine`)

Forward closure of the fact clauses: **unit propagation** (a unit clause
forces its literal into the set) followed by **hyperresolution** (all
premises of a rule satisfied → add conclusion), then a goal-side refutation
check (does the closure contain the negation of the goal / a
contradiction?). Saturates the facts; best when the fact set is small and
the goal is a consequence (typical of lemmas already phrased as implications).
`Limits::forward()`: 512 steps, 512 clauses, depth 16; the scheduler’s cheap
pass uses `auto_forward()`: 96 steps, 128 clauses, depth 12.

### 5.3.2 Backward chaining (`backward_engine`)

Goal-directed SLD-style search over the definite (Horn) clause subset of the
facts: from the goal, pick rules whose consequent unifies with it, recurse
on premises, **backtrack** on failure, with **cycle detection**, a
**memoised success set**, and depth/step limits. This is the “Prolog of
lemmas”: best for chains like `goal ← lemma2 ← lemma1 ← axiom`.
`BackwardState` holds the renamed structured rules; `prove_atomic_core` is
the recursive core. `Limits::backward()`: 512 steps, 512 clauses, depth 64;
scheduler pass `auto_backward()`: 256/256/12.

### 5.3.3 Resolution (`resolution_engine`)

Refutation by **set-of-support binary resolution with factoring** over the
negated goal (`resolve`, `factor`, `rename_clause`): the goal’s negation is
the initial set of support; each resolution step combines a support clause
with a fact clause (or two support clauses), factoring merges duplicate
literals. A derived empty clause = proved. Completeness for first-order
logic comes at the price of search: `Limits::resolution()` is deliberately
small (64 steps, 1024 clauses, depth 16) and the scheduler runs it last.

### Engine comparison

| | Forward | Backward | Resolution |
|---|---|---|---|
| Direction | facts → closure | goal → premises | refutation |
| Strength | many facts, simple goal | long implication chains | non-Horn, disjunctions |
| Cost shape | saturation | backtracking search | clause explosion |
| Default limits | 512/512/16 | 512/512/64 | 64/1024/16 |
| Auto pass | `auto_forward` 96/128/12 | `auto_backward` 256/256/12 | full `resolution()` |

## 5.4 The `Auto` scheduler

`Strategy::Auto` (the default) runs, in order, stopping at the first success:

1. **Theory fast paths** (`prove_theory`, `prove_side`, plus `prove.rs`
   decision procedures invoked by the scheduler): direct fact match,
   reflexivity, `True`, ground type facts, definitional rewriting,
   arithmetic (`arithmetic_prove`), Bool reflection, and the special
   provers below. Cheap, complete-for-their-fragment checks come first.
2. **Forward pass** with `auto_forward` limits.
3. **Backward pass** with `auto_backward` limits.
4. **Resolution** with `resolution()` limits.

If all fail, the outcome is `Exhausted` (or `BudgetExceeded` when the
deadline/step budget ran out first) with a `FailureInfo { strategy, facts,
goal, reason }`. In `#apply`, the fallback is exactly this Auto path; in
kernel profile `#decide` is engine-isolated (`simp` ∥ bounded `inst(96)`)
and does **not** fall back to Auto. `SUBL_NO_CHAIN=1` disables the chaining
passes.

## 5.5 Rule inventory (what each component can prove)

Compiled from the code’s major `match` arms and function names; each entry
names the owning function.

### Core logical rules (`prove2.rs` structural layer)

| Rule | Notes |
|---|---|
| Assumption / direct fact match | goal occurs literally in facts (modulo span & α) |
| `True` goal | immediate |
| `False` fact | ex falso |
| Conjunction | goal `P ∧ Q` → prove both; fact `P ∧ Q` → split |
| Disjunction | goal `P ∨ Q` → either side; fact → case split (depth-capped `OR_ELIM_DEPTH`) |
| Implication | goal `P → Q` → assume `P`, prove `Q`; fact → modus ponens when `P` known |
| Iff | both directions as definition facts |
| Negation | `¬P` goal → assume `P`, derive `False`; `¬P` fact used in refutation |
| Universal | goal `∀x.(x:T) → P` → fresh `x`, assume domain and body; fact → instantiate by unification |
| Existential | goal `∃x.(x:T) ∧ P` → witness search over context terms of type `T`; fact → Skolem/fresh witness |
| Prop schemas | `∀@P` / `∃@P`: instantiate with the current goal (LEM `P ∨ ¬P` especially) |
| Equality | reflexivity, symmetry, transitivity, congruence on `Rel Eq`, ground term rewriting/demodulation (`SUBL_DS_TRACE`) |
| Type facts | `TypeOf` propagation (`type_prove`), signature instantiation `∀x. (x:T) → (f(x) : T)`, Nat non-negativity |
| δ-unfolding | definitional rewrite of non-opaque functions |

### Theory rules (`prove.rs` + `prove2.rs`)

| Rule / procedure | Function(s) | Fragment |
|---|---|---|
| Linear arithmetic with Farkas certificates | `prove_linear`, `farkas_certificates`, Fourier–Motzkin style elimination | linear `Rel` over `Nat/Int/Rat`; integer contradictions (divisibility/gcd), bounded enumeration, disjunctive case certificates; certificate stored in `Proofs.certificates` |
| `ring` | `ring_prove` | semiring identities (`+`, `*`) |
| `simp` | `simp_prove` | definitional unfolding + rewriting to normal form |
| `linarith` | scheduler’s arithmetic entry | ordered-field linear arithmetic (Rat/Real-like) |
| `omega` | Presburger path | `Nat`/`Int` linear + div/mod |
| `decide` | `decide` dispatch (kernel-isolated variant: `simp` ∥ `inst(96)`) | concrete/decidable goals |
| Nat induction | `prove_by_induction` | `∀ n. (n : Nat) → P(n)` → base + step |
| ADT structural induction | `prove_by_adt_induction`, `cases_prove` | constructors of a union; induction hypothesis for recursive constructors |
| Case analysis | `cases_prove` | constructor/Bool enumeration of a quantified goal |
| Witness search | existential goal path | bounded search of context terms |
| Companion bridge | companion facts + `Companion → post` implications | modus ponens from `f<args>` |
| Predicate bridge | Bool function ↔ `= True` reflection | `p(args) = True` ⇄ `p<args>` |
| LEM schema | `∀@P. P ∨ ¬P` | classical reasoning for any goal `G` |
| Separation / induction schemas | schema instantiation | foundations-specific |

The `#inst` implementation is `prove_by_universal_instantiation(fact,
premises, conclusion)`: unify the goal with the fact’s conclusion, then prove
every premise in context. `#apply` = `prove_by_explicit_application(facts,
goal)` with the Auto fallback described above.

## 5.6 Budgets

Two ceilings per obligation/strategy statement:

- **wall clock** (`budget_ms`) — checked at engine loop heads via
  `Limits::deadline` (`Limits::expired`), so nested states cannot escape it;
- **steps** (`budget_steps`) — inference counter, also per obligation.

Defaults: **8,000 ms / 200,000 steps**. Priority chain (highest first):

```text
1. CLI        check --budget-ms N --steps N     (pins only the given fields)
2. environment SUBL_PROOF_BUDGET_MS / SUBL_PROOF_STEPS
3. project    .settings: `budget <ms>` / `steps <n>` (only fields not pinned by CLI)
4. defaults   8,000 ms / 200,000 steps
```

Modes: `--fast` → 100 ms / 5,000 steps and budget exhaustion becomes an
**error**; `--unlimited` → `u64::MAX/4` for both, no ceiling. `--fast`
conflicts with `--unlimited`; if both are somehow set, `unlimited` wins.
In `--fast` mode the budget is armed **once per function**
(`begin_function_budget`) rather than reset per call.

`SUBL_PROOF_BUDGET_MS=800` during development is the documented way to
iterate quickly; a proof that only passes with a large budget is still a
proof, but a proof that only passes with a *small* budget is a red flag
(usually luck in search order).

## 5.7 Caching (three layers, all sound memoisation)

From `prover/cache.rs`:

1. **Call-scoped memo** in `ProofCtx` (`SharedMemo`) — within one obligation.
2. **Session cache** `ProofCache` held by one `Prover` instance.
3. **Persistent cache** `PersistentCache` in `target/.subl-proof-cache`
   (override the directory with `SUBL_PROOF_CACHE_DIR`; disable with
   `SUBL_NO_PROOF_CACHE=1`).

Persistent file format:

```text
subl-proof-cache v2
<hash:016x> <0|1>
…
```

Entries combine a namespace with the entry key. The namespace includes
`PROVER_VERSION` (currently **9** — bump it whenever a change can alter
which goals are proved) and a context fingerprint (for lowering: the source
digest and the `TypeTable` schema fingerprint). Consequences:

- Any source edit in the unit invalidates its entries (the key contains the
  source hash) — this is why touching a comment can make a check slower.
- A semantic change to the prover without bumping `PROVER_VERSION` risks
  stale entries: **always bump it** with prover changes.
- Unparseable lines (old formats, the header) are ignored, never
  misinterpreted.
- The cache stores only successes and complete keys, so removing it can
  only cost time, never change an answer. Tests in
  `crates/subl-frontend/tests/obligation_cache.rs` pin hits; if that test
  fails, treat it as a real cache-key regression (a historical snapshot
  recorded such a failure at one point — verify on your checkout).

The obligation-level cache (`obligations.rs`) is a fourth, in-process layer
keyed by obligation kind + goal + fact-context fingerprint; its
`invalidate_span` hook is not yet consumed by the LSP (§9).

## 5.8 Environment variables (complete catalogue from `crates/`)

### Budgets, modes, caches

| Variable | Effect |
|---|---|
| `SUBL_PROOF_BUDGET_MS` | per-obligation wall-clock budget (ms) |
| `SUBL_PROOF_STEPS` | per-obligation step budget |
| `SUBL_PROGRESS` | enable `[progress]` events (any value) |
| `SUBL_PROOF_CACHE_DIR` | persistent proof-cache directory |
| `SUBL_NO_PROOF_CACHE` | disable persistent cache (any value) |
| `SUBL_TIMING` | print `timing load/parse/lower/total` on stderr |

### Prover selection and search switches

| Variable | Effect |
|---|---|
| `SUBL_PROVER` | `forward` \| `backward` \| `resolution` \| `legacy` (engine selection) |
| `SUBL_FACT_APPLY_V2` | enable the experimental V2 fact applicator (adds a fallback pass after the historical matcher failed; sound) |
| `SUBL_NO_CHAIN` | skip the chaining passes |
| `SUBL_NO_RELEVANCE` | disable relevance filtering |
| `SUBL_NO_INTERLEAVED` | disable interleaved ∀ retries |
| `SUBL_NO_FORALL_UNIFY` | disable ∀-unification path |
| `SUBL_NO_INJECT` | disable fact injection |
| `SUBL_NO_CTOR_GOAL` | disable constructor-guess goal handling |
| `SUBL_NO_POST_EXFALSO` | disable ex falso from postcondition context |
| `SUBL_KERNEL_DECIDE_STRICT` | force strict `#decide` isolation |

### Trace flags (output only; defaults off, so they can never change a proof)

`SUBL_STRATEGY_TRACE`, `SUBL_PROOF_TRACE`, `SUBL_THEORY_TRACE`,
`SUBL_INST_TRACE`, `SUBL_INST_EQ_TRACE`, `SUBL_FI_TRACE`,
`SUBL_FI_RETRY`, `SUBL_V2_TRACE`, `SUBL_POINT_TRACE`, `SUBL_MFI_TRACE`,
`SUBL_DS_TRACE`, `SUBL_VERIFY_TRACE`, plus the additional trace names
present in the sources: `SUBL_ANGLE_TRACE`, `SUBL_CAND_TRACE`,
`SUBL_CASES_TRACE`, `SUBL_CHAIN_TRACE`, `SUBL_DEFSET_TRACE`,
`SUBL_DEF_GOAL_TRACE`, `SUBL_DEF_TERM_TRACE`, `SUBL_DEF_TRACE`,
`SUBL_EXISTS_TRACE`, `SUBL_FMP_TRACE`, `SUBL_INDUCT_TRACE`,
`SUBL_LEMMA_TRACE`, `SUBL_OBL_TRACE`, `SUBL_POST_TRACE`,
`SUBL_PREMISE_IF_TRACE`, `SUBL_PUB_TRACE`, `SUBL_RULE_TRACE`,
`SUBL_SIDE_TRACE`, `SUBL_WITNESS_TRACE`. The mapping from variable to
`TraceFlags` field is in `prover/config.rs::TraceFlags::from_env`.

## 5.9 Debugging a failed proof (practical ladder)

1. **Read the error.** `E-CANNOT-PROVE` = obligation survived; notes name the
   goal and often the function. `E-STRATEGY-FAIL` = a specific `#strat`
   failed; notes echo the prop.
2. **Dump the IR** (`--dump-ir`) and look at the facts around the failing
   function: facts are printed per function in the dump. Missing fact? Then
   the problem is upstream (a call that should have added a companion, a
   branch that lost a fact via `W-NO-COMMON-PROP`).
3. **Re-run with traces**: `SUBL_STRATEGY_TRACE=1` (which strategy ran),
   `SUBL_CHAIN_TRACE=1` (engine passes), `SUBL_INST_TRACE=1` (every `#inst`
   attempt + match), `SUBL_PROOF_TRACE=1` (rule firings). Trace output is
   stderr and does not affect results.
4. **Isolate the engine**: `SUBL_PROVER=forward|backward|resolution` tells
   you which engine can and cannot prove it (do not leave this set for real
   checks).
5. **Shrink the budget**: `SUBL_PROOF_BUDGET_MS=800` distinguishes “slow
   search” (fails fast) from “no rule” (fails regardless).
6. **Check the shape**: quantified goal with trailing `∀`? nonlinear term?
   induction needed? Those are the known cliffs (`11-…` §2).
7. **Prove it manually**: add intermediate `∴` statements or `#inst[...]`
   hints until it passes; each successful hint is a fact that reveals what
   the prover already knows.

## 5.10 Purity and determinism rules for prover changes

- Engines must not mutate global state. The legacy `thread_local!` session in
  `prove2.rs` (defs, budget, Nat-returning, memo) is a compatibility shim;
  new code should use `ProofCtx` explicitly.
- Any change that can alter provability requires `PROVER_VERSION += 1`
  (`prover/cache.rs`).
- Trace flags are output-only; a trace must never change an answer (test
  `prover_purity.rs` enforces the facade contract).
- New engines/rules need conformance cases: one positive, one negative
  (the suite’s error-code match will catch over-claiming).
- Benchmark regressions matter: fact matching is linear in the fact set with
  interleaved ∀ retries; `fact_index.rs` exists to index by predicate head.
  The trailing-∀ matcher is known to be expensive (a ~5× slowdown was
  measured at some point in the project’s history, which is why the
  `ENABLE_TRAILING_FORALL` path is off) — see `11-…` §2 before re-enabling
  anything like it.
