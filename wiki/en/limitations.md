[中文](../zh/limitations.md) | English

# Limitations and troubleshooting

This page lists deliberate language limits, current implementation gaps, and
the errors newcomers hit most often. The tone is practical: each section says
what happens, why, and what to write instead.

## Language-model limits

Sublimation Omega is deliberately small.

- **Pure and total.** Every user function must terminate by the structural
  recursion check. There is no `unchecked`, no `@impure`, and no user-declared
  effect.
- **Immutable.** `var` binds once; there is no assignment, no mutable record,
  no `@mut`.
- **No early return.** A block's value is its final expression. `return` is not
  part of the v1 language.
- **No exceptions/panic.** Failures are `Result` values. Host failures from
  roots are represented in `IO[Result[..., Str]]`.
- **No overloading or named arguments.** Calls are positional. Default
  field/parameter values from the grammar draft are not implemented (see the
  documentation inconsistencies below).
- **No `import`.** Modules are directories and `.settings` mounts.
- **No HKT / rank-N / impredicative source syntax.** `F[_]`, explicit
  `forall` type syntax, rank-2+ and impredicative instantiation are rejected
  with `E-HKT-UNSUPPORTED` / `E-RANK-N-UNSUPPORTED`. Prenex generics,
  `identity[Nat]` and rank-1 generic lambdas remain.
- **No user `@root`.** Effects are host primitives in the trusted `stdlib`
  module.
- **No interactive prover / lemma declarations.** Proofs are automatic plus
  `axiom` and `@theorem` reuse.
- **Async is not a language feature.** `IO` actions are executed asynchronously
  by the runtime; there is no `async`/`await` in source.

### Removed or rejected features

Several features from earlier design drafts are intentionally absent. Writing
them produces a dedicated diagnostic or a parse error:

- `@mut`, `@impure`, assignment, `unchecked`, `pure<f>` and `panic`;
- `MutableList` and reference semantics;
- `Some` wrapping (the v1 stdlib uses `SomeValue` / `Option`);
- explicit `forall`/`∀` **type** syntax, rank-N and impredicative types
  (`E-RANK-N-UNSUPPORTED`);
- higher-kinded type constructors `F[_]` (`E-HKT-UNSUPPORTED`);
- `import` (modules are directories);
- early `return`.

See [`docs/spec/decisions.md`](../../docs/spec/decisions.md) D-013 and D-017 for the
rationale.

## Range semantics and status

The inclusive range operator is implemented:

```subl
1..10      // List[Nat] = [1, ..., 10]
10..1      // List[Nat] = []
```

Semantics:

- `Nat` endpoints only;
- inclusive of both endpoints;
- empty when `start > end`;
- result is an ordinary `List[Nat]`, usable with `listSum`, `listLength`,
  `listMap`, etc.;
- lowers to `stdlib::range(start, end)`, so `stdlib` must be mounted.

The conformance case
[`range-basic`](../../tests/conformance/cases/range-basic/main.subl) covers
length, sum, empty and singleton ranges, expression endpoints, and `listMap`.
There is no separate range type; `1..n` is just a list.

One practical limitation: because the operator lowers to a `stdlib` function,
a single-file program without a `stdlib` mount cannot use `..` (nor
`stdlib::range`). The error is `E-NAME-UNKNOWN` with the message that range
syntax requires `stdlib`.

## Prover limits

The prover is sound but incomplete. It cannot currently prove:

1. **Nonlinear arithmetic** such as `n <= n * n`.
2. **Properties of arbitrary recursive functions**, unless the recursion has
   been unfolded or an `axiom`/`@theorem` supplies the fact.
3. **Container properties that need an auxiliary lemma**, such as
   `listLength(listReverse(xs)) = listLength(xs)` (the accumulator lemma is
   needed).
4. **Quantified definitional unfolding** without an induction principle.

Membership `∈` is an uninterpreted proposition. The stdlib supplies axioms for
container membership; it does not have a built-in set-theoretic semantics.

There are no kernel-checkable proof terms and no interactive tactic language in
v1. When the prover fails, the choices are: add a true fact, restate the goal in
the supported fragment, use a strategy (`#linarith`, `#ring`, `#auto`), or use
`axiom` deliberately.

See [prover](prover.md#known-limits) and
[`docs/spec/PROVER.md`](../../docs/spec/PROVER.md).

## Tooling gaps

- The LSP re-lowers a whole compilation unit after an edit; parsing is cached
  per file, but there is no per-file lowering API.
- Hover does not resolve `@root` builtins unless they appear in the IR symbol
  table.
- Formatting only trims trailing whitespace and ensures a final newline; it is
  not a pretty-printer.
- Cancellation is cooperative between LSP messages, not mid-compilation.
- Type hierarchy is not implemented; call hierarchy is.
- `--sourcemap` in the JS backend is reserved and currently ignored.

## Troubleshooting

### Parser: newline after `->`

Inside a block, a newline ends a `when` arm. This is **not** valid:

```subl
when(x) {
    Nil ->
        0
}
```

The arm is parsed as complete at the newline, then `0` starts a new statement;
you get a parse error such as `E-PARSE-EXPECTED-EXPR` or a later unexpected
token. Write:

```subl
when(x) {
    Nil -> 0
    is Cons(h, t) :> {
        h + 1
    }
}
```

The same rule applies after `=` in a block:

```subl
var total =
    a + b        // may fail; keep a + b on the '=' line
```

Keep the first token on the operator line, or wrap the expression in
parentheses/argument lists, where newlines are trivia.

### `:>` versus `->`

- `->` takes a **single expression**.
- `:>` takes a **block** and is used for multi-statement arms.

```subl
when(x) {
    Nil -> 0
    is Cons(h, t) :> {
        var next = h + 1
        next
    }
}
```

`-> { ... }` parses as a zero-parameter lambda, not a block. If a non-function
type is expected, the checker warns `W-ARROW-BLOCK` and suggests `:>`. Using
`=>` in a `when` arm is `E-PARSE-EXPECTED-ARROW`; `=>` is only for function
types and lambdas.

### Trailing commas

Trailing commas are accepted in:

- struct field lists;
- function parameter lists;
- call argument lists;
- type argument lists;
- pattern/binding lists.

```subl
struct P(a: Nat, b: Nat,)
fun f(x: Nat, y: Nat,): Nat = x + y
var p = P(1, 2,)
```

They are **not** statement separators. This still needs a newline or `;`:

```subl
print("a") print("b")      // E-PARSE-EXPECTED-SEPARATOR
```

### `E-NOT-TERMINATING`

The checker requires a structurally decreasing argument on every recursive edge.

Accepted:

```subl
fun countdown(n: Nat): Nat = if (n == 0) 0 else countdown(n - 1)

fun total(xs: List): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> h + total(t)
}
```

Rejected:

```subl
fun loop(n: Nat): Nat = loop(n)              // same argument
fun f(n: Nat, m: Nat): Nat = f(m, n)         // swapped, no decrease
fun f(n: Nat): Nat = if (n == 0) 0 else g(n)
fun g(n: Nat): Nat = if (n == 0) 0 else f(n - 1)  // f -> g does not decrease
```

For mutual recursion, every edge in the SCC must decrease. Reordering
parameters is fine if the decreasing value still reaches a decreasing
parameter. Calls through function values are not accepted as recursive
decreases.

### Division surprises

`/` is Rat by default:

```subl
print(toStr(3 / 2))       // 3/2
print(toStr(idiv(3, 2)))  // 1, if idiv returns Int
```

To force integer division, give the expression an integer expectation:

```subl
fun average(a: Nat, b: Nat): Nat = (a + b) / 2
var q: Int = 7 / 2
```

In a `Nat`/`Int` context, integer operands divide as integers. If either operand
is a `Rat`, the operation stays rational. `toStr` prints an integral `Rat` as
`2`, not `2/1`.

There is no `%` operator. Use:

```subl
stdlib::modNat(a, 2)
a - (a / 2) * 2
```

### `is` narrowing surprises

`is` is value-aware for numbers:

```subl
3.0 is Int   // True
3.0 is Nat   // True
3.5 is Int   // False
```

Order numeric branches from specific to general:

```subl
when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

`is Ctor(a, b)` bindings are only meaningful in an `if` condition:

```subl
if (value is Cons(h, t)) { ... }   // binds h, t
var ok = value is Cons(h, t)       // E-IS-BINDINGS-OUTSIDE-IF
```

In a `when`, use `is Cons(h, t)` as a pattern. A plain `x is T` expression does
not bind a name; use `if`/`when` when you need the narrowed value and fields.

### `E-CANNOT-PROVE`

A proof obligation failed. Common cases:

- a caller cannot establish a precondition;
- a function body cannot establish its postcondition;
- a struct construction cannot establish its constraint;
- a `∴` assertion is not implied by the facts;
- a theorem premise or conclusion does not match.

Fixes:

```subl
// Add the missing fact at the call site:
axiom b != 0
safeDiv(10, b)

// Or push the obligation into a precondition:
fun call(b: Int)<b != 0>: Int = safeDiv(10, b)

// Or strengthen the body/proof with a fact or strategy:
#linarith[...]
#auto[...]
```

Do not use `axiom` to silence a goal unless you actually intend to trust it.

### `E-STRATEGY-FAIL` / `E-STRATEGY-UNKNOWN`

- `E-STRATEGY-FAIL`: the named strategy could not prove the goal. `#simp` only
  simplifies closed terms; `#linarith` needs a linear arithmetic goal; `#ring`
  is semiring normalization; `#auto` uses the full prover.
- `E-STRATEGY-UNKNOWN`: the name after `#` is not one of `simp`, `ring`,
  `linarith`, `auto`, `peano`.

Try `#auto[...]` first, then a more specific strategy to get a clearer failure.

### `E-TRAIT-NOT-SATISFIED`

The type does not have a visible extension for every trait member.

```subl
trait Show { fun show(): Str }
struct Dog(name: Str)
fun render[T: Show](x: T): Str = x.show()

render(Dog("dog"))   // E-TRAIT-NOT-SATISFIED until Dog.show exists
```

Add a visible extension:

```subl
fun Dog.show(): Str = self.name
```

Remember that satisfaction is lexical; a local extension only helps within its
scope. Ambiguous candidates produce `E-AMBIGUOUS-EXTENSION`.

### `E-WITNESS-CONTRACT`

A witness's extension contracts are not compatible with the trait member
contracts. The member precondition must imply the extension precondition, and
the extension postcondition must imply the member postcondition. Align the
contracts or weaken/strengthen them appropriately.

### `E-NOT-EXHAUSTIVE`

A `when` does not cover every constructor/type branch. Add the missing branch or
a wildcard:

```subl
when(x) {
    is A -> ...
    is B -> ...
    _ -> ...
}
```

For `Bool`, cover `True` and `False`. For a union, cover every constructor or
use `_`/`else`.

### `E-LAMBDA-PARAM-TYPE` / `E-CANNOT-INFER`

A lambda parameter has no expected type and no annotation:

```subl
var f = { x => x + 1 }        // cannot infer x's type
var f: (Nat) => Nat = { x => x + 1 }   // OK
```

For a constrained generic function used as a value, provide type arguments or
an expected function type:

```subl
var f = render[User]
var g: (User) => Str = render
```

Otherwise `E-CANNOT-INFER`.

### `E-QUALIFIED-DOT`

Module qualification uses `::`:

```subl
stdlib::listLength(xs)   // correct
stdlib.listLength(xs)    // E-QUALIFIED-DOT
```

### `W-UNUSED-IO` / `E-IO-EXPECTED`

A bare `IO` expression before the final expression of an ordinary block is not
executed and warns `W-UNUSED-IO`:

```subl
fun main(): IO[Null] {
    print("not run")   // W-UNUSED-IO
    print("run")
}
```

Use `do { ... }` to sequence:

```subl
fun main(): IO[Null] = do {
    print("run")
    print("also run")
}
```

`var x <- action` requires `action : IO[T]`; otherwise `E-IO-EXPECTED`.
Destructuring in `<-` is `E-DESTRUCTURE-BIND`.

### Negative numbers

Expression syntax has no unary minus. Write `0 - n`:

```subl
var neg: Int = 0 - 7
```

Inside propositions, `-1` is accepted as sugar, which is why a postcondition may
use `x = -1`. Do not copy that into ordinary expressions.

### Missing entry point

A `.subl` program needs:

```subl
fun main(): IO[Null] = ...
```

A `.subs` script gets a wrapper automatically. A library module without `main`
can still be checked and imported by a project that has one.

## Documentation status

Earlier drafts of `docs/spec` lagged behind the implementation in a few places.
Those mismatches have been corrected; this list is kept as a historical map.

1. **`print` is a builtin, not an `@root`.** `docs/spec/README.md` now lists
   `print`/`toStr` as compiler builtins and only `readLine`/`readFile`/
   `writeFile`/`now`/`rand` as `@root`.
2. **Destructuring type annotations.** The spec now uses
   `var (a, b) = e` and `{ (a, b) => ... }`; component type annotations are
   rejected with `E-DESTRUCTURE-TYPE` and are allowed only in tuple `is`
   patterns such as `is (a: T, b: U)`. See
   [`destructure-var-types-rejected`](../../tests/conformance/cases/destructure-var-types-rejected/main.subl)
   and [`destructure-lambda-types-rejected`](../../tests/conformance/cases/destructure-lambda-types-rejected/main.subl).
3. **`Optional` vs `Option`.** D-003 is historical; `docs/spec/decisions.md`
   now records that the v1 stdlib provides
   `Option[T] = NoValue | SomeValue[T]`.
4. **Strategy list.** `docs/spec/README.md` now includes `#ring` alongside
   `#simp`/`#linarith`/`#auto`/`#peano`.
5. **`listRange` vs `range`.** `listRange(n)` is the older descending helper;
   `range(start, end)` is the inclusive ascending one used by `start..end`.
   The stdlib API page documents both.
6. **Grammar default slots.** Defaults for fields/parameters are not
   implemented, and `docs/spec/grammar.ebnf` no longer advertises them.

If you find another mismatch, check the source and the conformance case first,
then report it rather than encoding the mismatch into new documentation.