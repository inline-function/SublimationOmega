# Limitations

[中文版](../../zh/guides/limitations.md) · [Error codes](errors.md)

This page is deliberately plain about what the current compiler cannot
do. Everything here was checked against the sources, and where possible
by running the compiler itself.

## Language level

- **JavaScript is the only backend target.** `.sir` → ES modules →
  Node. There is no native binary output.
- **No higher-kinded types** (`F[_]`, `F[A]` as type constructors):
  `E-HKT-UNSUPPORTED`. Functor-style abstractions over type constructors
  are off the table today.
- **No explicit `forall` / rank-N type polymorphism**:
  `E-RANK-N-UNSUPPORTED`. Generics are prenex (declared on the function
  or type), which covers most everyday code.
- **No mutable state / assignment.** `var` bindings are immutable;
  shadowing is the only rebinding. State in loops means threading a new
  state value through recursion or IO combinators.
- **Termination is mandatory for pure functions.** Recursive calls must
  structurally decrease; anything else needs `@diverges` inside IO.
  Accumulator-style recursion sometimes needs a differently shaped
  argument to satisfy the checker.
- **`@opaque` types/functions are sealed**: no constructors, no patterns,
  bodies are runtime stubs (`E-OPAQUE-NO-CONSTRUCTOR` if you try).

## Prover level

- **Non-linear arithmetic is out of reach** (variable×variable goals).
  Linear goals get Farkas certificates; beyond that the answer is
  `E-CANNOT-PROVE` / `E-STRATEGY-FAIL`.
- **Induction is partial**: Nat induction and some ADT/container goals
  go through; arbitrary induction over arbitrary user recursion, or
  goals that need auxiliary accumulator lemmas, may not.
  `stdlib/list.subl` is explicit: the map/append/take/drop method
  postconditions still rest on in-body `axiom`s (filter/reverse are
  proven), and `first`/`last`/`get` deliberately have no contracts yet.
- **No proof terms.** The prover answers yes/no; proofs are not checked
  by a small kernel and not emitted. The Lean development in `formal/`
  formalises core-language semantics (syntax, typing, contract soundness
  of the *relations*), and says plainly that it does not cover the Rust
  proof search itself.
- **Budgets are real.** Obligations have a wall-clock and step budget
  (default 8 s / 200k steps). Heavy goals can time out; `check --fast`
  makes timeouts into errors, `--unlimited` removes the budget.
- **The `axioms` audit only counts top-level `axiom` declarations.**
  In-body `axiom`s (like the List ones above) are *not* listed by
  `subl-frontend axioms` today — a known audit gap, documented in the
  stdlib file itself. Read stdlib contracts with that in mind.

## Backend / runtime level

- `--sourcemap` on the JS backend is a reserved flag: accepted, but no
  source map is emitted yet.
- A `@root` function without a JS runtime implementation fails the
  build (`后端缺少 @root 实现`) rather than running wrong.
- Numbers: `Nat`/`Int` are arbitrary-precision (BigInt in JS); `Rat` is
  an exact normalised fraction. There are no floats — `1.5` is the
  rational `3/2`.
- Programs run on Node 24 semantics (ES modules, top-level await for the
  main IO action).

## Tooling level

- The LSP server (`subl-lsp`) speaks stdio JSON-RPC with the usual
  features — diagnostics, completion, hover, definition, references,
  rename, code actions, inlay hints, code lens, call hierarchy,
  formatting, folding, semantic tokens — plus a custom
  `subl/proofState` for interactive proof goals. Analysis keeps a
  whole-unit IR cache; obligation-level incremental invalidation is
  not wired up.
- Error recovery exists in the parser (it skips to the next declaration
  or statement and keeps going), so you may see several errors at once;
  fix the earliest one first.

## What is *not* a limitation

- Multiple modules, nested modules, mutual recursion, generics,
  traits with witnesses, extension methods, contracts with companion
  propositions, structured IO (parallel/timeout/cancel/scopes),
  TCP/TLS streams and servers, and proof strategies with profiles —
  all work today and are covered by the conformance suite in
  `tests/conformance/cases/` (380+ cases).
