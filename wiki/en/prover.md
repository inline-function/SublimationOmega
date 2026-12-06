[中文](../zh/prover.md) | English

# The prover

Sublimation Omega has a built-in prover that checks preconditions,
postconditions, `@theorem`s and explicit proof statements. The v1 prover is
**sound but incomplete**: if it accepts a goal, the goal follows from the
available facts; if it rejects a valid goal, you must add facts, use a
different strategy, or restructure the proof.

The measured capability list is in [`docs/spec/PROVER.md`](../../docs/spec/PROVER.md).

## Propositions

Propositions are written with Unicode connectives (ASCII aliases exist for the
quantifiers):

```subl
p
p ∧ q
p ∨ q
p → q
p ↔ q
¬p
∀ n. (n : Nat) → n >= 0
∃ k. (k : Nat) ∧ k + 1 = 2
x = y
x ≠ y
x < y
x ≤ y
x > y
x ≥ y
e : T
True
False
⊤
⊥
```

- `∧`, `∨`, `→`, `↔` and `¬` are propositional connectives.
- `=`, `≠`, `<`, `≤`, `>`, `≥` are relations over terms.
- `e : T` is type membership for a **stable** type. Trait satisfaction does
  not enter propositions (D-014).
- `True`/`False` are Boolean literals that also serve as propositions.
- `<p>` groups a proposition; `: <p>` attaches a postcondition with no return
  type.
- Quantifier binders are untyped. A domain is written as a premise:
  `∀ n. (n : Nat) → P`. The form `∀ n : Nat. P` is rejected with
  `E-QUANTIFIER-TYPE`. `forall` and `exists` are ASCII spellings.

### Custom propositions

You do not declare a custom proposition; write it directly:

```subl
Irrational<sqrt2>
Pow<sqrt2, sqrt2, r>
a ∈ b
p<1, 2>
```

A custom proposition is an opaque atom. Its meaning comes only from `axiom`s and
lemmas; the prover does not unfold it. Binary custom propositions may be written
infix (`a ∈ b`), which is how container membership is represented.

Module-qualified custom propositions are allowed: `m::p<a>` is the same atom as
the internal name `m.p`.

## Facts

Facts enter the context from:

- `axiom` declarations and statements;
- function preconditions (at call sites);
- function postconditions (at call sites, through companion propositions);
- branch conditions in `if`/`when`;
- struct construction postconditions;
- `@theorem` applications;
- explicit `∵ ... ∴ ...` proofs and `∴` assertions;
- witness statements `∃ x = value . P`.

An `axiom` is the trusted escape hatch. It is accepted without proof and can
make an unsound program type-check; use it only for properties you intend to
trust (or for facts the prover cannot yet derive).

## Proof statements

Proof statements are ordinary block statements. They do not produce runtime
effects.

### Assertions and chains

```subl
fun main(): IO[Null] {
    axiom p
    axiom p → q
    axiom q → r
    ∵ p ∴ r

    axiom a ∧ b
    ∴ a

    print("ok")
}
```

- `∴ P` asks the prover to prove `P` from the current context.
- `∵ P, Q ∴ R` proves `R` from the listed premises `P, Q` (and the context).
- A `∵` chain may begin with a theorem form; see below.

A failed proof is `E-CANNOT-PROVE`.

### Case analysis

`if[p]` and `when[p]` are compile-time proof constructs:

```subl
fun main(): IO[Null] {
    axiom p
    if[p] {
        axiom q
        ∴ q
    } else {
        axiom q
        ∴ q
    }
    ∴ q
    print("ok")
}
```

```subl
fun main(): IO[Null] {
    axiom p
    when[p ∨ q] {
        p -> {
            axiom r
            ∴ r
        }
        q -> {
            axiom r
            ∴ r
        }
    }
    ∴ r
    print("ok")
}
```

The branches' common facts are merged into the surrounding context. If there
is no common proposition, the checker warns `W-NO-COMMON-PROP`.

### Existential witnesses

```subl
fun main(): IO[Null] {
    ∃a = 1, b = 1 . a = b
    ∴ ∃ a, b. a = b
    print("ok")
}
```

The witness statement introduces the existential fact after checking that the
given values satisfy the body. A bad witness is `E-CANNOT-PROVE`.

### Strategies

```subl
fun main(): IO[Null] {
    axiom p
    #simp[3 * 2 + 6 = 12]
    #linarith[1 + 1 = 2]
    #auto[p]
    print("ok")
}
```

| Strategy | What it does |
|---|---|
| `#simp[P]` | Simplifies closed terms |
| `#ring[P]` | Fast semiring normalization (`+`, `*`, `0`, `1`, integer facts) |
| `#linarith[P]` | Linear arithmetic certificate over `Nat`/`Int`/`Rat` |
| `#auto[P]` | Full automatic prover |
| `#peano[P]` | Automatic prover with Nat induction; the implementation shares the automatic prover entry point |

If a named strategy cannot prove the goal, the result is `E-STRATEGY-FAIL`.
An unknown name is `E-STRATEGY-UNKNOWN`. Note that `#linarith[p]` on a purely
propositional goal also fails: a linear-arithmetic certificate is required.

The standard arithmetic library uses `#ring`:

```subl
@theorem
fun addComm(a: Nat, b: Nat): Null<a + b = b + a> {
    #ring[a + b = b + a]
}
```

## Theorems

An `@theorem` is a function declaration whose postcondition must be proved and
whose natural form is registered for reuse:

```subl
@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    axiom True
}

fun main(): IO[Null] {
    axiom n : Int
    axiom n > 0
    ∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
      n : Int, n > 0
    ∴ n + n > 0
    print("ok")
}
```

- The theorem is stored in its quantified `pre → post` form.
- Matching is alpha-equivalent: bound names may be renamed.
- A `∵ form, premises ∴ conclusion` uses the theorem form, proves the
  premises, and checks that the conclusion is the instantiated postcondition.
- Missing theorem: `E-THEOREM-NOT-FOUND`. Conclusion mismatch:
  `E-THEOREM-CONCLUSION`.

### Proposition parameters

A theorem can quantify over propositions:

```subl
@theorem
fun selfOr[q](): Null<(q ∨ q)> {
    axiom q ∨ q
}

fun main(): IO[Null] {
    ∵ ∀@q. (q ∨ q), ∴ (q ∨ q)
    print("ok")
}
```

`[q]` declares a proposition parameter; `∀@q` / `∃@q` quantify propositions.
Type parameters and proposition parameters are separate namespaces.

## Companion propositions

Every declared function and function value has a **companion** proposition
`f<args>`. For a function value `f` the general shape is:

```text
companion:  f<args>
natural:    ∀ args. f<args> → post_f(args, f(args))
```

For a Boolean-returning function there is also a bridge:

```text
f<args> ↔ (f(args) is True)
```

At a call site the prover:

1. verifies the precondition with the actual arguments;
2. injects the instantiated postcondition;
3. injects the companion proposition for the call.

A directly passed lambda gets a companion named after the container method, for
example `$filter`:

```subl
fun nonzero(xs: stdlib::List[Nat], e: Nat): stdlib::List[Nat]<
    (e ∈ $) → (e ≠ 0)
> = xs.filter({ $ != 0 })
```

The filter postcondition says every `e` in the result satisfies the predicate;
the lambda companion says `$filter(e) ↔ (e != 0)`. Combining them proves
`e ≠ 0`. The full example is
[`examples/proofs/context-filter`](../../examples/proofs/context-filter/main.subl),
and the model is described in [`docs/spec/CONTEXT.md`](../../docs/spec/CONTEXT.md).

## Definitional equality

A single-expression function body creates a definitional equality:

```subl
fun double(n: Nat): Nat = n + n
// ∀ n. double(n) = n + n
```

Block bodies do not. Equalities are used for unfolding and rewriting; the
prover instantiates only equalities whose left-hand side mentions a symbol in
the goal, which keeps the search bounded. A `when` expression with a reducible
scrutinee can unfold; a symbolic match stays stuck until a constructor is
known.

`var x = e` also introduces the fact `x = e`.

## Structural induction

The prover can do:

- **Nat induction** for linear goals such as `∀ n. 2 * n >= n`,
  `n < n + 1`, `n + 0 = n`;
- **ADT structural induction** for recursive data types, including nested and
  multi-variable container properties.

This is enough for results such as:

```subl
∴ ∀ xs. (xs : stdlib::List[Nat]) →
     ∀ ys. (ys : stdlib::List[Nat]) →
     stdlib::listLength(stdlib::listAppend(xs, ys))
       = stdlib::listLength(xs) + stdlib::listLength(ys)
```

See [`examples/proofs/adt-induction`](../../examples/proofs/adt-induction/main.subl).

It is **not** a general recursive-function induction principle. A property of
an arbitrary user recursion usually needs `axiom` or a manual proof.

## Capability matrix

| Capability | v1 |
|---|---|
| Propositional logic, implication, conjunction, disjunction | supported |
| `↔` both directions | supported |
| `∀` goals, instantiation, goal-driven conclusion matching | supported |
| `∃` witness search and skolemization | supported (bounded) |
| Equality rewriting and definition unfolding | supported |
| Nat induction / ADT structural induction | supported |
| Nested `∀` and multi-variable container properties | supported |
| Case split on reducible `if` conditions | supported |
| Linear arithmetic / Farkas certificates | supported |
| Function application as a linear atom | supported |
| Function-value and lambda companions | supported |
| Boolean predicate bridge | supported |
| Nonlinear arithmetic (`n * n` identities) | **not** supported; explicit failure |
| Uninterpreted `∈` semantics | supplied by stdlib axioms |
| Automatic induction for arbitrary recursive functions | **not** supported |
| Kernel-checkable proof terms | not in v1 |

## Known limits

Measured failures (all produce explicit `E-CANNOT-PROVE`):

1. **Nonlinear arithmetic**

   ```subl
   fun p()<∀ n. (n : Nat) → n <= n * n>: Null { axiom True }
   // E-CANNOT-PROVE
   ```

2. **Properties of arbitrary recursive functions**

   ```subl
   fun tri(n: Nat): Nat = if (n == 0) 0 else n + tri(n - 1)
   fun p()<∀ n. (n : Nat) → tri(n) >= 0>: Null { axiom True }
   // E-CANNOT-PROVE
   ```

3. **Container properties needing an auxiliary lemma**

   ```subl
   ∴ ∀ xs. (xs : stdlib::List[Nat]) →
       stdlib::listLength(stdlib::listReverse(xs))
         = stdlib::listLength(xs)
   // E-CANNOT-PROVE
   ```

   `listReverse` goes through `listReverseOnto`; the accumulator lemma is
   needed first. The prover can prove the accumulator lemma when it is stated
   explicitly, but there is no interactive lemma-composition command.

4. **Quantified definitional unfolding without induction**

   A definitional equation works for closed terms and concrete instances, but
   the prover will not automatically perform induction to prove a quantified
   equation about an arbitrary recursion.

These boundaries are regression cases:
`prove-nonlinear-fail`, `prove-recursive-function-fail`,
`prove-reverse-length-fail`.

## Practical proof style

- Start with the strongest facts you have; `axiom` only what you trust.
- Prefer linear arithmetic and equalities over nonlinear identities.
- State helper lemmas as `@theorem`s, even if their own proof uses `axiom`.
- For container membership, remember `∈` is uninterpreted; the stdlib supplies
  axioms for `filter`/`map`/`append`/`reverse`/`take`/`drop`.
- If `#auto` fails, try `#linarith` for arithmetic or `#ring` for semiring
  normalization; a more specific tactic gives a clearer failure.
- Use `∴` early and often while developing a proof; it pinpoints the first
  goal the prover cannot discharge.