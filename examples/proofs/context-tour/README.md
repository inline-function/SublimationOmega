# context-tour

A single program that exercises the language → prover bridge and most of the
prover v2 surface. It is intended as a smoke test: if a context feature or a
core prover strategy regresses, `check` fails with an `E-*` diagnostic.

## Covered

| Area | What this file uses |
|---|---|
| Natural facts | `var x: Nat = 0`; `x = 0`, `x : Nat` |
| Term identity | function parameter and local variable membership |
| Return value check | `fun good(): Nat<$ > 0> = 1`; a bad body is rejected |
| Declared contracts | pre `<...>`, post `Null<...>`, `$1`, named parameters |
| Call-site obligations | `pin(a)` requires `a > 0` |
| Postcondition facts | `pin(a)` returns `a + 1`; companion injection |
| Companion proposition | `seven(n)` gives `n = 7` and `seven(n) = 7` |
| Function-value companion | trailing lambda `xs.filter { $ != 0 }` membership bridge |
| Struct constraint | `struct Positive(n: Int)<n > 0>` construction |
| Trait member contract | `trait Pinned { fun pin(n): Nat<n ∈ pinned> }` |
| Branch context | `if (x == 0) { ... } else { ∴ ¬<x = 0> }` |
| Proof branches | `if [rr] { ... } else { ... }`, `when [pp ∨ qq] ...` |
| Propositional rules | `pp ∧ qq`, `pp ∨ qq`, `pp → pp` |
| `is` narrowing | `when(t) { is Leaf ... is Node ... }` |
| Definitional unfolding | `inc(2) = 3`, `double(3) = 6`, `treeSize(tree) = 3` |
| Theorem registration | `@theorem doublePositive` |
| Theorem reuse | `∵ ∀ p. ... ∴ p + p > 0` |
| Existential witness | `∴ ∃ k. (k : Nat) ∧ k + 1 = 2` |
| Strategies | `#simp`, `#ring`, `#linarith`, `#auto`, `#peano` |
| Linear arithmetic / Farkas | `aa <= bb`, `bb <= aa` ⊢ `aa = bb` |
| Five-step chain | `P(0) → Q(0) → R(0) → S(0) → T(0) → U(0)` |
| Quantifier instantiation | `∀ k. k >= 0` ⊢ `2 >= 0` |
| Subtyping | `x : Nat` ⊢ `x : Int` |
| Nat induction | `∀ k. 2 * k >= k` |
| ADT induction | `listLength(append(as, bs)) = ...` |

## Run

```powershell
# Default Auto scheduler
cargo run -q -p subl-frontend -- check examples/proofs/context-tour

# Each engine on its own
$env:SUBL_PROVER='forward';    cargo run -q -p subl-frontend -- check examples/proofs/context-tour
$env:SUBL_PROVER='backward';   cargo run -q -p subl-frontend -- check examples/proofs/context-tour
$env:SUBL_PROVER='resolution'; cargo run -q -p subl-frontend -- check examples/proofs/context-tour
Remove-Item Env:SUBL_PROVER
```

Expected program output (`expected.txt`):

```text
ok
4
3
1
7
```

## v3 strengthening

The v3 prover keeps the same three engines but strengthens the search:

- equalities from local bindings are applied to a fixed point, so
  `var c = f(a); ∴ c = a + 1` can use `f`'s definition;
- definitional rewriting is followed by arithmetic with the available facts,
  not just closed-term simplification;
- ground `TypeOf` units are synthesized, so forward chaining and resolution can
  instantiate `∀ x. (x : Nat) → ...` without an explicit `axiom 0 : Nat`;
- forward chaining no longer replays the whole closure whenever a unit appears;
- budgets are raised while the default `Auto` path keeps a quick first pass.

`crates/subl-frontend/tests/engine_chain.rs` checks a 40-link chain under
forward chaining, backward chaining, resolution and Auto.

## Known boundaries

These are not exercised as passing proofs because they are current limits:

- arbitrary expression type facts (`x + 1 : Nat`);
- definitional equality for block-body functions;
- source-level `#forward` / `#backward` / `#resolution` (use `SUBL_PROVER`);
- a dedicated scope diagnostic for `self` outside an extension;
- `ProofTask` / `Obligation` / proof cache (the bridge is still `Vec<Prop>` +
  `verify_goal`).