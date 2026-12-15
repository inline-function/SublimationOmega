# 4. Type checking and diagnostics

`crates/subl-frontend/src/lower.rs` (~15,278 lines) is the whole semantic
pipeline after parsing: name resolution, type construction, bidirectional
inference, subtyping/unification, trait-witness satisfaction, contract
obligation generation, proof dispatch, exhaustiveness, and HIR emission.
`terminate.rs` runs after it. This chapter explains how checking is
organised and then catalogues **every** diagnostic code the compiler can
emit.

## 4.1 The pipeline inside lowering

`lower(source_hash, sources, syntax, ast, modules, trusted, kernel_modules, diags)`
→ `IrFile`. Passes (mirroring the code structure in `lower_inner`):

1. **Pass 0 — register type names** (`type_names`, `struct_ids`, …) so forward
   references work; recognise `type Bool = True | False` as primitive.
2. **Register declarations**: structs/unions/aliases/traits (duplicate →
   `E-DUPLICATE-DEF`, alias cycles → `E-ALIAS-CYCLE`), functions into
   symbols with mangled names, `def`/`defset`, axioms.
3. **Function signatures**: resolve parameter/return types, contracts
   (pre/post props), register Nat-returning functions, register δ-rules for
   non-opaque definitions (`prove2::register_def`).
4. **Bodies**, one function at a time (`lower_function`), with a facts
   vector, local scopes, contract scopes and companion scopes. Each body
   produces HIR expressions plus obligations. Local functions are hoisted
   and lowered in place (`hoist_local_function` / `lower_local_function`).
5. **Postcondition check** (`check_post_body`): for every post conjunct,
   an obligation is attempted after the body. It can be closed by facts the
   body established (strategies, `∴`, final value natural facts) or by the
   Auto prover as a last resort.
6. **Exhaustiveness** of `when` (per scrutinee type) → `E-NOT-EXHAUSTIVE`.
7. **Termination** (`terminate::check`) over the whole HIR call graph →
   `E-NOT-TERMINATING` / `E-DIVERGES-CALLED-FROM-PURE`.
8. **Entry point**: find `main`, set `header.entry`, mark its `FunKind::Main`.

Diagnostics are accumulated (`Vec<Diagnostic>` in `IrFile.diags`) and
rendered by the CLI (`Error[CODE]: message` + `--> path:line:col` + notes).
Recovery is deliberate: a bad declaration produces an error HIR node so
later errors do not cascade; a function with parser recovery errors is not
lowered at all.

## 4.2 Typing rules in one page

- Literals are typed by the expected type when given (`3` may be
  `Nat`/`Int`/`Rat`), else default numerics apply (`Nat` for integer
  literals, `Rat` for decimal literals, `Str`, `Bool`, `Null`).
- Names resolve through local scopes → function/constructor symbols →
  builtins (`print`, `toStr`) → error (`E-NAME-UNKNOWN` /
  `E-UNBOUND-NAME` / `E-TYPE-UNKNOWN` depending on namespace).
- Calls check arity (`E-ARITY`), type-argument count (`E-GENERIC-ARITY`),
  instantiate generics, coerce arguments, and build trait dictionaries
  where a constrained parameter is required.
- Every coercion goes through `coerce` → `is_subtype` (§4.3) with
  `E-TYPE-MISMATCH` on failure, except trait satisfaction which reports the
  more specific `E-TRAIT-NOT-SATISFIED`.
- Blocks sequence statements; the last expression is the value; `IO`
  statements in non-`do` blocks warn `W-UNUSED-IO`; `do` blocks chain them.
- `if`/`when` unify branch types (upcast to expected if possible, else
  `E-TYPE-MISMATCH` “`if` 两个分支类型不一致”).
- `var x <- io` requires `IO[T]` (`E-IO-EXPECTED`).

## 4.3 Subtyping, variance, unification (verified)

`is_subtype` (`lower.rs:13748`) is a structural, substitution-aware check
(`is_subtype_with`):

| actual \ expected | Rule |
|---|---|
| identical `TypeId` | yes |
| `Nat` → `Int`, `Nat` → `Rat`, `Int` → `Rat` | numeric tower |
| any → `Any` | yes (top) |
| `Nothing` → any | yes (bottom) |
| `IO[A]` → `IO[B]` | covariant (`A <: B`) |
| `Fun[a...] → Fun[b...]` | parameters **contravariant**, return **covariant** |
| tuple `(A1,…)` → `(B1,…)` | component-wise, same arity |
| union actual → anything | every member must be a subtype |
| anything → union expected | some expected member suffices |
| union → union | every actual member fits some expected member (with parameter substitution) |
| `Named` same def | argument-wise via `args_subtype_with` using **derived variance** (`variance_of_param`, `Variance::{Covariant, Contravariant, Invariant, Neutral}`; a parameter that never occurs or occurs neutrally is treated as covariant) |
| named union type ↔ named type | expansion through union members with substitution |
| `Forall` actual vs `Forall` expected | alpha-equivalence (same arity) |
| `Forall` actual vs expected | instantiate via pattern unification, every param must be bound |
| expected `Forall`, actual not | no |
| `Contract{base,c}` → same | base subtype **and** `contracts_compatible` (same pre/post counts, props equal ignoring spans) |
| `Contract{base}` → other | falls back to base subtype |
| anything → `Contract` | no |
| `App` → `App` | function and args component-wise |

`variance_of_param` computes variance by occurrence analysis over the
definition’s fields/members (covariant in returns/fields, contravariant in
function parameters, invariant when both/neutral); `Neutral` defaults to
covariant. That is why `Box[Nat] <: Box[Int]`, `IO[List[Nat]] <:
IO[List[Int]]`, and `(Int) => Str <: (Nat) => Str` all hold while `Eq[T]`
style uses become invariant when `T` occurs in both polarities.

**Unification** (`unify`, `unify_pattern`, `unify_union_member`,
`unify_member_with_union_args`) is a one-way pattern match used for
inference: it binds `Type::Param` indices, resolves unions through members,
and returns `None` (→ inference failure) rather than guessing. Contract
props are not unified; contract *types* compare with
`contracts_compatible`.

**Union normalisation** (`normalize_union`, quoted in `02-…` §4.3) is the
canonicalising step: flatten, drop `Nothing`, absorb into `Any`, sort/dedup,
drop subtypes (`Nat | Int → Int`), collapse singleton, empty → `Nothing`.

## 4.4 Trait satisfaction (the witness path)

When a value of type `A` is expected at trait type `Tr[args]`:

1. If `A` itself is a trait: same trait → subtype check of args; sub-trait →
   dictionary forwarding (`trait_is_subtrait` walks `parents` recursively).
2. Else search visible extensions for one covering every member of `Tr`
   (`trait_extensions`); zero → `E-TRAIT-NOT-SATISFIED`, ambiguous →
   `E-AMBIGUOUS-EXTENSION`.
3. Build `ToTrait{value, trait_def, extensions}`; a `Witness` record is
   appended to `IrFile.resolutions` and `DictUse` entries when dictionaries
   are constructed for generic calls (`build_dict_arg`).
4. While checking that the extension’s signature really implements the
   member: parameter/return compatibility, contract implication
   (`check_witness_contract`) → `E-WITNESS-CONTRACT`.

Unknown trait names → `E-TRAIT-UNKNOWN`. Trait bodies may contain only
`fun` members (`E-TRAIT-MEMBER`).

## 4.5 Exhaustiveness and termination

- `E-NOT-EXHAUSTIVE`: a `when` does not cover all constructors of a union
  scrutinee or both booleans of a `Bool` scrutinee (a `_` arm covers
  everything; guards do not count towards coverage).
- Structural termination (`terminate.rs`): Tarjan SCCs of the call graph;
  every recursive edge needs a structurally smaller argument (constructor
  field, Nat predecessor, narrowed branch). Failure → `E-NOT-TERMINATING`
  with callee/argument/parameter details in the message or notes.
- `@diverges` marks a function as possibly non-terminating; calling it from
  a pure function → `E-DIVERGES-CALLED-FROM-PURE` (propagated transitively
  through the call graph).

## 4.6 The complete diagnostic catalogue

All codes are string literals in `crates/`; the message is the one the
compiler emits (Chinese primary text in most frontend diagnostics; keep
that in mind when maintaining translations). Severity is Error unless
marked **W**. Grouped by pipeline stage.

### 4.6.1 Lexer (`lexer.rs`)

| Code | Emitted when |
|---|---|
| `E-LEX-UNTERMINATED-COMMENT` | `/*` without its closing `*/` |
| `E-LEX-UNTERMINATED-STRING` | string literal ends at EOF/newline-less EOF |
| `E-LEX-BAD-NUMBER` | integer literal does not fit `u64` |

### 4.6.2 Parser (`parser.rs`) — recovery-oriented

Each of these is emitted at a specific `expect(…)` site; the parser then
recovers (skip to next declaration at top level, next statement inside a
block) and records an `Error` CST node, so several may appear for one
broken construct.

| Code | Typical cause |
|---|---|
| `E-PARSE-EXPECTED-ARROW` | arm after a pattern lacks `->` (`pattern -> body`) |
| `E-PARSE-EXPECTED-BIND-ARROW` | binding block (`{ a = 1 …`) lacks `=>` |
| `E-PARSE-EXPECTED-BLOCK` | `do` / `run` / `apply` not followed by `{` |
| `E-PARSE-EXPECTED-BODY` | function declaration lacks `=` or a body |
| `E-PARSE-EXPECTED-BY` | `{ p by … }` proof block lacks `by` |
| `E-PARSE-EXPECTED-COLON` | missing `:` (param, return type, struct field …) |
| `E-PARSE-EXPECTED-DOT` | qualified name continuation malformed |
| `E-PARSE-EXPECTED-EQ` | `type X = …`/`def … = …`/`var` initialiser lacks `=` |
| `E-PARSE-EXPECTED-EXPR` | expression expected (notes often explain a newline split) |
| `E-PARSE-EXPECTED-FATARROW` | lambda param list lacks `=>` |
| `E-PARSE-EXPECTED-FROM` | `obtain x` lacks `from` |
| `E-PARSE-EXPECTED-FUN` | trait body contains a non-`fun` member |
| `E-PARSE-EXPECTED-GT` | type/prop argument list not closed with `>` |
| `E-PARSE-EXPECTED-IDENT` | identifier expected |
| `E-PARSE-EXPECTED-IN` | `defset f(…) = { x` lacks `∈` |
| `E-PARSE-EXPECTED-LBRACE` | block expected |
| `E-PARSE-EXPECTED-LBRACKET` | type parameters `[` expected |
| `E-PARSE-EXPECTED-LPAREN` | receiver/parameter list `(` expected |
| `E-PARSE-EXPECTED-NAT` | `#rw[… @n]` occurrence is not a number |
| `E-PARSE-EXPECTED-PATTERN` | `when` arm starts without a pattern |
| `E-PARSE-EXPECTED-PIPE` | union member list malformed (missing `|`) |
| `E-PARSE-EXPECTED-PROP` | proposition expected (contract, `axiom`, `#strat[...]`, `∴`, `when[...]`) |
| `E-PARSE-EXPECTED-PROP-EXPR` | term expected inside a proposition |
| `E-PARSE-EXPECTED-PROVING` | `obtain … from …` lacks `proving` |
| `E-PARSE-EXPECTED-RBRACE` | block not closed |
| `E-PARSE-EXPECTED-RBRACKET` | type args/params not closed |
| `E-PARSE-EXPECTED-ROOT` | `@root` misapplied |
| `E-PARSE-EXPECTED-RPAREN` | parameter/argument list not closed |
| `E-PARSE-EXPECTED-SEPARATOR` | trait members / arms / statements need newline or `;` between them |
| `E-PARSE-EXPECTED-THEREFORE` | `∵` prove form lacks its `∴` conclusion |
| `E-PARSE-EXPECTED-TYPE` | type expected |
| `E-PARSE-EXPECTED-WILDCARD` | higher-kinded parameter written as anything but `F[_]` |
| `E-PARSE-EXPECTED-WITH` | `obtain … proving …` lacks `with { … }` |
| `E-PARSE-EXTRA-PIPE` | `∵` three-part form has more than one `|` |
| `E-PARSE-UNEXPECTED-TOP-LEVEL` | only declarations at top level (or junk after script statements) |

### 4.6.3 Name / type resolution (`lower.rs`)

| Code | Meaning |
|---|---|
| `E-NAME-UNKNOWN` | unknown function/constructor name (`未知函数 …`) |
| `E-UNBOUND-NAME` | unknown value name in expression position |
| `E-TYPE-UNKNOWN` | unknown type name (or `x` is not a named type where one is required) |
| `E-DUPLICATE-DEF` | two type/function definitions share a name |
| `E-ALIAS-CYCLE` | alias defined in terms of itself |
| `E-DEF-NAME-CLASH` | `def`/`defset` name collides with an existing binding |
| `E-DEFSET-NO-MEMBERSHIP` | `defset` body is not a membership characterisation |
| `E-UNION-MEMBER` | `Any`/`Nothing` (or a non-runtime-distinguishable type) as a union member |
| `E-KIND-MISMATCH` | type parameter used with the wrong kind |
| `E-GENERIC-ARITY` | wrong number of type arguments at a use site |
| `E-HKT-UNSUPPORTED` | higher-kinded type application at the surface |
| `E-RANK-N-UNSUPPORTED` | explicit `forall …` types anywhere (parser reports once per file) |
| `E-ROOT-NOT-TRUSTED` | `@root` outside a module subtree mounted as `stdlib` |
| `E-MODULE-TYPE-DUPLICATE` | (declaration of a module-level type twice; see `module-type-duplicate` conformance case) |

### 4.6.4 Type checking / inference (`lower.rs`)

| Code | Meaning |
|---|---|
| `E-TYPE-MISMATCH` | coercion failed (message names actual and expected); also `if` branch mismatch, trait argument mismatch |
| `E-CANNOT-INFER` | type parameters of a call or constrained function value cannot be inferred; annotate or use `f[T]` |
| `E-ARITY` | wrong number of value/type arguments at a call or constructor |
| `E-NOT-CALLABLE` | applied value is not a function |
| `E-TUPLE-ARITY` | tuple with fewer than 2 elements |
| `E-DESTRUCTURE-ARITY` | destructuring pattern/component count mismatch |
| `E-DESTRUCTURE-BIND` | `<-` binding cannot destructure |
| `E-DESTRUCTURE-TYPE` | destructuring a non-struct/non-tuple; also type annotations on destructured lambda params (only `var` allows them) |
| `E-DUPLICATE-BINDING` | duplicate name in one binding group (params, destructuring) |
| `E-IO-EXPECTED` | `<-` right-hand side is not `IO[T]` |
| `E-OPAQUE-NO-CONSTRUCTOR` | constructing an `@opaque` type |
| `E-OPAQUE-NO-PATTERN` | pattern-matching / case-splitting an `@opaque` type |
| `E-IS-BINDINGS-OUTSIDE-IF` | `is` bindings used outside the guarding `if` |
| `E-IS-PROP-BINDING` | `is` in a proposition tries to bind destructured variables |
| `E-WILDCARD-MISUSE` | `_` outside pattern/binding position |
| `E-QUALIFIED-DOT` | module qualification written with `.` instead of `::` |
| `E-UNKNOWN-FIELD` | field access on a type without that field |
| `E-UNKNOWN-METHOD` | method call with no extension or trait member matching |
| `E-AMBIGUOUS-EXTENSION` | more than one visible extension could satisfy the method/trait |
| `E-MISSING-CONTEXT-RECEIVER` | extension/context receiver required but not supplied |
| `E-SELF-OUTSIDE-EXTENSION` | `self` used in a non-extension function |
| `E-PATTERN-ARITY` | constructor pattern field count mismatch |
| `E-PATTERN-TYPE` | pattern incompatible with scrutinee type (literal pattern on non-numeric, field binding on non-struct `is`, …) |
| `E-DUPLICATE-PATTERN-BINDING` | the same name bound twice in one pattern |
| `E-NOT-EXHAUSTIVE` | non-exhaustive `when` |
| `E-LAMBDA-EMPTY-ARROW` | `() -> …`-style empty-arrow lambda misuse |
| `E-LAMBDA-PARAM-TYPE` | lambda parameter type missing and not inferable |
| `E-PROP-PARAM-APPLIED` | a `∀@P` prop-schema parameter applied to arguments |
| `E-TYPE-CODE-COMPLEX` | `#T` type-code position only supports simple type names |
| `E-IN-UNSUPPORTED` | `x ∈ s` where the container type has no membership lowering or an operand is not a term |

### 4.6.5 Contracts and `$` references (`lower.rs`)

| Code | Meaning |
|---|---|
| `E-PARAM-REF-INDEX` | `$0` (indices start at 1) |
| `E-PARAM-REF-ARITY` | `$n` beyond the parameter count / contract arity mismatch |
| `E-PARAM-REF-OUTSIDE-CONTRACT` | `$n` in a body outside a contract |
| `E-DOLLAR-OUTSIDE-POST` | `$` in a body when not an implicit-lambda binding |

### 4.6.6 Proving (`lower.rs` + prover outcome)

| Code | Meaning |
|---|---|
| `E-CANNOT-PROVE` | an obligation (precondition at call, postcondition, `by` block prop, theorem conclusion) could not be proved |
| `E-STRATEGY-FAIL` | a `#strategy[P]` statement ran and failed to close `P` |
| `E-STRATEGY-UNKNOWN` | `#name` not in the registry (incl. removed legacy names) |
| `E-STRATEGY-NOT-IN-PROFILE` | strategy not allowed in this module’s profile (`auto`/`blast` under `profile kernel`) |
| `E-THEOREM-NOT-FOUND` | a theorem-shaped reference could not be matched to a declared theorem |
| `E-THEOREM-CONCLUSION` | theorem conclusion does not match its declared form |
| `E-OBTAIN-NOT-EXISTS` | `obtain` source is not an existential |
| `E-OBTAIN-UNPROVEN` | the source existential could not be proved |
| `E-OBTAIN-UNPROVEN-TARGET` | the `obtain` body did not establish the target |
| `E-OBTAIN-TARGET-WITNESS` | target already has a witness form |
| `E-QUANTIFIER-TYPE` | `∀ x : T. P` instead of `∀ x. (x : T) → P` |
| `E-QUANTIFIER-UNIQUE` | `∃!` with more than one binder / unusable body |

### 4.6.7 Traits (`lower.rs`)

| Code | Meaning |
|---|---|
| `E-TRAIT-UNKNOWN` | unknown trait in a bound or type |
| `E-TRAIT-MEMBER` | non-`fun` member inside a `trait` body |
| `E-TRAIT-NOT-SATISFIED` | no visible extension set satisfies the trait (or missing constraint on a type parameter) |
| `E-WITNESS-CONTRACT` | an extension’s signature/contract does not satisfy the trait member it witnesses |

### 4.6.8 Termination (`terminate.rs`)

| Code | Meaning |
|---|---|
| `E-NOT-TERMINATING` | recursive edge without a structurally smaller argument |
| `E-DIVERGES-CALLED-FROM-PURE` | pure function transitively calls a `@diverges` function |

### 4.6.9 Warnings (`Severity::Warning`)

Exactly three warning codes exist today:

| Code | Meaning | Fix |
|---|---|---|
| `W-NO-COMMON-PROP` | a proof `if`/`when` produced no proposition common to all branches, so nothing escapes it | conclude the same prop in every branch (`∴ P`) |
| `W-UNUSED-IO` | an `IO`-valued statement in a non-`do` block is not connected to the block’s result and will not run | sequence it with `do { … }` or bind it |
| `W-ARROW-BLOCK` | `-> { … }` parsed as a zero-arg lambda where a non-function type was expected | use `:> { … }` for block arms |

Warnings never fail a build (exit code stays 0) and are rendered with
`Warning[CODE]` by the CLI.

## 4.7 Maintaining diagnostics

- Codes are free-form strings; there is no central enum. When adding one,
  grep for the prefix family and keep the stage prefix (`E-LEX-`, `E-PARSE-`,
  `E-`, `W-`).
- Messages are user-facing; the codebase’s primary language for frontend
  diagnostics is Chinese with occasional English notes. Tests pin exact
  codes (conformance `expect/diagnostics.txt` compares the ordered list of
  `Severity::Error` codes only), so renaming a code is a breaking change for
  the suite.
- Notes are attached with `.note(…)`; the CLI prints them after the span.
  The LSP maps codes to richer extras (quick fixes, related info) in
  `subl-lsp/src/handlers/editing.rs` and `analysis.rs` (§9).
- Never silence an error by downgrading severity to make a test pass; the
  conformance expectation file is the contract.
