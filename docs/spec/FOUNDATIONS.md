# Foundations — `@opaque type`, ZFC, type codes

Status: **first vertical slice implemented and verified.**

## Mounting

The foundation library is **opt-in**: it lives in the repository-level
`foundations/` directory, not under `stdlib/`. A project mounts it explicitly:

```text
mount foundations ../../../../foundations
```

This keeps the standard library's fact set unchanged (adding the ZFC axioms to
the default stdlib changed proof search for existing code). `stdlib/` remains
the runtime/standard library; `foundations/` is the theorem library.

## `@opaque type`

```subl
@opaque type Set
@opaque fun myMem(a: Set, b: Set): Bool
```

- A field-less abstract carrier; no constructors, no elimination.
- Constructor calls: `E-OPAQUE-NO-CONSTRUCTOR`.
- Patterns over an opaque type: `E-OPAQUE-NO-PATTERN`.
- `#cases` on an opaque type fails (no constructors).
- The JS backend emits no class for an opaque type (no values exist).
- Stored as a `StructDef` with `opaque = true`; `StructAst.opaque` carries the
  annotation from the parser.

Conformance:

```text
tests/conformance/cases/opaque-type        (positive: carrier + opaque function)
tests/conformance/cases/opaque-type-ctor   (negative: E-OPAQUE-NO-CONSTRUCTOR)
```

## Classical logic

`foundations/logic/classical.subl`:

```subl
axiom ∀@P. P ∨ ¬P

@theorem
fun classicalLem[q](): Null<(q ∨ ¬q)> { axiom True }
```

The prover has a **schema rule** (`prove2::lem_schema_proves`): when the context
contains a `ForallProp` fact whose body is `P ∨ ¬P`, a goal `G ∨ ¬G` is
discharged. This is schema instantiation, not semantic second-order
quantification.

## ZFC (first slice)

`foundations/zfc.subl` declares:

```text
@opaque type Set
@opaque fun myMem / myEmpty / myPair / myUnion / myPower / mySubset
axioms: extensionality, empty, pairing, union, power, subset
derived: mySingleton, mySucc
@theorem myEmptyElim
```

The non-schema axioms are Skolemized (named operation + specification), which is
conservative over ZFC + Choice. Separation/Replacement schemas are the next
piece: using an existential axiom requires **existential elimination**, which the
proof language does not yet have. Two options are recorded in the plan:

1. add an `obtain`/`cases ∃` proof statement (faithful ZFC);
2. use set-coded predicates and Skolem functions (weaker, no new statement).

## Existential elimination (`obtain`)

```subl
obtain s from (∃ x. (x : Set) ∧ P(x))
    proving (Q)
    with {
    ...
}
```

- `from` must be an existential; its type conjunct `(s : Set)` is split out and
  becomes the witness's type.
- The source existential must be provable from the current facts.
- The witness is fresh; the target `Q` may not mention it.
- The block must establish `Q`; `Q` is then exported as a fact.
- Limitation: the `from`/`proving` propositions currently have to be
  parenthesised and on one line (the proposition parser is newline-greedy).

Conformance: `tests/conformance/cases/obtain`.

## Separation

`foundations/zfc.subl` declares both:

- `mySep(a, p)` (set-coded separation, first-order and usable):
  `x ∈ mySep(a,p) ↔ x ∈ a ∧ x ∈ p`;
- the full Separation schema `∀@P. ∀a. ∃s. ... P(x) ...`, kept for fidelity.
  Using it needs syntactic schema instantiation; `mySep` is the usable slice.

`@theorem mySepElim` extracts both conjuncts from `x ∈ mySep(a,p)`.

## Schema instantiation (`∀@P`)

`prove2::schema_instance_proves` matches a `ForallProp` axiom against the goal:

- schema term variables (`∀ a.`) are first-order pattern variables;
- the schema predicate (`@P`) is a second-order pattern: `P(x)` matches a goal
  proposition, which becomes the instantiation;
- type premises (`(x : T) →`) are skipped during the match and then checked
  against the fact set.

This proves, for example, the Separation instance

```subl
∃ s. (s : Set) ∧ ∀ x. (x : Set) →
    (mem(x, s) = True ↔ (mem(x, a) = True ∧ mem(x, p) = True))
```

directly from `∀@P. ∀a. (a : Set) → ∃s. ... P(x) ...`.
Conformance: `schema-separation` (positive) and `schema-separation-neg`
(negative: the same goal fails without the schema).

`omegaCandidate` in `foundations/zfc.subl` uses this with the higher-order
predicate `P(x) := ∀ I. Inductive(I) → x ∈ I` to construct the least inductive
set candidate.

Induction over a domain predicate is handled by `induct_prove`: it tries both
the full goal body and the body after stripping leading implications, so a
schema conclusion shaped `∀n. n ∈ ω → P(n)` instantiates `P` with the goal's
conclusion (not with `n ∈ ω → ...`).

## Type codes (deep embedding)

`foundations/typecode.subl`:

```text
@opaque type Ty / Tm
@opaque fun mySub : Ty → Ty → Bool
@opaque fun myHas : Tm → Ty → Bool
@opaque fun myTypeCode : Str → Ty
axioms: subRefl, subTrans, subsumption
@theorem myHasMono : sub(T,U) → has(e,T) → has(e,U)
```

`Ty`/`Tm` are codes, not the language's real types/terms; `T <: U` and `e : T`
are ordinary propositions over opaque carriers. No `Type : Type`, so no Girard
paradox.

M0b surface: `e : #T` lowers to `myHas(e, myTypeCode("T"))`; the ordinary
`e : T` remains `TypeOf`. Generic type codes (`#T[A]`) currently produce
`E-TYPE-CODE-COMPLEX`.

Conformance: `tests/conformance/cases/typecode`,
`typecode-overload`, `typecode-overload-complex`.

## Surface forms

`f<args>` for a **Bool**, post-less, pre-less, monomorphic function lowers
directly to `f(args) = True` (`lower.rs`, `PropAst::Custom`). This keeps the
readable predicate syntax while giving the prover the primitive equality atom
instead of a companion fact it has to search for. Functions with pre/post
conditions keep the companion meaning (“the result satisfies its contract”).
Conformance: `tests/conformance/cases/companion-angle`.

## Conformance

```text
cargo test -p subl-backend-js --test conformance
```

The cases `lem`, `zfc-foundations`, `typecode`, `obtain`, `obtain-not-exists`,
`opaque-type`, `opaque-type-ctor`, `companion-angle` cover this slice.

## Omega (start of M2)

`foundations/omega.subl` declares:

```text
@opaque fun myOmega() : Set
myZero() = myEmpty(),  mySuccSet(n) = mySucc(n)
myAdd/myMul/myPred are definitions over the recursor interface
axioms: zero ∈ ω, n ∈ ω → succ(n) ∈ ω, induction over ω
@theorem addZeroZero
```

`foundations/omega/laws.subl` (a submodule, separate proof context) proves:

```text
myInfinityInductive : Inductive(I∞)
addZeroRight        : n ∈ ω → add(n, zero) = n
addSuccRight        : n ∈ ω → add(n, succ(m)) = succ(add(n, m))
omegaLeast          : the intersection candidate is a subset of every
                      inductive set
omegaInductive      : the intersection candidate is itself inductive
addComm             : n,m ∈ ω → add(n, m) = add(m, n)
addAssoc            : a,b,c ∈ ω → add(add(a,b),c) = add(a,add(b,c))
mulZeroRight        : n ∈ ω → mul(n, zero) = zero
mulOneRight         : n ∈ ω → mul(n, one) = n
addSwapLast / mulSuccRightBase/Step/StepAll : multiplication induction step lemmas
mulSuccRight        : n,m ∈ ω → mul(m, succ n) = add(mul(m,n), m)
mulComm             : n,m ∈ ω → mul(n,m) = mul(m,n)
mulAddFirst          : mul(add(a,b),c) = add(mul(a,c),mul(b,c))
mulDistrib           : mul(a,add(b,c)) = add(mul(a,b),mul(a,c))
mulAssoc             : mul(mul(a,b),c) = mul(a,mul(b,c))
predZero/predSucc    : predecessor equations (P4)
succPredOr           : n ∈ ω → n = 0 ∨ succ(pred n) = n
function sets        : myOPair/fst/snd, myFunctional/myApply, myRecursor (iteration), myRecursor2 (primitive)
recursor definitions : myAdd/myMul/myPred are now definitions over the recursor interface
derived equations    : addZero/addSucc/mulZero/mulSucc/predZero/predSucc (theorems, no equation axioms)
recursor existence   : myRecGraphExists, myApproxZeroExists, myApproxSuccExists and the ω-induction assembly myApproxExistsVal are proved; uniqueness, Skolemization still open
myZeroNeSucc        : zero ≠ succ(n)   (P2)
mySuccInjective     : succ(n)=succ(m) → n=m   (P3)
selfMemFalse/noTwoCycle/succMember/succSelfMem : Foundation/membership lemmas
pairLeft/pairRight/pairElim/unionWitness* : membership lemmas
```

The nested `∀J. Inductive(J) → x ∈ J` steps use the opt-in `#inst` strategy:
a focused, typed, fuel-bounded instantiation of single-binder `∀` facts at
candidate terms (from the goal and from `TypeOf` facts). `#auto` is untouched;
`induct_prove` also tries `#inst` for step premises, which is what lets
`addComm` go through.

Keeping the laws in a submodule avoids the same-module fact-context
interference that made the postcondition check miss the strategy fact.

Remaining for a full ω/PA: approximation uniqueness is blocked by a prover
fact-application limitation (a theorem whose conclusion ends in `∀m` cannot be
applied to an `∃` goal).  A flag-gated V2 matcher (`SUBL_FACT_APPLY_V2`) adds
interleaved peeling, trailing-`∀` instantiation, conjunct-premise discharge and
a 50ms budget, with unit tests; it still does not close the uniqueness step on
the real approximation predicate.

**Recorded scope decision (B2):** the three `myRecursor` behavior axioms stay
as the Skolemization of the proved existence statement (`myRecGraphExists`,
`myApproxExistsVal`, `myApproxTotal`), matching the existing `myZClass`
pattern.  `myRecursor2` keeps the same interface.  The arithmetic equations are
derived theorems and P2/P3/P4 are proved.

## Integers (first slice)

`foundations/int.subl` starts the ℤ construction as difference pairs of ω
elements (`(a,b)` means `a - b`):

```text
myZPair / myZAdd / myZMul / myZNeg      representative-level operations
zAddComm                               add(a,b,c,d) = add(c,d,a,b)
zAddAssoc                              add3(a..f) = add3R(a..f)
zAddZero                               add(a,b,0,0) = (a,b)
zMulComm                               mul(a,b,c,d) = mul(c,d,a,b)
zMulOne                                mul(a,b,1,0) = (a,b)
myZRel(a,b,c,d) = add(a,d) == add(b,c)
zRelRefl / zRelSymm / zRelTrans        equivalence relation
zAddCompat / zMulCompat                operations respect myZRel
zAddNegRel                             (a,b) + (b,a) ~ (0,0)
zMulDistribRel                         multiplication distributes over addition (mod ~)
zMulAssoc                              multiplication is associative on representatives
zClassExists                           the equivalence class of (a,b) exists by Separation
myZClass(a,b)                          the quotient class (Separation/Skolem)
myZQuot                                the quotient carrier
myZRepA / myZRepB                      representative selection for q ∈ myZQuot
myZQAdd / myZQMul / myZQZero / myZQOne / myZQNegQ
zQAddQComm / zQAddQAssoc / zQAddQZero / zQAddQNeg
zQMulQComm / zQMulQAssoc / zQMulQOne / zQMulQDistrib
zQClassMem                             every representative class is in myZQuot
```

The quotient is built from the Separation class `myZClass(a,b)`, whose
existence is proved by `zClassExists`. The carrier `myZQuot`, the representative
selectors `myZRepA`/`myZRepB`, and the class-membership/inclusion properties are
introduced as **definitional Skolem/Choice axioms** (6 axioms total); all ring
laws are theorems, not axioms. The selection functions are conservative over
ZFC + Choice, matching the existing `myFound`/`myUnionWitness` style.
## Order on omega

`foundations/omega/order.subl` uses von Neumann membership:

```text
myLt(a,b) := myMem(a,b)
ltSuccSelf  : n ∈ succ n
ltSuccRight : a ∈ b → a ∈ succ b
ltTrans     : a ∈ b → b ∈ c → a ∈ c   (c ∈ ω, by induction)
zeroLtSucc  : n ∈ ω → 0 ∈ succ n
zeroLe      : n ∈ ω → n = 0 ∨ 0 ∈ n
succLeOfLt  : a ∈ b → succ a ∈ b ∨ succ a = b
trichotomy  : a,b ∈ ω → a ∈ b ∨ a = b ∨ b ∈ a
```

From trichotomy the ω arithmetic layer derives:

```text
addZeroElim    : a + b = 0 → a = 0 ∧ b = 0
mulNoZeroDiv   : a * b = 0 → a = 0 ∨ b = 0
mulCancelRight : a*c = b*c → c ≠ 0 → a = b
```

These are the order/integral-domain prerequisites for rational fraction
equivalence.
## Rationals

`foundations/rat.subl` builds ℚ from integer-quotient fractions:

```text
myQRel(p,q,r,s) := zMul(p,s) = zMul(r,q)     (q,s ≠ 0)
qRelRefl / qRelSymm / qRelTrans                equivalence relation
myQClass(p,q)                                  fraction class
myQQ / myQRepA / myQRepB                        quotient carrier and selection
myQQAdd / myQQMul / myQQZero / myQQOne
myQQNeg / myQQInv
qQAddComm / qQAddAssoc / qQAddZero / qQAddNeg
qQMulComm / qQMulAssoc / qQMulOne / qQMulInv / qQMulDistrib
qOneNeZero
```

The quotient class map, carrier, and representative selection are definitional
Skolem/Choice axioms (7 axioms in `rat.subl`); every field law is a theorem.
The key algebraic input is `zMulCancelRight` (integer cancellation), which was
derived from the ω cancellation law.
### Order on ℚ

`foundations/rat.subl` also defines positivity and order:

```text
myQPos(p)  := sign(numerator) = sign(denominator) and numerator ≠ 0
myQLt(p,q) := myQPos(q + (-p))
myQLe(p,q) := p = q or myQLt(p,q)

qPosZeroFalse : myQPos(0) = False
qLtIrrefl    : ¬(p < p)
qLtZeroOne   : 0 < 1
qLtTrans     : p < q → q < r → p < r
qLtAsymm     : p < q → ¬(q < p)
qLtAddMono   : p < q → p + r < q + r
qLtMulPos    : 0 < p → 0 < q → 0 < p*q
qLtTrichotomy: p < q ∨ p = q ∨ q < p
qTwoPos      : 0 < 2
qLtInvPos    : 0 < p → 0 < p⁻¹
qLtDensePoint: p < q → p < (p+q)/2 < q
```

The density result is stated with an explicit midpoint witness
(`myQQMid`); the existential wrapper is immediate. ℚ is therefore a totally
ordered field with density, ready for Dedekind cuts.
## Real numbers (Dedekind cuts, first slice)

`foundations/real/cuts.subl` defines Dedekind cuts over ℚ:

```text
myCutNonempty / myCutBounded / myCutDownward / myCutNoGreatest
myIsCut(S) := conjunction of the four cut properties
cutNonempty / cutBounded / cutDownward / cutNoGreatest
```

Cut order and addition:

```text
myRealLe(S,T) := S ⊆ T
realLeRefl / realLeTrans / realLeAntisymm
myRealAdd(S,T) := { a + b | a ∈ S, b ∈ T }
realAddIntro / realAddElim
realAddIsCut
realAddComm / realAddAssoc
realAddMono
```

Real arithmetic:

```text
myRealZero / myRealNeg / myRealOne / myRealMul
realZeroIsCut / realNegIsCut / realOneIsCut / realMulIsCut
realAddZero / realAddNeg
realMulComm / realMulAssoc / realMulZero / realMulOne / realMulDistrib
```

Inverses and completeness:

```text
myRealPos(S) := S contains a positive rational
myRealInv(S) := { x | ∃r∈S. 0<r ∧ x < r⁻¹ }
realMulInvPos / realMulInvNeg / realMulInvAll
myRealNegCut / realNonzeroPosOrNeg

myRealSup(A) := ⋃ A
realSupIsCut   : A nonempty/bounded set of cuts → myRealSup(A) is a cut
realSupUpper   : S ∈ A → S ≤ sup A
realSupLeast   : (∀S∈A. S ≤ U) → sup A ≤ U
```

The cut predicates and the operations are definitional opaque functions with
defining axioms. `foundations.real.*` is an **isolated module**: its axioms and
proven facts are only visible inside that subtree. This is the prototype of the
`kernel` profile and keeps the new ℝ layer from perturbing the ℤ/ω/ℚ proofs.

### Real strict order and powers (first slice)

```text
myRealLt(S,T) := S ≤ T and S ≠ T
realLtIrrefl / realLtTrans
```

`foundations/real/pow.subl` defines natural powers:

```text
myRealPowNat(x,0)   = 1
myRealPowNat(x,n+1) = myRealPowNat(x,n) * x
realPowNatZero / realPowNatSucc / realPowNatOne
realPowNatAdd : x^(m+n) = x^m * x^n
realPowNatMul : (x^m)^n = x^(m*n)
realPowNatMono : x ≤ y → x^n ≤ y^n
realOneIsPos / realMulPos / realPowNatPos
```

Roots and nonnegative rational exponents:

```text
myRealRootSet(n,x) := { y | y>0 ∧ y^n < x }
myRealRoot(n,x)    := sup(myRealRootSet(n,x))
realRootPow        : (root n x)^n = x

myRealPowRatNat(x,a,b) := root b (x^a)
realPowRatNatCompat : (x^(a/b))^b = x^a

myRealPowIntSigned(x,n,neg) := if neg then (x^n)⁻¹ else x^n
realPowIntSignedNeg / realPowIntSignedPos

myRealPowRatSigned(x,a,b,neg) := root b (myRealPowIntSigned(x,a,neg))
realPowRatSignedCompat : (x^(±a/b))^b = x^(±a)

myRealOfRat(q) := { r∈ℚ | r < q }
realOfRatIsCut / realOfRatLt / realOfRatLe
```

Real exponentiation for `x > 1`:

```text
myRealPowSet(x,y) := { x^q | q ∈ ℚ, q < y }
myRealPow(x,y)    := sup(myRealPowSet(x,y))

realPowIsCut : x > 1, y cut → x^y is a cut
realPowZero  : x^0 = 1
realPowOne   : x^1 = x
realPowAdd   : x^(y+z) = x^y * x^z
realPowMul   : (x^y)^z = x^(y*z)
```

All positive bases (`0 < x < 1`, `x = 1`, `x > 1`):

```text
myRealPowGen(x,y) :=
  if x > 1 then myRealPow(x,y)
  else if x = 1 then 1
  else (myRealPow(x⁻¹,y))⁻¹

realPowGenIsCut  : x > 0, y cut → x^y is a cut
realPowGenZero   : x^0 = 1
realPowGenExpOne : x^1 = x
realPowGenAdd    : x^(y+z) = x^y * x^z
realPowGenMul    : (x^y)^z = x^(y*z)
```
### Real square root of two

```text
myRealTwo   := 1 + 1
realTwoPos  : 0 < 2

myNatTwo    := succ(1)
myRealSqrt2 := root 2 (2)
realSqrt2Sq : (√2)^2 = 2
realSqrt2Pos: 0 < √2
```

Still missing: irrationality of √2. The ω parity layer already provides:

```text
myEven / myOdd
evenOrOdd       : n is even or odd
oddSquareOdd    : n odd → n² odd
evenSquareEven  : n² even → n even
sqrt2SolutionEven: a² = 2b², b ≠ 0 → a and b are even
noSqrt2Prefix   : all b < n satisfy noSqrt2 (strong-induction prefix)
noSqrt2Nat      : a² = 2b², b ≠ 0 → False
```

`foundations.parity` is an isolated module (like `foundations.real`), so these
number-theory facts do not perturb ℤ/ω/ℚ proofs. The ℚ→ℝ embedding also has:

```text
realOfRatAdd / realOfRatMul / realOfRatInjective
realOfRatOne / realOfRatTwo
```

The rational-to-natural bridge is now proved:

```text
zPosOfNat      : positive integer class = natural embedding
qPosOfNatFrac  : positive rational = a/b with a,b ∈ ω
qSquareTwoNat  : q² = 2 → ∃a,b. b≠0 ∧ a² = 2b²
sqrt2RatSquare : √2 = r(q) → q² = 2

realSqrt2NotRatAt : √2 = r(q) → False
realSqrt2NeRat    : √2 ≠ r(q)
realSqrt2Irrational:
  ∀q∈ℚ. √2 ≠ r(q)
```

The analytic half of the classical proof is also in place:

```text
myRealSqrt2PowSqrt2 := √2^√2
realSqrt2PowSqrt2Sqrt2 : (√2^√2)^√2 = 2
```

The target theorem is now proved:

```text
targetRatCase : √2^√2 = r(q) → ∃ irrational x,y. x^y = r(q)
targetIrrCase : (∀q. √2^√2 ≠ r(q)) → ∃ irrational x,y. x^y = 2
irrationalPowRational :
  ∃ x,y. x,y are cuts, both irrational, and ∃q∈ℚ. x^y = r(q)
```

The classical argument splits on whether `√2^√2` is rational: if yes, take
`x = y = √2`; if no, take `x = √2^√2`, `y = √2` and use
`(√2^√2)^√2 = 2`.