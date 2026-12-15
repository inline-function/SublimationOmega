# Error codes explained

[中文版](../../zh/guides/errors.md) · [CLI tools](../tools/cli.md)

Diagnostics look like:

```text
Error[E-NOT-EXHAUSTIVE]: `when` 没有覆盖所有可能分支
  --> main.subl:4:21
```

That is: severity + bracketed code + a human message (Chinese in the
current compiler) + `file:line:col`. This page explains the codes you
are most likely to meet, grouped by what you were doing. The parser
family (`E-PARSE-EXPECTED-*`, `E-PARSE-UNEXPECTED-TOP-LEVEL`,
`E-PARSE-EXTRA-PIPE`) literally says what token was expected — read the
suffix: `EXPR`, `IDENT`, `COLON`, `FATARROW`, `LPAREN`, …

## Names not found

| Code | Meaning | Fix |
|---|---|---|
| `E-NAME-UNKNOWN` | unknown function/type (often `stdlib::...` before mounting stdlib, or emitting a single file) | compile the project directory; check the mount in `.settings` |
| `E-UNBOUND-NAME` | a name with no binding (`missing`, `true`) | spell it right; `True`/`False` are capitalised |
| `E-UNKNOWN-FIELD` | struct has no such field | check field names on the struct |
| `E-UNKNOWN-METHOD` | no extension method with that name | define the extension, or check the receiver type |
| `E-TYPE-UNKNOWN` | unknown type name | check spelling/imports |
| `E-TRAIT-UNKNOWN` | unknown trait name | define/import the trait |

## Types

| Code | Meaning | Fix |
|---|---|---|
| `E-TYPE-MISMATCH` | types don't line up (arguments, `if` branches, operators) | read "actual X, expected Y"; add a conversion or fix the type |
| `E-CANNOT-INFER` | generic/type inference failed | annotate a variable, parameter, or explicit `Box[Nat]` |
| `E-GENERIC-ARITY` | wrong number of type arguments | match the `[T, U]` declaration |
| `E-TUPLE-ARITY` | tuple pattern arity mismatch | match the tuple size |
| `E-PATTERN-TYPE` / `E-PATTERN-ARITY` | pattern for the wrong type / wrong field count | check the union member's fields |
| `E-NOT-EXHAUSTIVE` | `when` misses a case | add the missing arm or `_` |
| `E-UNION-MEMBER` | value isn't a member of the union | check the `type X = ...` declaration |
| `E-ALIAS-CYCLE` | cyclic type alias | break the cycle |
| `E-DESTRUCTURE-TYPE` / `E-DESTRUCTURE-ARITY` / `E-DESTRUCTURE-BIND` | destructure problems (explicit types in destructure, arity) | remove per-binder type annotations; match the shape |
| `E-DUPLICATE-DEF` | two top-level definitions with the same name | rename one |
| `E-DEF-NAME-CLASH` | `def` name collides with a built-in/definition | rename |
| `E-DEFSET-NO-MEMBERSHIP` | `defset` without a membership predicate | give the set a membership function |
| `E-KIND-MISMATCH` | type-level misuse | e.g. don't apply type arguments to a non-generic type |

## Lambdas & functions

| Code | Meaning | Fix |
|---|---|---|
| `E-LAMBDA-PARAM-TYPE` | lambda parameter type can't be inferred | annotate `{ x: Nat => ... }` or the collection |
| `E-LAMBDA-EMPTY-ARROW` | `{ => body }` | give the parameter a name, or use `{ body }` |
| `E-DUPLICATE-BINDING` | duplicate lambda parameter names | rename |
| `E-DUPLICATE-PATTERN-BINDING` | same name bound twice in one pattern | rename one binding |
| `E-ARITY` | wrong number of call arguments | check the signature |
| `E-NOT-CALLABLE` | calling a non-function | check the callee's type |
| `E-IS-BINDINGS-OUTSIDE-IF` | `is` bindings used outside the `if` | restructure into the `if` arms |
| `E-WILDCARD-MISUSE` | `_` used where it can't appear | only patterns/discard positions |
| `E-QUALIFIED-DOT` | `stdlib.listLength` with a dot | use `::` for module qualification |
| `E-AMBIGUOUS-EXTENSION` | two identical extension definitions | remove one |
| `E-SELF-OUTSIDE-EXTENSION` | `self` outside an extension/receiver block | use it in `apply`/`run` or an extension |

## Traits

| Code | Meaning | Fix |
|---|---|---|
| `E-TRAIT-NOT-SATISFIED` | constraint not satisfied at this call | implement the members via extensions; check constraints |
| `E-TRAIT-MEMBER` | extension missing required member / wrong shape | implement every trait member |
| `E-WITNESS-CONTRACT` | extension contracts incompatible with the trait member | align pre/postconditions |

## Contracts & proofs

| Code | Meaning | Fix |
|---|---|---|
| `E-CANNOT-PROVE` | a `∴`, precondition, or postcondition can't be proved | add facts (`axiom`), a strategy, or weaken the goal — see [Proofs](../language/proofs.md) |
| `E-STRATEGY-FAIL` | the named strategy failed on this goal | try `#auto`, or a different strategy |
| `E-STRATEGY-UNKNOWN` | unknown `#name` | use a registered name (16 exist — see Proofs page) |
| `E-STRATEGY-NOT-IN-PROFILE` | strategy banned in this profile (kernel) | replace `#auto`/`#blast` with a specific strategy |
| `E-PARAM-REF-INDEX` | `$0` used | parameters are `$1..$n` |
| `E-PARAM-REF-ARITY` | `$9` but fewer parameters | check the parameter count |
| `E-PARAM-REF-OUTSIDE-CONTRACT` | `$1` in a lambda body etc. | `$n` only inside contracts |
| `E-DOLLAR-OUTSIDE-POST` | `$` not in a postcondition/implicit lambda | see [Functions](../language/functions.md) |
| `E-QUANTIFIER-TYPE` / `E-QUANTIFIER-UNIQUE` | malformed quantifier proposition | type the quantified variable; check ∃! shape |
| `E-OBTAIN-NOT-EXISTS` / `E-OBTAIN-UNPROVEN` / `E-OBTAIN-TARGET-WITNESS` / `E-OBTAIN-UNPROVEN-TARGET` | existential elimination problems | prove the existential first; match its shape |
| `E-THEOREM-NOT-FOUND` / `E-THEOREM-CONCLUSION` | theorem lookup/conclusion mismatch | check the `@theorem` name and its `Null<...>` type |
| `E-IS-PROP-BINDING` | proposition binding misuse in proof code | see conformance cases around `is` in props |

## Termination, IO, trust

| Code | Meaning | Fix |
|---|---|---|
| `E-NOT-TERMINATING` | recursive argument doesn't structurally decrease | recurse on a smaller piece (`n - 1`, tail) — the note names the failing argument |
| `E-DIVERGES-CALLED-FROM-PURE` | pure code called a `@diverges` function | move the loop into IO / `IO` combinators |
| `E-ROOT-NOT-TRUSTED` | `@root` declared outside trusted `stdlib` mount | mount as `stdlib`, or drop `@root` |
| `E-IO-EXPECTED` | IO action expected (e.g. bare expression in `do`) | bind with `<-` or thread it as `IO[...]` |
| `E-MISSING-CONTEXT-RECEIVER` | `self` context missing | enter via `.apply`/`.run` block |

## Structural / misc

| Code | Meaning |
|---|---|
| `E-OPAQUE-NO-CONSTRUCTOR` | trying to construct an `@opaque` type directly |
| `E-OPAQUE-NO-PATTERN` | pattern-matching an opaque type |
| `E-HKT-UNSUPPORTED` | higher-kinded type `F[_]` — not supported |
| `E-RANK-N-UNSUPPORTED` | explicit `forall` type polymorphism — not supported |
| `E-LEX-BAD-NUMBER`, `E-LEX-UNTERMINATED-STRING`, `E-LEX-UNTERMINATED-COMMENT` | lexer errors: fix the literal/comment |
| `E-TYPE-CODE-COMPLEX` | too-complex type code in `e : #T` positions |
| `E-PROP-PARAM-APPLIED` | proposition parameter applied incorrectly |
| `E-IN-UNSUPPORTED` | `∈` used where membership lowering isn't available |

## How to read a diagnostic

1. The **code** tells you the family (this page); the message tells you
   the specifics ("actual X, expected Y", which argument didn't decrease).
2. `-->` gives `file:line:col` — go there first.
3. For `E-CANNOT-PROVE`, the *goal* is in the message. Grow facts or
   shrink the goal (see [Proofs](../language/proofs.md) checklist).
4. Conformance cases under `tests/conformance/cases/<name>/` contain
   one minimal reproduction per code — `expect/diagnostics.txt` shows
   the expected code(s) for failing programs.
