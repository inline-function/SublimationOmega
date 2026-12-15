# 3. The proof system — language level

The prover’s engine internals are `05-prover.md`. This chapter is the
*language-level* contract: what a prop is, what `$` means, how companions and
proof chains work, and how proof statements (`∴`, `∵`, `#strat`, witness
statements, `obtain`) behave during lowering. All semantics here are
implemented in `crates/subl-frontend/src/lower.rs` (the `Lowerer` struct,
`self.facts: Vec<Prop>`) interacting with `prove2.rs`.

## 3.1 The mental model (read `foundations/README.md` §1 too)

1. **Typing is not enough.** Every precondition at a call site, every
   postcondition at a definition, every `@theorem` conclusion, every `∴ P`,
   and every `#strategy[P]` statement generates a *proof obligation*. The
   function is only accepted when every obligation is closed (`E-CANNOT-PROVE`
   or `E-STRATEGY-FAIL` otherwise — a compile error, not a warning).
2. **The prover knows only its facts.** The context is a list of `Prop`s.
   There is no background world-model: if a statement is not in `facts`, it
   is invisible until something adds it (a precondition, a lemma call’s
   postcondition, an `axiom`, a successful `∴`, a branch assumption, a
   natural fact — §3.3).
3. **Facts match literally.** `p<x, a>` and `p<a, x>` are different props;
   argument order and syntactic form matter (up to the prover’s
   normalisations: δ-unfolding of definitions, arithmetic normalisation,
   α-renaming of bound variables). `p(x, a) = True` and `p<x, a>` are the
   *same* prop after desugaring (below); `p(x, a) = False` is a different one.
4. **Definitions are computation.** A plain `fun f(…) = body` registers a
   δ-rule `f(params) → body` that the prover may unfold (bounded rewrite
   budget). `@opaque` functions and `@root` functions have no δ-rule — they
   are known only through axioms/contracts.

## 3.2 Propositions (`Prop` / `PropKind`, `subl-ir/src/proof.rs`)

IR props (`Prop { kind, span }`) — the surface forms of `02-…` §2.7 lower to:

| `PropKind` | Surface | Notes |
|---|---|---|
| `Atom(name)` | bare identifier prop | uninterpreted atom |
| `True` / `False` | `True`, `False`, `⊤`, `⊥` | |
| `Rel{op,lhs,rhs}` | `a = b`, `a ≠ b`, `a < b`, … | `RelOp::{Eq,Ne,Lt,Le,Gt,Ge}`; terms are structural `Term`s |
| `TypeOf{term,ty}` | `(x : T)` | |
| *(frontend-only)* `In`, `HasCode` | `x ∈ s`, `x : #T` | lowered away to `Custom`/`TypeOf` by container/code rules; `E-IN-UNSUPPORTED` if no lowering exists |
| `And` / `Or` | `P ∧ Q`, `P ∨ Q` | |
| `Implies` | `P → Q` | |
| `Iff` | `P ↔ Q` | definition facts are registered as ↔ intro/elim pairs |
| `Not` | `¬P` (canonical `¬<P>`) | |
| `Custom{name,args}` | `p(a, b)` as prop, `p<a, b>` Bool-sugar, infix `Op` | predicate application |
| `Companion{name,type_args,args}` | `f<args>` for contracted `f` | §3.5 |
| `Forall{name,ty,body}` | `∀ x. (x : T) → P` | typed universal |
| `Exists{name,ty,body}` | `∃ x. (x : T) ∧ P` | typed existential |
| `ForallProp{name,body}` | `∀@P. …` | prop schema (LEM/Separation/induction schemas) |
| `ExistsProp{name,body}` | `∃@P. …` | |

Terms (`Term`): literals (`Nat`, exact `Rat(i64,i64)`, `Str`, `Bool`,
`Null`), variables, `SelfValue` (the `$` term), `Add/Sub/Mul/Div`, `App`
(function-valued callee as a term — this is what makes higher-order props
representable), `Field`, `If`, `Lambda` (params are names; body one expr),
`Cmp`, `Match` (structural constructor/literal match with optional guard).
Props are *structural*: the prover never evaluates a term unless a rule
justifies it (δ-unfold, ring normalisation, `simplify`).

Quantifier domain discipline (enforced): typed quantifiers must introduce
the domain as a hypothesis — `∀ x. (x : T) → P`, `∃ x. (x : T) ∧ P`.
`∀ x : T. P` → `E-QUANTIFIER-TYPE`. `∃!` requires a body that the checker
can read as uniqueness → else `E-QUANTIFIER-UNIQUE`.

## 3.3 Facts: where they come from

`Lowerer.facts` is threaded through block lowering (saved/restored around
branches). Sources, in the order they typically appear in a function body:

1. **The function’s own precondition**, split into conjuncts
   (`flatten_post_and`): inside the body they are usable facts for free.
2. **Global/module axioms** visible from the current module
   (visibility: facts from module `M` are visible in `M` and its
   submodules/“downstream” modules per `fact_visible_to`; sibling subtrees
   do not pollute each other — this is what lets foundations keep ZFC facts
   out of unrelated files).
3. **Published `@theorem` conclusions** and lemma-shaped function calls:
   calling `g(…)` adds `g<args>` (companion) *and* the implication
   `g<args> → post[$ := g(args)]` (§3.5). To use the postcondition as a bare
   fact you commonly follow with `#inst[post]` (manual modus-ponens
   promotion — the single most common foundations idiom).
4. **`axiom P` statements** and successful **`∴ P`**.
5. **Branch assumptions**: `if[P]` then-branch gets `P`, else-branch `¬P`;
   `when[P]` arms get their arm prop; value-level `if`/`when` add
   condition facts/narrowings analogously (`x = e`, constructor tests).
6. **Natural facts** injected automatically (all in `lower.rs`):
   - `var x = e` → `x = e` and `x : T`;
   - single-expression functions → `∀ params. f(params) = body` (δ-rule +
     usable equation; registered via `prove2::register_def`);
   - struct construction injects the struct’s precondition instantiated at
     the arguments;
   - branch conditions and their negations (`x == h` from `if (x == h)`, …);
   - Nat-returning applications → `0 ≤ f(args)` (via the
     `NAT_RETURNING` registry, `config.rs` — “Nat-returning” is derived from
     the declared return type during lowering, sound by construction).
7. **Definition facts** from `def` aliases (intro/elim ↔ pairs) and
   `defset` characterisations (`x ∈ f(…) ↔ P[x]`).
8. **Predicate bridge** (§3.6): Bool functions’ `f(args) = True` equivalents.

Facts are *not* a global database: block lowering truncates `facts` back to
the saved mark after each branch and re-adds only the *common* props
(`common_props`: intersection of branch-exit facts minus pre-existing facts).
If the intersection is empty, the proof-if/when earns `W-NO-COMMON-PROP`
and nothing escapes — the usual symptom of branches that proved different
things.

## 3.4 Obligations

Every “must hold” point becomes an obligation (`obligations.rs`:
`ObligationKind::{Assert, Prove, Postcondition, Precondition, Strategy,
Theorem}`, each with goal text, span, dependencies, cached result):

- **Postcondition** (definition point): for each post conjunct, the body is
  lowered with preconditions as facts; the goal must be closed (by tactics
  in the body, by `∴`s, by the final value’s facts, or by the Auto prover
  as a last resort — see strategy dispatch in §3.7).
- **Precondition** (call point): calling `f(args)` where `f` has `<pre>`
  creates one obligation per conjunct with `$i := args[i]`, proved against
  the *caller’s* facts. Failure message family: `E-CANNOT-PROVE`.
- **Theorem**: `@theorem fun t(…): Null<P>` — goal `P` under `<pre>` facts.
- **Assert/Prove statements** (`∴ P`, `∵` forms): goal `P` now.
- **Strategy statements**: the named strategy must close the stated prop
  (which need not be the function’s postcondition — it is a standalone
  goal discharged in the current context).

`check_obligation` is the single funnel: consult the obligation cache
(key = kind + goal + fact-context fingerprint, §5 budgets/caching in
`05-…`), run the prover, record the node + dependency edges, emit progress
events. The obligation graph’s `invalidate_span` hook exists for a future
incremental LSP driver; today the LSP invalidates at whole-unit granularity
(`09-lsp.md` §5).

## 3.5 Companions and proof chains (the core mechanism)

For a function `f` with a postcondition, the prop **`f<args>`** (angle form,
`PropKind::Companion`) means: *“the result of `f(args)` satisfies every
postcondition of `f`”* (with type arguments recorded too). Lowering works
in chains:

```subl
fun seven(x: Int): Int<x = 7> { axiom x = 7; 7 }

fun main(): IO[Null] = do {
    var y = seven(n)      // facts gained: seven<n>  and  seven<n> → n = 7
    ∴ n = 7               // closed by composing the two (MP) — no tactics needed
    print(toStr(y))
}
```

(`companion-derive`, `companion-natural` cases.) Mechanically, at a call:

1. push the companion fact `f<args>`;
2. push `f<args> → post₁`, `f<args> → post₂`, … (one per post conjunct,
   `$ := App(f, args)`, `$i := args[i]`);
3. for lambda arguments passed directly to contracted parameters, also
   register the lambda’s own companion and compose
   (`container-filter-post` case: `filter`’s postconditions mention
   `keep<e>`, and the passed lambda’s companion discharges them).

Through fields and values: calling a method obtained via a field, or a
function stored in a variable, records the companion against the *field
path / variable* when a contract is known (`contract-through-field`,
`contract-through-parameter`, `field-access` cases); local functions keep
their contracts in a scope stack (`local_companions`, cleared per function).

Constraints on the free form: `f<args>` for a contracted `f` is the
companion — you cannot also read it as `f(args) = True` (that reading is
only for contract-free Bool predicates, §3.6). If `f` has no postcondition,
`f<args>` is still grammatical; lowering treats it as the Bool-sugar when
`f` returns `Bool` and is otherwise still recorded as a companion fact with
no bridge (harmless, occasionally useful as an opaque marker).

## 3.6 `$` / `$n`, the predicate bridge, and Bool reflection

### `$` and `$n`

Inside a postcondition, `$` is `Term::SelfValue` — the eventual return
value. Inside a precondition, `$1 … $n` are the parameters by position
(named parameters are equivalent and preferred for readability). At a call
site they are substituted with the actual argument terms. Function *types*
may carry the same contract, compared positionally (`contracts_compatible`).

Hard rules (all verified in lowering):

- `$0` → `E-PARAM-REF-INDEX`; `$k` beyond the parameter count →
  `E-PARAM-REF-ARITY`; a contract-param-ref whose arity does not match the
  function type it annotates → `E-PARAM-REF-ARITY` as well.
- `$n` in a function *body* (not in a contract prop) →
  `E-PARAM-REF-OUTSIDE-CONTRACT`. (Known friction: examples written
  against an older, looser rule fail here — see `11-…` §3.)
- Bare `$` in a body → `E-DOLLAR-OUTSIDE-POST`, *unless* `$` is a bound
  implicit-lambda parameter (trailing-lambda position), in which case it
  is an ordinary variable named `"$"`.

### The predicate bridge and Bool reflection

A contract-free `Bool`-returning function `p` used in prop position gets
two companion bridge facts: `p(args) = True → p<args>` and
`p<args> → p(args) = True` (registration in the `Bool`-valued branch of
lowering). Conversely, goals of shape `p(args) = True` with contract-free
`p` are desugared to `p<args>` (`desugar_angle_custom`). The prover also
*reflects* Bool expressions into props (`reflect_bool_equality` in
`prove.rs`): `!(a = b)`, `a ≠ b`, `if c then True else False`, `&&`/`||`
combinations become `Rel`/`And`/`Or`/`Not` props before search. This is why
`myMem(x, a) = True`, `myMem<x, a>`, and `¬(myMem(x,a) = False)` can meet in
the middle — but only through these explicit bridges, never by magic.

### Angle-form desugaring summary (`desugar_angle_custom` + call-site rules)

| Head `p` is… | `p<args>` means |
|---|---|
| contract-carrying function | companion `Companion{p, type_args, args}` |
| contract-free Bool function, arity matches, monomorphic | `Custom{p,args}` ≡ `p(args) = True` |
| `def` alias | alias body with params substituted |
| contracted function *type* variable | companion against that contract |

Gotcha (verified in foundations usage): `Null<p<args> = False>` does not
parse as intended — after `p<args>` the parser expects `>` to close `Null<…>`.
Write `p(args) = False` for the negative form.

## 3.7 Strategy statements

```subl
#simp[mySucc(n) = myUnion(myPair(n, mySingleton(n)))]
#inst[(∀ x. (x : Set) → myMem<x, a> → myMem<x, b>)]
#decide[mySubset<a, a>]
#rw[a + b = b + a @2]          // @n occurrence selection for rw
```

Registry (`strategy.rs`, 16 strategies; tiers and profiles verified):

| Strategy | Tier | Profile | One-line job |
|---|---|---|---|
| `simp` | Primitive | kernel | δ-unfold + rewrite to normal form; close if it becomes `True`/identical |
| `rw` | Primitive* | kernel | directed rewriting with the given equation(s) (*registry tier Primitive) |
| `cases` | Primitive | kernel | case split on constructors/Bool of a universally quantified goal |
| `induction` | Primitive | kernel | structural/Nat induction; generates base+step subgoals proved in-context |
| `intro` | Primitive | kernel | introduce hypotheses of `→`/`∀` goal |
| `exact` | Primitive | kernel | close by a named fact/term (`exact` match) |
| `split` | Primitive | kernel | split `∧` (and `↔`) goals |
| `ring` | Decision | kernel | semiring identities (`+`,`*` only) |
| `linarith` | Decision | kernel | linear arithmetic over ordered fields (`Rat`/`Real`-like) via Fourier–Motzkin + Farkas |
| `omega` | Decision | kernel | Presburger arithmetic over `Nat`/`Int` (incl. div/mod reasoning) |
| `decide` | Decision | kernel | decision procedure for concrete/decidable goals; kernel-isolated variant = `simp` ∥ bounded `inst(96)` — no fallback to general search |
| `contradiction` | Decision | kernel | ex-falso: derive `False` from contradictory facts |
| `inst` | Search | kernel | instantiate *one* (quantified/implication/iff) fact onto the goal; then prove premises in context. The workhorse. |
| `apply` | Search | kernel | try `inst`-style hit; on failure fall back to general search (Auto) |
| `auto` | Search | **default only** | the full Auto scheduler (theory → forward → backward → resolution) |
| `blast` | Search | **default only** | aggressive Auto (same scheduler, search-oriented posture) |

Legacy names `peano`, `induct`, `forward`, `backward`, `resolution` are
**removed** (`E-STRATEGY-UNKNOWN` if used; the registry test asserts their
absence). Engine selection is not a surface strategy — use `SUBL_PROVER`
(`05-…` §8). Unknown strategy → `E-STRATEGY-UNKNOWN`; strategy barred by
the module’s profile → `E-STRATEGY-NOT-IN-PROFILE` (this is what the
`kernel-profile-strategy` conformance case pins: `#auto` in a
`profile kernel` project is an error, not a slower proof).

Budget per strategy statement: the registry carries `budget_ms` (4,000 for
`rw`, 8,000 for everything else) but the *effective* budget is the global
per-obligation budget from `config.rs` (CLI/env/`.settings`/default
8,000 ms / 200,000 steps) — the registry value is metadata for dispatch
layers, not the enforcing cap. Depth guidance (from foundations practice):
`#decide` concrete goals first → `#simp` to unfold → `#inst[specific fact]`
→ `#induction`/`#cases` only when the shape demands it. In kernel profile,
`#apply`’s fallback is engine-isolated (it cannot silently become a general
search the way it can in default profile).

Failure reporting: a strategy that cannot close its goal produces
`E-STRATEGY-FAIL` (with the goal/facts summary in notes where available);
a postcondition/precondition obligation that no tactic closed produces
`E-CANNOT-PROVE`. The distinction matters when triaging: `E-STRATEGY-FAIL`
means “this tactic, here, with these facts”; `E-CANNOT-PROVE` means “the
whole obligation survived”.

## 3.8 Witness statements and `obtain`

**Existential witness (proof term).**

```subl
∃ a = 1, b = 1 . a = b          // prove 1 = 1; fact ∃ a, b. a = b becomes available
∴ ∃ a, b. a = b
```

`∃ x = v, y = w . P` (statement form) lowers by substituting the witnesses,
proving the instance, and recording the existential. Related single-expr
form: `{ ∃ x, y . P => Q }`.

**Existential elimination (`obtain`).**

```subl
obtain x from ∃ y. (y : Set) ∧ myMem<y, a> proving myMem<x, b> with {
    …
}
```

Semantics: `x` is a fresh constant, `P[x]` is assumed as a fact, and the
body must establish the target `Q` (which then becomes a fact afterwards).
This is the workhorse for instantiating Σ/∃-schemata (foundations’
Separation instances). Errors: source is not an existential
(`E-OBTAIN-NOT-EXISTS`), target already witnessed by a proof term
(`E-OBTAIN-TARGET-WITNESS`), source/target unproven without tactics
(`E-OBTAIN-UNPROVEN` / `-UNPROVEN-TARGET`).

**`∃!` (unique existence)** parses (`ExistsUnique`) and is used in
foundations-style statements; the lowerer checks it carries a usable body
(`E-QUANTIFIER-UNIQUE`).

## 3.9 `def` / `defset` in proof (recap with teeth)

- `def p(a) = P(a)` registers *definition facts*:
  `∀ a. p<a> ↔ P(a)` (intro/elim directions usable by `#inst`/`#simp`).
  These are **not** axioms — `subl-frontend axioms` does not count them,
  and deleting the `def` breaks its clients. Atomic `def p(a)` (no body)
  registers only the name; `p<a>` is then an uninterpreted atom.
- `defset` registers the membership ↔ characterisation pair.
- Both are module-scoped like other declarations; name collisions with
  functions/types → `E-DEF-NAME-CLASH`.

## 3.10 Worked micro-proofs (the patterns you will actually copy)

**Lemma shape (foundations `set/lemmas.subl` style):**

```subl
@theorem
fun succMember(n: Set, m: Set)
    <myMem<n, myUnion(myPair(m, mySingleton(m)))>>:
    Null<(myMem<n, m> ∨ n = m)>
{
    unionWitnessMem(myPair(m, mySingleton(m)), n)   // add lemma post facts
    unionWitnessElem(myPair(m, mySingleton(m)), n)
    pairElim(m, mySingleton(m), s)                  // s = m ∨ s = {m}
    when[s = m ∨ s = mySingleton(m)] {
        s = m -> { #inst[myMem<n, m>]; ∴ (myMem<n, m> ∨ n = m) }
        s = mySingleton(m) -> {
            #simp[mySingleton(m) = myPair(m, m)]
            #inst[myMem<n, mySingleton(m)>]
            #inst[myMem<n, myPair(m, m)>]
            pairElim(m, m, n)
            #apply[(myMem<n, m> ∨ n = m)]
        }
    }
}
```

Reading rules: every lemma *call* adds facts; `when[P]` arms assume their
arm prop; `#inst[Q]` promotes `… → Q` facts to `Q`; `∴ Q` re-exports the
conclusion so the common-facts intersection is non-empty.

**Manufactured universal (foundations `set/common.subl`):**

```subl
@theorem
fun subsetUnionLeft(a: Set, b: Set) <(a : Set) ∧ (b : Set)>:
    Null<mySubset<a, myJoin(a, b)>>
{
    #inst[(∀ x. (x : Set) → myMem<x, a> → myMem<x, myJoin(a, b)>)]
    #inst[mySubset<a, myJoin(a, b)>]
}
```

When the axiom’s conclusion is itself quantified, first instantiate the
quantified statement you need as a standalone goal, then hit the real goal.

**Arithmetic:**

```subl
@theorem
fun addComm(a: Nat, b: Nat): Null<a + b = b + a> { #ring[a + b = b + a] }
```

**Contract at a call site (`contract-param-refs` case):** the caller must
*supply* `$1 > 0` (`axiom k > 0` in the case); the callee’s postcondition
fact `k ∈ tagged` then licenses `∴ k ∈ tagged` downstream. If the supply
is missing, the error is at the *call*, naming the callee’s precondition —
that is the system working as designed.

## 3.11 What the proof system deliberately does not do

- No proof terms are produced or checked: a proof is a boolean outcome
  (+ optional Farkas certificate for arithmetic). The Lean formalisation
  (`formal/`) proves the *calculus* sound, not this search (§11-…).
- No non-linear arithmetic (`n * n` goals), no automatic induction over
  arbitrary recursive functions, no auxiliary-lemma invention. Such goals
  fail honestly (`E-CANNOT-PROVE`) and are pinned as negative conformance
  cases (`prove-nonlinear-fail` family).
- No `Type : Type`: facts of shape `(x : #T)` use deep type *codes*
  (`foundations/typecode.subl`), keeping the logic stratified.
