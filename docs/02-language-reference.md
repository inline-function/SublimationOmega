# 2. Language reference

This chapter is the complete surface language as implemented by
`crates/subl-frontend/src/lexer.rs` (333 lines) and `parser.rs` (~5,079
lines), with semantics from `lower.rs`. It describes what the compiler
*accepts and checks*, not an aspirational spec. Where the parser accepts a
form the lowerer then rejects (or warns about), both facts are stated.

## 2.1 Lexical structure

The lexer is a hand-written scanner (`lexer::lex(file, src) -> LexResult`)
that emits **every** token including trivia, so the concrete syntax tree is
lossless. Token kinds live in `subl_ir::TokenKind` (`crates/subl-ir/src/syntax.rs`);
spans are byte ranges (`Span { file, start, end }`, u32 offsets).

### 2.1.1 Trivia and comments (kept, never discarded)

- Whitespace runs (spaces/tabs/etc., excluding `\n`) → one `Whitespace` token.
- `\n` → its own `Newline` token (significant as a statement separator in
  blocks — see §9).
- Line comments `// …` to end of line → `Comment`.
- Block comments `/* … */` → `Comment`; an unterminated block comment is
  `E-LEX-UNTERMINATED-COMMENT` (the token is still emitted).
- The parser skips trivia everywhere except where newlines separate
  statements. `Syntax::pprint` reconstructs the original bytes from CST
  tokens (roundtrip-tested in `subl-ir/tests/roundtrip.rs`).

### 2.1.2 Identifiers and keywords

Identifiers start with `_` or a Unicode XID-start character and continue
with XID-continue characters (`unicode-ident` crate). `_` alone is the
`Underscore` token (wildcard). Keywords (exact, lowercase except where noted):

```text
fun struct type trait axiom theorem def defset opaque diverges root impure
mut var if else when do is with apply run return by
forall exists True False Null
```

`True`, `False`, `Null` are keyword tokens (capitalised), which is why the
boolean literals and the unit type cannot be used as ordinary identifiers.
Everything else identifier-shaped is `Ident(String)`.

### 2.1.3 Literals

| Form | Token | Notes |
|---|---|---|
| `"…"` strings | `Str(String)` (decoded value) | Escapes: `\n \t \r \" \\ \$`; any other escaped char keeps the backslash (`\x` → `\x`). Unterminated → `E-LEX-UNTERMINATED-STRING` + `Error` token. No interpolation. |
| `123` integers | `Nat(u64)` | Parsed as `u64`; overflow → `E-LEX-BAD-NUMBER`. The *token* is unsigned; signedness is a typing matter (`Nat`/`Int`/`Rat` are distinct types, §4). |
| `1.25` decimals | `Rat(String)` | Digits `.` digits, kept as **source text** until lowering builds an exact rational. A `.` not followed by a digit is not part of the number (so `1..10` lexes as `Nat(1) DotDot Nat(10)`). |
| `True` / `False` | `True` / `False` | Booleans. |
| `Null` | `Null` | The unit value @ type. In type position `Null` is `Prim::Null`; `Null<P>` as a return type means “unit, and `P` holds afterwards” (§6.3). |

There are no char literals, no hex/octal literals, and no negative literals
(unary `-` is an operator).

### 2.1.4 Punctuation and operators

Two-character operators are recognised greedily first:
`::` (qualified names), `:>` (block-body introducer, §9.2), `->` (arrow),
`=>` (lambda/bind arrow), `==`, `!=`, `<=`, `>=`, `&&`, `||`.
Single characters: `( ) [ ] { } : = , . .. # @ $ $n ; _ + - * / % < > ! |`.
`$` followed by digits is a single `DollarIndex(n)` token (saturating parse);
bare `$` is `Dollar`.

Unicode mathematical symbols are first-class tokens:

| Symbol | Token | Meaning |
|---|---|---|
| `∈` | `In` | membership prop `x ∈ s` (§7.4) |
| `∵` | `Because` | proof-block introducer in the statement form (§9.4) |
| `∴` | `Therefore` | assert statement `∴ P` (§9.4) |
| `→` | `Implies` | proposition implication (also usable where `->` is parsed in props) |
| `∧` | `And` | proposition conjunction |
| `∨` | `Or` | proposition disjunction |
| `↔` | `Iff` | proposition biconditional |
| `¬` | `Not` | proposition negation |
| `∀` | `Forall` | universal quantifier |
| `∃` | `Exists` | existential quantifier (and witness introducer) |
| `≠` | `NotEq` | inequality (same token as `!=`) |
| `≤` ≥ `≥` | `Le`/`Ge` | same tokens as `<=`/`>=` |
| `⊤` / `⊥` | `Top`/`Bottom` | true / false props |

Any other stray character becomes `Op(String)` — a user-defined infix
*proposition* symbol (e.g. a project-specific `∈`-like operator). `Op` is
only meaningful in prop position; there is **no operator overloading for
values**. An `Op` the prover/lowerer does not understand is rejected during
lowering (see `custom-prop-*` conformance cases).

## 2.2 Programs, files, and modules

- A `.subl` file is a sequence of top-level declarations (§3). A `.subs`
  file additionally allows top-level *statements*; the parser wraps them
  into a synthetic `main(): IO[Null]` (`parse_script`, `parser.rs`).
- Single-file compilation (`compile_file`) puts everything in module `""`.
  Project compilation (`compile_project`) maps directories to modules:
  `a/b/c.subl` in project root → module `a.b`; a mount named `stdlib`
  pointing outside → module `stdlib` (+ children). Module identity matters
  for (i) trusted `@root`, (ii) kernel profile, (iii) fact visibility
  across modules (§8 of `06-…`; `fact_visible_to` in `lower.rs`).
- The entry point is the function named `main` (any module; project
  compilation resolves it during lowering). `header.entry` in the IR stores
  its `DefId`; the backend emits `await __io.run(main())` iff an entry exists.
- Two compiler-injected builtins are always in scope (no declaration needed):
  `print(value: Str): IO[Null]` and `toStr(value: Any): Str`
  (`lower.rs` builtins table; mirrored in `subl-lsp/src/builtins.rs`).

## 2.3 Declarations — overview

```text
structDecl   := ["@opaque"] "struct" Name [typeParams] ["(" fields ")"] [structPre]
unionDecl    := "type" Name [typeParams] "=" typeRef ("|" typeRef)*
aliasDecl    := "type" Name [typeParams] "=" typeRef          (single member, no "|")
traitDecl    := "trait" Name [typeParams] ["(" parents ")"] "{" funSig* "}"
funDecl      := annotations* "fun" [receiver "."] Name [memberTypeParams]
                "(" params ")" ":" typeRef [pre] [post] body
annotations  := "@opaque" | "@theorem" | "@root" | "@diverges" | "@impure" (…note §3.6)
defDecl      := "def" Name "(" params ")" "=" prop            (prop alias, §7.6)
defsetDecl   := "defset" Name "(" params ")" "=" "{" elem "∈" expr "|" prop "}"
axiomDecl    := "axiom" prop
```

`typeParams` is `[T, U: Bound, …]` (square brackets). A constraint is a trait
name with optional type arguments: `[T: Show]`, `[U: Container[T]]`,
`[T: Container[Nat]]`. The AST stores declarations in separate vectors
(`Ast { funs, structs, unions, aliases, traits, axioms, defs, set_defs }`);
resolution happens entirely in lowering.

### 3.1 `struct` — nominal data

```subl
struct Point(x: Int, y: Int)
struct Nil
struct Cons[T](head: T, tail: List[T])
struct Positive(n: Int)<n > 0>          // struct precondition ("struct-context" case)
```

- Fields are `name: Type`, comma-separated, in parentheses. Zero fields →
  a singleton constructor (`Nil`, `OptNone`). Field-less structs use no
  parentheses; `()` is not the spelling.
- A struct name is its constructor: `Point(1, 2)`, matches as `is Point(x, y)`.
- Optional trailing `<prop>` is a *construction precondition*: the
  constructor may only be applied where the prop is provable, and the prop
  becomes a fact afterwards (the call does not actually check at runtime).
- `@opaque type T` (parser `parse_opaque_type`) creates a field-less struct
  flagged `opaque`: no constructor calls (`E-OPAQUE-NO-CONSTRUCTOR`), no
  patterns / case splits on it (`E-OPAQUE-NO-PATTERN`). This is how
  foundations declares `Set`. `@opaque` in front of `struct` is also
  accepted and lands in the same place.

### 3.2 `type` — unions and aliases

```subl
type List[T] = Nil | Cons[T]
type Result[T, E] = Ok[T] | Err[E]
type Score = Int | Str
```

Disambiguation is syntactic: an RHS with `|` is a **union declaration**
(members are constructor types), a single-member RHS is a **type alias**.
(The parser keeps them in separate AST vectors; lowering distinguishes an
alias whose target is a union type from a declared union only insofar as
aliases expand and unions have constructors/introductions.)
Rules enforced in lowering:

- `Any` / `Nothing` may not be union members (`E-UNION-MEMBER`).
- Alias cycles are errors (`E-ALIAS-CYCLE`); duplicate type definitions are
  `E-DUPLICATE-DEF`.
- Union members must be (possibly generic) constructor applications or named
  types; `E-HKT-UNSUPPORTED` if a member looks like a higher-kinded
  application `F[_]` (§4.5).
- `type Bool = True | False` together with empty structs `True`/`False` is
  recognised specially and mapped to the primitive `Bool` — booleans are
  primitive, not user data (comment in `lower.rs` pass 0).

### 3.3 `trait` — structural, witnessed interfaces

```subl
trait Show { fun show(): Str }
trait Eq[T] { fun eq(other: T): Bool }
trait Container[T] { fun get(): T }
trait Sized : ...            // parents in parentheses in the parser AST
```

- Members are signatures (`FunSigAst`): optional member-level type params,
  params, return type, optional pre/post (`<pre>` / `: Ret<post>` forms, §6).
- Parents (`TraitAst.parents`, with `parent_args` in the IR `TraitDef`) give
  trait inheritance: satisfying a child trait provides the parent’s
  dictionary by forwarding (§5.3 of `04-…`).
- There are **no default implementations and no `impl` blocks**. Satisfaction
  is structural + lexical: any visible extension functions covering all
  members, in scope at the point of use, make the trait satisfied. Default
  behaviour, if wanted, is written as plain extension functions on the trait
  type itself.
- Multiple bounds: `[T: Show | Eq]` collects multiple witnesses; the first
  matching witness in scope wins (`E-AMBIGUOUS-EXTENSION` when resolution
  cannot disambiguate).

### 3.4 `fun` — functions, extensions, theorems, roots

The single most flexible declaration. All of these are the same AST node:

```subl
fun inc(x: Int): Int = x + 1                                  // plain, = body
fun seven(x: Int): Int<x = 7> { axiom x = 7; 7 }             // postcondition, block body
fun pin(n: Nat)<$1 > 0>: Nat<n ∈ tagged> { … }               // pre + post, $n refs
@theorem fun addComm(a: Nat, b: Nat): Null<a + b = b + a> { #ring[a + b = b + a] }
@opaque fun myMem(a: Set, b: Set): Bool                      // no body
@root fun strConcat(a: Str, b: Str): Str                     // host-implemented (trusted modules only)
@diverges fun forever(step: IO[Null]): IO[Null] = do { … }   // may not terminate
fun Box.add(n: Nat)<self : Box ∧ n > 0>: Nat<n + 1 > 0> = n + 1   // extension method
fun List[T].map[T, U](f: (T) => U): List[U]< … > { … }        // generic extension (stdlib)
```

Forms and annotations:

| Element | Meaning |
|---|---|
| `fun A.f(…)` (receiver before the dot) | **Extension function** on type `A`. Inside, `self` is the receiver. `fun A, B.f(…)` adds *context receivers* bound as `self`, `self2`, `self3`, … (first dispatches). Missing context receiver where required → `E-MISSING-CONTEXT-RECEIVER`; `self` outside an extension → `E-SELF-OUTSIDE-EXTENSION`. |
| `= expr` body | Expression body. |
| `:> { … }` body | Block body introduced by `:>` (statements, §9). Plain `{ … }` after the signature is also accepted as a block body in the fun-decl parser (both spellings occur in stdlib/conformance). |
| (no body) | Abstract/opaque signature — legal only with `@opaque` (or `@root`); calling an opaque function at runtime throws in JS (§7). |
| `@theorem` | Proof-only function: body is a proof; the whole declaration is **erased** by the backend. Return type is conventionally `Null<P>` where `P` is the proved statement. A `@theorem` whose conclusion is not provable from facts is `E-CANNOT-PROVE`/`E-STRATEGY-FAIL` like any obligation. |
| `@opaque` | No body, no δ-unfolding in the prover, runtime stub that throws. |
| `@root` | Host primitive. Legal **only** in trusted modules (mount named `stdlib`); elsewhere `E-ROOT-NOT-TRUSTED`. Implemented by the backend’s `__root` registry; a missing implementation is a *backend* build failure, not a frontend error. |
| `@diverges` | May-not-terminate escape hatch. Pure functions calling a `@diverges` function are rejected (`E-DIVERGES-CALLED-FROM-PURE`, propagated through the call graph). Intended for `IO` loops (stdlib `forever`/`whileIO`). |
| member type params `fun T.m[U](…)` / `fun m[T](…)` | Genericity on the function itself (rank-1, §4.5). Extension members may declare their own params: `fun List[T].filter[T](…)`. |
| `has_errors` (internal) | If statement-level recovery skipped part of the body during parsing, lowering is skipped for that function to avoid cascaded diagnostics (§10). |

Local functions: a `fun` declaration may also appear as a *statement* inside
a block. It is hoisted within that block, may be recursive/mutually recursive
(structural-termination-checked like top-level ones), and captures lexically.
Local function contracts are supported (`local-function-contract` cases).

### 3.5 `axiom`, `def`, `defset`

```subl
axiom 1 + 1 = 2
axiom ∀ x. (x : Set) → myMem(x, myEmpty()) = False
def mySelfEq(a: Set) = (a = a)                    // named proposition (alias)
defset myApproxRestrict(h: Set, n: Set) = { x ∈ h | (∃ m, v. … ∧ x = myOPair(m, v) ∧ …) }
```

- Top-level `axiom P` adds `P` as a fact for the whole compilation
  (module-visibility rules apply). Auditable via `subl-frontend axioms`
  (top-level only — see the blind spot in `01-…` §1.5).
- In-body `axiom P` (statement) assumes `P` locally: it closes any goal
  that `P` matches and adds `P` to facts, with **no proof**. This is how
  stdlib’s unproven container postconditions are currently asserted — treat
  such code as assumptions, not theorems (`08-…` §6).
- `def p(params) = prop` declares a proposition abbreviation. Using
  `p<args>` in prop position unfolds to the body; the lowerer registers
  intro/elim definition facts automatically. `def p(params)` with no body
  declares an *atomic* (uninterpreted) proposition. Name clashes with
  existing bindings → `E-DEF-NAME-CLASH`.
- `defset f(params) = { x ∈ s | P }` defines a set by membership
  characterisation; `E-DEFSET-NO-MEMBERSHIP` if the characterisation is
  malformed. `foundations/recur.subl` uses this for its separating sets.

### 3.6 Annotations not to confuse

`@opaque` can precede `type`/`struct`/`fun`. `@impure` and `@mut` are
lexed keywords with no current semantic role in lowering — do not build on
them. There is no visibility modifier syntax: visibility is module-based
(qualified names `stdlib::listLength(x)`, `module.sub::f(x)`; `::` joiner).

## 2.4 The type system

Types are interned in `TypeTable` (`subl-ir/src/types.rs`); the first eight
entries are always the primitives in fixed order
`Nat, Int, Rat, Str, Bool, Null, Any, Nothing`, so `TypeId`s are
deterministic. IR type forms (`Type` enum): `Prim`, `Named{def,args}`,
`Tuple`, `App` (higher-kinded application — represented, but rejected at the
surface, §4.5), `Forall`, `Union`, `Fun`, `Io`, `Param(u32)`, `Contract`,
`Dict` (hidden witness dictionary parameter).

### 4.1 Primitive types and the numeric tower

| Type | Meaning | Backend representation |
|---|---|---|
| `Nat` | non-negative integers | BigInt (≥ 0 by construction/typing) |
| `Int` | signed integers | BigInt |
| `Rat` | exact rationals `num/den` | BigInt if integral, else `{__rat:true,n,d}` normalised object |
| `Str` | Unicode strings | JS string (`strLength` counts UTF-16 code units — `s.length`; note) |
| `Bool` | `True`/`False` | JS boolean |
| `Null` | unit / “no value” | JS `null` (structurally: `Null` value) |
| `Any` | **top**: every value is an `Any`; no operation without narrowing | erased |
| `Nothing` | **bottom**: no values; subtype of everything | — (uninhabited) |

Subtyping primitives: `Nat <: Int <: Rat`, everything `<: Any`,
`Nothing <: everything`. Division `/` is *context-sensitive*: in a `Rat`
expectation (the default for a bare `3 / 2`) it yields the rational `3/2`;
in a `Nat`/`Int` expectation it is integer division (`lower.rs`
`nat_literal_for_type`/binary-op typing; `modNat` in stdlib relies on the
Nat behaviour). This is implemented by expected-type-directed typing of
`BinOp::Div`, not by overloading.

Unary minus on a `Nat`-typed expression: allowed syntactically; the result
type follows the operand rules of the binary-op checker (a `Nat` context
cannot silently wrap — mismatches surface as `E-TYPE-MISMATCH`).

### 4.2 Named types, structs, unions, aliases

- `Named{def,args}` covers structs, union *names* (`List[T]` as a whole),
  aliases (expanded during lowering), traits used as types (`Container[Nat]`
  as a parameter type), and generic instantiations.
- A union-typed value’s subtype relation goes through its members (see
  `is_subtype_with`): `Cons[Int] <: List[Int]`, `List[Nat] <: List[Int]`
  iff the member-wise checks pass with the union’s parameter substitution.
- Aliases are transparent (expanded), not nominal.
- Structs are nominal: `Point <: Point` only (plus `Any`).

### 4.3 Union *types* in type position

Since SINGLE-EXPR D-S10, `A | B` is also accepted directly in type position
(`TypeKindAst::Union`), e.g. `fun f(x: Int | Str): …` and function-type
parameters. Such unions are **normalised** by `normalize_union`:
flatten nested unions → drop `Nothing` → if `Any` present the result is
`Any` → sort/dedup by `TypeId` → drop any member that is a subtype of
another kept member (`Nat | Int` normalises to `Int`) → single member
collapses, empty becomes `Nothing`. Normalisation is what makes
`is_subtype` cheap and deterministic.

### 4.4 Tuples

- Type: `(A, B, …)` with ≥ 2 components (`Tuple(Vec<TypeId>)`; singleton
  “tuples” are just parenthesised expressions, 0-ary is `Null`).
- Value: `(a, b, …)`; access `p.0`? — no: tuple access is by index
  expression form in HIR (`TupleIndex`). Destructuring binds positionally
  (§8.3). Arity errors: `E-TUPLE-ARITY` (value), `E-DESTRUCTURE-ARITY`.
- Tuple subtyping is component-wise (covariant, same arity).

### 4.5 Generics (rank-1 prenex only — by design)

- Type parameters: `[T]`, `[T: Bound]`, `[T, U]`, with optional constraint
  arguments referencing earlier parameters (`[T, U: PairOf[T]]`-style is
  constrained via the constraint’s own args).
- Kinds (`Kind::{Type, Constructor, Prop}`) exist in the IR (`TypeParamDef`),
  but the *surface* checker rejects both of the following, once per file
  (`report_rankn` / `report_hkt` in `parser.rs`):
  - writing an explicit `forall [T] (T) => T` type — in any position, not
    merely nested — → `E-RANK-N-UNSUPPORTED`. Conformance cases
    `forall-implicit`, `forall-value`, `forall-rank2`, `generic-lambda-rank2`
    all pin this exact code, even though the parser still builds a
    `Type::Forall` node and lowering has instantiation machinery for it;
  - higher-kinded parameters/applications `F[_]`, `F[A]` where `F` is a
    type-constructor parameter → `E-HKT-UNSUPPORTED` (cases `hkt-*`,
    `functor-map`, `forall-hkt`).
- What *is* supported: ordinary prenex generic functions/structs/unions/
  traits (the `forall` is implicit in the binder `[T]`, never written);
  explicit instantiation `identity[Nat](x)`; inference from arguments and
  from the expected type (bidirectional, §4.7); generic lambdas
  `{ [T] x: T => x }` (case `generic-lambda`, which *passes*); member-level
  type parameters on trait members and extensions. Note the lambda spelling
  is `{ [T] x: T => x }` — square-bracket type params before the parameter
  list, no parentheses around the single parameter.
- A plain function type `(A) => B` is monomorphic. Internally a generic
  function’s type is `Type::Forall` and assigning it to a monomorphic slot
  instantiates at the expected type (HIR `Inst` node); failure to infer →
  `E-CANNOT-INFER`. Do not *write* `forall …` types yourself — that is the
  rejected form above.

### 4.6 Function types and contract types

```subl
(Nat) => Nat
(Nat, Str) => Bool
() => Nat                          (zero-param function; coerces to IO[Top] when the return fits)
(Nat)<$1 > 0> => Nat<$ > 0>          (contract-carrying function type)
forall [T] (T) => T                 (parses, but E-RANK-N-UNSUPPORTED at the surface)
```

- `Fun{params, ret}`; a leading contract `<pre>` and a postcondition on the
  return type `<post>` are stored as a separate interned `ContractDef`
  referenced by `Type::Contract{base, contract}`. The surface spellings are:
  the `<…>` *before* `=>` is the precondition (a prop over `$1..$n`,
  §6 of `03-…`), the `<…>` after the return type is the postcondition
  (over `$`, `$1..`).
- Subtyping for `Fun`: parameters contravariant, return covariant.
- Subtyping for `Contract`: base types must be subtypes *and* contracts
  compatible (`contracts_compatible`: same #pre/#post, props equal modulo
  spans, in order). A `Contract` type is a subtype of its bare base; the
  converse is false. This is how a function value passed where a contracted
  function type is expected gets its contract enforced at the call site
  (`contract-function-type-*`, `constrained-function-value-*` cases).
- `IO[T]` is `Type::Io(inner)`, covariant in `T`. A zero-parameter function
  whose return is a subtype of `T` coerces to `IO[T]` (HIR `Pure` wrapping
  an `Apply`) — `pure subsumption into IO`.

### 4.7 Inference sketch (what the lowerer actually does)

Bidirectional, expected-type-first (`expr_expected`):

1. Elaborate against the expected type when one is known (literals get the
   expected numeric type: `3` can be `Nat`/`Int`/`Rat`; `/` follows suit;
   lambdas get parameter types from the expected function type).
2. For calls: unify the declared result with the expected type first, then
   infer type arguments from explicit args / expected result; still-free
   parameters default by *variance* (covariant → `Nothing`, contravariant →
   `Any`, invariant → `E-CANNOT-INFER` if genuinely unconstrained —
   `default_missing_type_params`).
3. Coerce (`coerce`): exact → as-is; `Forall` instantiation; trait upcast
   (`ToTrait` witness construction, §5.3); `Fun()->IO` as above; subtype →
   as-is (implicit upcast covers arguments, `var` initialisers, returns,
   `if`/`when` branches); otherwise `E-TYPE-MISMATCH` with actual/expected
   labels. Annotating a binding `var x: Int | Str = 3` upcasts the literal.
4. `var x <- action` (IO bind) requires an `IO[_]` action (`E-IO-EXPECTED`
   otherwise) and binds the inner value.

Flow narrowing: after `is Ctor(…)` tests and `if (x is T)`, the scrutinee
variable’s type in the branch is the narrowed member type (`locals` is
replaced for the branch and restored after — `lower_if_is`/`lower_is_expr`);
bindings made *outside* such a test are `E-IS-BINDINGS-OUTSIDE-IF`.
Exhaustiveness is checked (§8.4 → `E-NOT-EXHAUSTIVE`).

## 2.5 Traits, witnesses, extensions (surface view)

```subl
trait Container[T] { fun get(): T }
struct Number(value: Nat)
fun Number.get(): Nat = 5
fun use(c: Container[Nat]): Nat = c.get()     // "generic-trait-type" case
```

- To pass `Number` where `Container[Nat]` is expected, lowering looks for
  visible extensions covering *all* members (`trait_extensions`); if found
  it builds a `ToTrait` (value + trait def + extension `DefId`s) — at
  runtime a thin wrapper object carrying `__dict`.
- Calling `c.get()` through a trait value dispatches via the dictionary
  (`DictCall` / `MethodCall` with `MethodResolution::Trait`).
- Generic calls with a `[T: Bound]` parameter construct the dictionary at
  the call site (`build_dict_arg`) and forward it into the callee; a
  sub-trait dictionary forwards to parents (`parent_args`).
- Extension methods on a concrete type (`x.m(…)`) resolve to
  `MethodResolution::Extension(def)`; ambiguity between two visible
  extensions → `E-AMBIGUOUS-EXTENSION`. Extensions are *lexical*: they must
  be in scope (top-level in a visible module, or local in a block). There is
  no global instance registry — importing a module in a project is what
  brings its extensions into scope (subject to module visibility).
- Witness contract check: when a dictionary is built, each member’s
  contract is compared against the trait member’s (`check_witness_contract`
  → `E-WITNESS-CONTRACT`).
- `is Trait` at runtime tests for witness members on the value’s dictionary.

## 2.6 Expressions

### 6.1 Atoms and literals

```text
"str"  42  1.5  True  False  Null
name            -- variable or nullary constructor/function reference
name(args)      -- call (function or constructor), optional type args: f[T](x)
name[T]         -- explicit instantiation / fun-ref
(x)             -- grouping
(a, b, …)       -- tuple (≥ 2)
{ … }           -- block / lambda (§9, §6.5)
$  $3           -- contract/self references (§6 of 03-…) — error outside contracts
```

Names may be qualified: `stdlib::listLength(xs)`, `a.b::f(x)`. A `.`
followed directly (no spaces around? — the parser’s `stop_at_dot` mode is
context-sensitive for qualified tails) continues a qualified name in the
contexts where the parser expects one; plain `x.field` is field access.
Modules qualify with `::` (`E-QUALIFIED-DOT` when the wrong joiner is used).

### 6.2 Operators and precedence (verified)

Binary precedence (`peek_binop`, higher binds tighter; all left-associative
via `precedence + 1` recursion):

| Prec | Operators | IR `BinOp` |
|---|---|---|
| 6 | `*` `/` `%` | `Mul Div Mod` |
| 5 | `+` `-` | `Add Sub` |
| 4 | `<` `<=` `>` `>=` (`≤` `≥`) and `is`, `..` (range) | `Lt Le Gt Ge`, `Is`, `Range` |
| 3 | `==` `!=` (`≠`) | `Eq Ne` |
| 2 | `&&` | `And` |
| 1 | `\|\|` | `Or` |

Unary (binds tighter than all binary, right-associative): `-x` (`Neg`),
`!p` (`Not`). Postfix (tightest): calls `f(…)`, type args `f[T]`, field
`x.f`, method `x.m(…)`, index `x[i]`, trailing lambda `x.m { … }` / `f(…) { … }`
(Kotlin-style, §6.5).

`is` details: `x is Ctor(a, b)` (type test + field bindings — the bindings
are the smart-cast), `x is (a, b)` (tuple test), `x is True` (desugars to
`x == True` in the parser), `x is 3` / `x is "s"` literal tests via patterns.
`..` range: `start..end` is *inclusive both ends*, typed `List[Nat]`-bound
(start/end must be `Nat`-compatible; lowering materialises the list —
`lower_range`). `1..10` is the canonical spelling.

Equality/comparison typing: `==`/`!=` require compatible operand types
(otherwise `E-TYPE-MISMATCH`); `<` etc. require ordered numeric (`Nat`/
`Int`/`Rat`) or `Str` operands per the binop checker; `&&`/`||`/`!` require
`Bool` operands. Short-circuiting is *not* promised by the type system —
the backend emits JS `&&`/`||` (short-circuit), so rely on it only via the
generated semantics, and never put `IO` actions expecting evaluation order
inside a boolean operand outside a `do` block.

### 6.3 Contracted return types: `T<P>` and `Null<P>`

After any return type, `<P>` attaches a postcondition. `Null<P>` is the
idiom for proof-only functions and lemma-shaped results: the value is unit,
the meaning is “`P` holds after this call”. Structs may also carry `<P>`
(§3.1). Multiple postconditions are comma-separated inside one `<>`
(stdlib `filter` has four) or repeated — lowering flattens `∧` and lists
into the postcondition vector; *each* conjunct becomes its own obligation
and its own exported fact.

### 6.4 `if`, `when` (value-level)

```subl
if (keep(h)) Cons(h, t) else Nil
when (xs) {
    Nil -> 0
    is Cons(h, t) -> 1 + listLength(t)
}
```

- `if (cond) a else b` — `else` optional; without `else` the type is the
  branch type widened with `Null` (statement `if`). Branches unify/upcast
  to the expected type.
- `when (scrutinee) { arms }` is the pattern match (§8). The parser also
  accepts the `when[P] { P -> {…} }` *proof* form in statement position
  (§9.4) — distinguished by position and by the arms’ shape.

### 6.5 Lambdas

```subl
{ x => x + 1 }                       // inferred params (expected type required)
{ x: Nat, y: Nat => x + y }          // explicit types (may be omitted if inferable)
{ [T] (x: T) => x }                  // rank-1 generic lambda
{ 7 }                                // zero-arg lambda body in expected () => T position
xs.filter { $ != 0 }                 // trailing lambda: implicit `$` or zero params
f(x) { … }                           // trailing lambda after a call
```

Parser forms (`Lambda{type_params, params: Option<…>, body}`): `params=None`
is the implicit form `{ expr }` — zero parameters, or one implicit `$` when
the expected type is a one-parameter function. `->` after a param list is
the empty-arrow spelling that produces `E-LAMBDA-EMPTY-ARROW` when misused
(`() -> {}`-style); a `{…}` directly after `->` where a *block* was meant
parses as a zero-arg lambda and warns `W-ARROW-BLOCK` (§9.2 note). Untyped
lambda params without a usable expected type → `E-CANNOT-INFER` /
`E-LAMBDA-PARAM-TYPE`; duplicate param names → `E-DUPLICATE-BINDING`;
destructuring lambda params are supported under restrictions
(`lambda-destructure-*` cases: types on destructured components are
*rejected* — `E-DESTRUCTURE-TYPE` — in lambda position, allowed in `var`).

Lambda companions: a lambda passed *directly* to a call whose parameter has
a contract gets an auto-generated companion name (`$<method>` style) and
the contract is composed with the container’s postcondition — this is the
“context” mechanism behind `xs.filter { … }` proofs (`register_lambda_companion`).
`$` inside such a lambda body is the implicit parameter, *not* the
postcondition `$`; `$1` inside a lambda body is `E-PARAM-REF-OUTSIDE-CONTRACT`
(yes, this has bitten examples before — see `11-…` §3).

### 6.6 Calls, method calls, fields, indexing

```text
f(a, b)        f[T](x)        Ctor(a)          x.f          x.m(a)        xs[i]
"a".length     (qualified) mod::f(x)
```

Resolution (lowering `lower_call`/`lower_method_call`): plain name →
function/constructor/local/builtin; `x.m(…)` → extension method on `x`’s
type, else trait member via dictionary, else `E-UNKNOWN-METHOD`; `x.f` →
struct field (or `E-UNKNOWN-FIELD`); `xs[i]` → container index (lists:
`Nat` index; wrong shapes → `E-TYPE-MISMATCH`). Wrong argument count →
`E-ARITY`; type-argument count → `E-GENERIC-ARITY`; calling a non-function
→ `E-NOT-CALLABLE`. First-class function references: a bare generic name in
value position (`var f: (Nat) => Nat = identity`) elaborates as `FunRef`.

`with`: `x with { … }` (and the `returns_receiver` variant) exists in AST/HIR
(`With{receiver, body, returns_receiver}`) for receiver-scoped bodies;
`self` refers to the receiver inside. Prefer it only where existing code
does — plain blocks + explicit receiver are the common style.

### 6.7 `do` blocks and `IO` (value level)

```subl
fun main(): IO[Null] = do {
    var line <- readLine()        // wait — see below
    print(line)
}
```

Correction to a common misreading: IO sequencing uses `do` blocks where
each action statement is *chained* (`Then` in HIR). Bare IO-valued
statements inside `do` are sequenced in order; discarding needs care
(`io-block-discard` case). The binding form is:

```subl
do {
    var x <- action()     // bind: run action, bind its result (StmtAst::Var{bind:true})
    expr                  // value of the block
}
```

If an `IO[T]` statement appears in a plain (non-`do`) block and is not the
block’s value, lowering warns `W-UNUSED-IO` (“…will not be executed; use
`do`”). `return`/`apply`/`run` keywords exist for the IO combinator surface
(`apply` as an expression is the parser’s form for effectful application in
some stdlib idioms) — the canonical user-level IO surface is: `IO[T]`
values constructed purely (`print`, `ioPure`, file/network `@root`s),
sequenced/bound with `do`, and executed exactly once, at the top, by the
host (`07-…` §4). A pure function receiving an `IO[T]` parameter may only
pass it along, bind it in `do`, or hand it to combinators (`par2`, `race2`,
`ioTimeout`, … in `stdlib/core.subl`).

## 2.7 Propositions (syntax level)

Props appear after `<…>` (contracts), in `axiom`/`def`/`∴`/`#strat[P]`, and
as `when[P]` scrutinees. Grammar skeleton (parser `parse_prop*`, precedence
low→high: `↔` < `→` < `∨` < `∧` < `¬`/atoms; `¬` canonical spelling `¬<P>`,
`¬(P)`/`¬P` accepted):

```text
prop := propIff
propIff := propImplies ("↔" propImplies)*
propImplies := propOr ("→" propImplies)?          // right-assoc
propOr  := propAnd ("∨" propAnd)*
propAnd := propNot ("∧" propNot)*
propNot := "¬" ("<prop>" | propNot) | propAtom
propAtom :=
    "True" | "False" | "⊤" | "⊥"
  | term relop term                  // =, ≠, <, ≤, >, ≥  (Rel)
  | term "∈" term                    // membership (In) — lowered by container type
  | term ":" typeRef                 // TypeOf  (written "(x : T)" in quantifiers)
  | term ":" "#" typeRef             // HasCode — type-code membership (foundations)
  | name "<" termArgs ">"            // Custom / Companion (angle application!)
  | name "(" termArgs ")"            // bare atom / Bool-valued call as prop
  | "(" prop ")"
  | "∀" name "." prop                // ForallProp (untyped) — prefer typed form ↓
  | "∀" name "." "(" name ":" typeRef ")" "→" prop   // Forall (typed, canonical)
  | "∃" name "." "(" name ":" typeRef ")" "∧" prop   // Exists (typed, canonical)
  | "∃!" name "." prop               // ExistsUnique
  | "∃" name "=" term "," … "." prop // witness statement (statement position)
```

Quantifier typing is mandatory in practice: `∀ x : T. P` is rejected with
`E-QUANTIFIER-TYPE` — write `∀ x. (x : T) → P`. `∃!` without a usable body
is `E-QUANTIFIER-UNIQUE`. `∀@P. P ∨ ¬P` (prop-schemas, `ForallProp` with the
`@` marker) is the LEM schema used by foundations. Terms inside props are
the expression grammar restricted to a term subset (`parse_prop_expr`:
literals, vars, calls, fields, arithmetic — no statements, no `IO`).

`x ∈ a` lowers by the *container type* of `a`: `Set` → `myMem(x, a)`-style
predicate (whatever the container provides), `List[T]` → `listMem(x, a)`.
If the container has no membership lowering, `E-IN-UNSUPPORTED`. Custom
infix `Op` symbols (e.g. a project `∈`-like operator) parse as props and
lower to `Custom{name,args}` only when a matching predicate/`def` exists
(`custom-prop-infix` vs `custom-prop-infix-fail` cases).

Angle application `p<a, b>` is central (details `03-…` §5): for a
Bool-valued predicate function with no contracts it means
`p(a, b) = True`; for a contracted function it means the companion
“`p(a,b)` satisfies its contract”; for a `def` alias it means the alias
body. The parser requires the `<` to be *adjacent* to the name
(`next.span.start == name_span.end`) for the angle form.

## 2.8 Patterns and `when`

```subl
when (xs) {
    Nil -> 0
    is Cons(h, t) -> 1 + listLength(t)
}
when (b) {
    True -> "yes"
    False -> "no"
}
when (x) {
    is Some(v) if v > 0 -> v      // guard
    _ -> 0                        // wildcard / else
}
```

Pattern forms (`PatternAst` → HIR `Pattern`): `_` (wild, also spelled
`else`), a name (bind — unless it resolves to a singleton constructor, in
which case it is a constructor test `Ctor(def)`), `is Name(p1, p2)` (type
test + field bindings; `is (a, b)` tuple test; `is T` bare type test),
literals `42`, `"s"`, `True`/`False`. Guards (`if expr`) are allowed.
Rules:

- Exhaustiveness over the scrutinee type is checked (`E-NOT-EXHAUSTIVE`);
  duplicate bindings in one pattern → `E-DUPLICATE-PATTERN-BINDING`;
  arity of constructor fields → `E-PATTERN-ARITY`; pattern vs scrutinee
  type → `E-PATTERN-TYPE`.
- `is Ctor(…)` in expression position (outside `when`) is the smart-cast
  operator of §6.2; the same token sequence in pattern position binds.
- Bindings from `is` patterns are branch-local and restore the outer
  variable types afterwards.
- For `Bool` scrutinees both arms are required (or a wildcard):
  `bool-when-exhaustive` / `-fail` cases.

## 2.9 Blocks, statements, and proof statements

A block `{ stmt* expr? }` is an expression whose value is its last
expression statement (or `Null` if none). Statements (parser `StmtAst`):

| Statement | Spelling | Effect |
|---|---|---|
| `Var` | `var x = e` · `var x: T = e` · `var x <- io` · `var (a, b) = e` | bind (immutable; `mut` keyword reserved, unused). Destructuring types restricted (§6.5). |
| `Expr` | `e` | expression statement (value discarded except last) |
| `Fun` | `fun …` | local function declaration (hoisted in block) |
| `Axiom` | `axiom P` | assume `P` (adds fact, no proof) |
| `Assert` | `∴ P` | require `P` provable now; on success adds `P` as fact. Failure → `E-CANNOT-PROVE`. |
| `Prove` | `∵ P` proof form (parser `parse_because_statement`: `∵ form … ∴ conclusion` family) | structured prove statement with premises → `ProofIf`-style HIR |
| `IfProof` | `if[P] { … } else { … }` | proof-level if: branches assume `P` / `¬P`; common facts (intersection of branch facts minus outer) escape |
| `WhenProof` | `when[P] { A -> {…} B -> {…} }` | proof-level case split on props; same common-facts rule. Empty intersection → warning `W-NO-COMMON-PROP`. |
| `Strategy` | `#name[P]` / `#name[P @n]` | close the current goal with a strategy (§7 of `03-…`); `@n` selects the n-th occurrence for `rw` |
| `Witness` | `∃ a = 1, b = 2 . P` | existential witness: prove `P[a:=1, b:=2]`, then `∃…P` becomes a fact |
| `Obtain` | `obtain x from ∃y. (y:T) ∧ P(y) proving Q with { … }` | existential elimination (§7.5 of `03-…`); errors `E-OBTAIN-*` |

Also SINGLE-EXPR block spellings (expressions, parseable anywhere a block is):

```text
{ a = 1, b = 2 => body }                 // BindBlock → sequential var bindings
{ p by { proof stmts } => body }         // ByBlock: prove p, then body with p in scope
{ ∃ x, y . P(x, y) => Q }                // ExistsElim (obtain as expression)
```

Statement-or-expression disambiguation in blocks is by leading token
(`var`, `fun`, `axiom`, `#`, `∵`, `∴`, `∃`, `obtain`, `if [`/`when [` …
vs expression starts). Newlines separate statements; a trailing `;` is
accepted as a separator. `W-ARROW-BLOCK` fires when `-> {…}` was parsed as a
lambda where a non-function type was expected — the fix is `:> {…}`.

`:>` as the fun-body introducer: `fun f(): T :> { stmts }`. In `when` arms,
`pattern :> { … }` is the block-arm spelling; `pattern -> { … }` is a
zero-arg lambda value (hence the warning above).

## 2.10 Consolidated grammar (EBNF skeleton)

```ebnf
program      := decl*
decl         := structDecl | unionDecl | aliasDecl | traitDecl
              | funDecl | defDecl | defsetDecl | axiomDecl
structDecl   := ["@opaque"] "struct" IDENT [typeParams] ["(" fieldList ")"] [contract]
fieldList    := field ("," field)*        field := IDENT ":" type
unionDecl    := "type" IDENT [typeParams] "=" type ("|" type)+
aliasDecl    := "type" IDENT [typeParams] "=" type
traitDecl    := "trait" IDENT [typeParams] ["(" typeList ")"] "{" funSig* "}"
funSig       := "fun" IDENT [typeParams] "(" params ")" ":" type [contract] [contract]
funDecl      := annotation* "fun" [typeList "."] IDENT [typeParams]
                "(" params ")" [contractInfo] ":" type [contract] body?
contractInfo := "<" propList ">"          (* precondition; mul. props allowed *)
contract     := "<" propList ">"          (* postcondition on the return type *)
body         := "=" expr | ":>" block | block
annotation   := "@theorem" | "@opaque" | "@root" | "@diverges"
params       := param ("," param)*        param := IDENT ":" type
typeParams   := "[" typeParam ("," typeParam)* "]"
typeParam    := IDENT [":" IDENT [typeArgs]]
type         := "IO" "[" type "]" | typeUnion
typeUnion    := typeAtom ("|" typeAtom)*
typeAtom     := prim | tupleType | funType | forallType | namedType
funType      := "(" [typeList] ")" [contractInfo] "=>" type [contract]
forallType   := "forall" typeParams typeAtom
tupleType    := "(" type "," type ("," type)* ")"
namedType    := qname [typeArgs]        typeArgs := "[" typeList "]"
expr         := orExpr
orExpr       := andExpr ("||" andExpr)*
andExpr      := eqExpr ("&&" eqExpr)*
eqExpr       := cmpExpr (("==" | "!=") cmpExpr)*
cmpExpr      := addExpr (("<"|"<="|">"|">=") addExpr)*
addExpr      := mulExpr (("+"|"-") mulExpr)*   (* plus: is-expr, range at prec 4 *)
mulExpr      := unary (("*"|"/"|"%") unary)*
unary        := ("-" | "!") unary | postfix
postfix      := primary (call | typeArgs | "." IDENT | "[" expr "]" | trailingLambda)*
primary      := literal | IDENT | "(" expr ")" | tuple | block | lambda
              | "if" "(" expr ")" expr ["else" expr]
              | "when" "(" expr ")" "{" arm* "}"
              | "do" block | qualifiedCall | "$" | "$" INT
arm          := pattern ["if" expr] (":>" block | "->" expr | "=>" expr)
pattern      := "_" | IDENT | "is" IDENT "(" bindList ")" | "is" "(" bindList ")"
              | literal
block        := "{" stmt* [expr] "}"
stmt         := varDecl | localFun | axiomStmt | assertStmt | strategyStmt
              | witnessStmt | obtainStmt | ifProof | whenProof | exprStmt
lambda       := "{" [lambdaParams "=>"] expr "}" | primary trailingLambda
prop         := (* §2.7 *)
```

This skeleton is faithful to the parser’s structure but elides contextual
quirks (qualified-name adjacency for `<`, `stop_at_dot` mode, the
`is`-target grammar). When in doubt, the parser is the spec: `parser.rs`
function names map 1:1 onto the nonterminals above (`parse_prop_iff`,
`parse_binary`, `parse_postfix`, …).

## 2.11 Source-file conventions

- File extension `.subl` (declarations) or `.subs` (script: top-level
  statements allowed). Both compile through the same pipeline.
- The common program shape: library declarations first, then
  `fun main(): IO[Null] = do { … }`. Library projects (stdlib, foundations)
  have no `main` — they are checked with `check` only.
- Import = project structure. There is no `import` keyword: another module’s
  declarations are referenced by qualified name and become visible per
  module-visibility rules (`08-…` §2). Single-file programs that need the
  stdlib must be projects with a `mount stdlib …` line.
