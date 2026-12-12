# Proof strategies — target surface

Status: **S0 registry landed; S1/S2 partial (`induction`/`blast`, `rw` directed equality rewriting with `@n` occurrence selection, `blast` = resolution/forward/backward fallback, `apply`→auto, `decide`→simp+auto, `omega`→linarith); S3 legacy names removed and migrated; S4 landed: per-module `profile kernel` enforcement, `foundations/` migrated to the kernel surface (162 `#auto` → `#decide`, 0 audit violations), `subl-frontend profiles` strategy audit, `subl-frontend axioms` axiom audit.** Dispatch lives in
`crates/subl-frontend/src/lower.rs` (`Strategy` statement lowering); the
registry in `crates/subl-frontend/src/strategy.rs` fixes the target surface,
tiers, kernel/default profile membership, budgets, and legacy markers.

Residual: outside the kernel profile `#decide` is `simp` + `verify_goal` so
application code keeps full search. Inside the kernel profile `#decide` is
**engine-isolated**: `simp` first, then bounded `#inst` (fuel 96), and never the
general prover. Every strategy statement also resets the 8s proof budget, so a
direct `simp`/`inst` call cannot inherit an expired deadline.

S4 acceptance is therefore **engine-level for `decide`**: the kernel profile
rejects `auto`/`blast` and its `decide` cannot fall back to general search.
The optional `SUBL_FACT_APPLY_V2` matcher (off by default) adds trailing-`∀`
instantiation and conjunct-premise discharge for non-implication goals; it is
an experimental convenience matcher, not part of the profile definition.

## Principles

1. **One intent per strategy.** A strategy name describes *what* is being
   proved, not *which engine* runs.
2. **Primitives are local and cheap.** They never run the general search.
3. **Search is opt-in and budgeted.** `auto`/`blast` are never used by the
   `kernel` profile (foundation modules).
4. **Every strategy has** a semantic description, a budget, an error code, a
   trace switch, and pass/fail conformance tests.
5. **No aliases** in the final surface; deprecated names are removed in S3.

## Target strategies

| Strategy | Tier | Intent | Relative to the old set |
|---|---|---|---|
| `#simp [lemmas]` | primitive | definitional unfolding + explicit rewrite lemmas; `only`, `←`, `unfold f` | narrowed: no implicit all-facts, no quantifier instantiation |
| `#rw [h]` | primitive | directed rewriting in the goal or a hypothesis; occurrence selection | **new** |
| `#ring` | decision | semiring equalities only | kept; inequalities rejected with a hint |
| `#linarith` | decision | linear ordered fields (Rat/Real) | kept; Nat/Int goes to `#omega` |
| `#omega` | decision | Nat/Int Presburger with subtraction and divisibility | **new** |
| `#decide` | decision | ground decidable goals; emits a computation trace | **new** |
| `#cases` | primitive | case split on a term/hypothesis/ADT; `with` blocks | generalized (old one only accepted `∀x.(x:T)→P`) |
| `#induction` | primitive | structural induction; `using P` for a declared schema; `with` blocks | merges `#peano` + `#induct` |
| `#inst` | search | focused, typed, budgeted instantiation of single-binder `∀`/`Iff`/`Implies` facts at goal terms (fuel/depth limits) | **new** |
| `#apply` | search | apply a fact/lemma to the goal, otherwise auto | keyword form `#apply[...]` |
| `#auto` | search | fixed-order best effort: intro/apply/simp/ring/omega/constructor/contradiction, **no induction** | narrowed |
| `#blast` | search | resolution/propositional search | merges `#forward`/`#backward`/`#resolution` |

Removed from the surface:

- `#peano` (currently an alias of `#auto`, `lower.rs:8653`)
- `#forward`, `#backward`, `#resolution` (engine selection leaked into source)

## Profiles

| Profile | Allowed | Use |
|---|---|---|
| `kernel` | `simp/rw/ring/linarith/omega/decide/cases/induction using` | foundation modules (`foundations/`) |
| `default` | kernel + `auto` + `blast` | application code, tests |

Foundation modules declare `profile = kernel` in their manifest. The audit
command rejects `auto`/`blast` in a kernel module.

A module's profile comes from the `.settings` file in its own directory:

```text
foundations/.settings        profile kernel
foundations/real/.settings   profile kernel   // optional; inherits from `foundations`
app/.settings                profile default  // optional; default is `default`
```

`profile kernel` applies to the declaring module and every nested module
(`m` and `m.*`), unless a nested module declares its own profile. Because
`foundations/` declares `kernel`, all of `foundations`, `foundations.real`,
`foundations.parity`, ... are kernel modules, so the whole foundation library
is checked against the kernel strategy surface.

Audit:

```text
subl-frontend profiles <project>
```

prints one `profile kernel|default <module>` line per module, then one line per
out-of-profile strategy use, and exits non-zero if there is any violation.
`#auto`/`#blast` in a kernel module are reported as violations before the
compiler even tries to prove anything.

## Migration phases

| Phase | Work | Acceptance |
|---|---|---|
| S0 | registry `StrategySpec { name, tier, profile, budget }`; spec tests | every entry has pass/fail/trace tests |
| S1 | new names as thin wrappers; old names warn | existing proofs unchanged, full regression green |
| S2 | behavior changes (`auto` drops induction; `cases` generalized; `induction` merges; `simp` lemma lists; `rw/apply/decide/omega`) | a pure-induction goal fails under `#auto` and succeeds under `#induction` |
| S3 | remove old names; migrate `stdlib` and `lasatong/Find the Gold` | full regression + no deprecation warnings |
| S4 | `kernel`/`default` enforcement; `subl-frontend axioms` audit | out-of-profile strategy is rejected with an error |

## Error codes

| Code | Meaning |
|---|---|
| `E-STRATEGY-UNKNOWN` | unknown strategy name |
| `E-STRATEGY-FAIL` | strategy could not prove the goal (per-strategy hint attached) |
| `E-STRATEGY-NOT-IN-PROFILE` | strategy not allowed in the module's profile (S4) |
| `E-STRATEGY-BUDGET` | budget exhausted (S4) |