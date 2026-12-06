# Proofs

[中文](../zh/07-proofs.md) | English

Contracts put propositions into types, and the prover checks them. This chapter
covers proposition syntax, proof statements, and what the prover can actually
do.

## 1. Propositions

Propositions are not ordinary expressions, but they share many symbols:

```subl
x > 0
x = y
x ≠ 0
x ≤ y
x ∈ xs
x : Nat
p ∧ q
p ∨ q
p → q
p ↔ q
¬p
∀ n. (n : Nat) → n + 0 = n
∃ k. (k : Nat) ∧ k + 1 = 2
```

Key points:

- `=` is propositional equality; expression equality is `==`.
- `≠`, `≤`, `≥` are propositional forms of `!=`, `<=`, `>=`.
- `:` is type membership, e.g. `n : Nat`.
- `∈` is membership, common in list contracts.
- `∧` and, `∨` or, `→` implies, `↔` iff, `¬` not.
- Quantifier binders are untyped; domains are written as premises:

```subl
∀ n. (n : Nat) → n >= 0
```

Do not write `∀ n : Nat. ...`; that reports `E-QUANTIFIER-TYPE`.

Existential:

```subl
∃ k. (k : Nat) ∧ k + 1 = 2
```

`True` / `False` are Bool values; propositional truth is `⊤` / `⊥`. The
implementation also accepts `axiom True`, but conceptually do not mix Bool and
propositions.

## 2. Proof statements in function bodies

### `axiom`

```subl
axiom p
```

Adds `p` to the current assumptions. It is an assumption, not an automatic
proof.

### `∴`

```subl
∴ n + 0 = n
```

Requires proving `n + 0 = n`; on success the fact enters the context.

### `∵ ... ∴ ...`

```subl
∵ p, p → q ∴ q
```

Derives the conclusion from premises. It can span lines:

```subl
∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
  n : Int, n > 0
∴ n + n > 0
```

## 3. Strategies

An explicit strategy is `#name[proposition]`:

```subl
#simp[3 * 2 + 6 = 12]
#linarith[1 + 1 = 2]
#ring[a + b = b + a]
#auto[p]
#peano[∀ n. (n : Nat) → n + 0 = n]
```

| Strategy | Good for | Notes |
|---|---|---|
| `#simp` | simplifying arithmetic/boolean expressions | not a universal solver |
| `#linarith` | linear integer/rational equalities and inequalities | nonlinear goals usually fail |
| `#ring` | commutative-ring equalities, exact division | does not truncate `3 / 2` to `1` |
| `#auto` | propositional logic, simple quantifiers, existing facts | complex combinations may fail |
| `#peano` | Nat induction/simplification | mainly Nat equalities |

Strategy failure reports `E-STRATEGY-FAIL` or `E-CANNOT-PROVE`.

## 4. Automatic proofs

Many goals need no explicit strategy. Common automatic cases:

- linear arithmetic: `x > 0` implies `x + 1 > 0`
- propositional logic: from `p` and `p → q` derive `q`
- normalization: `n + 0 = n`
- Nat induction: `∀ n. (n : Nat) → ...`
- structural induction over recursive ADTs, e.g. append/length properties

Example:

```subl
fun main(): IO[Null] {
    axiom p
    axiom p → q
    ∵ p ∴ q

    axiom x : Nat
    axiom x > 3
    ∴ x > 0

    print("ok")
}
```

## 5. Case analysis

### `if [P]`

```subl
if [p] {
    axiom q
    ∴ q
} else {
    axiom q
    ∴ q
}
∴ q
```

If both branches prove `q`, `q` is available afterwards.

### `when [P]`

```subl
when [p ∨ q] {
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
```

If every branch proves the same conclusion, it is available afterwards.

## 6. Existential witnesses

```subl
∃a = 1, b = 1 . a = b
∴ ∃ a, b. a = b
```

The first line supplies concrete witnesses; the second proves the existential.
The witnesses must actually satisfy the proposition, or the compiler reports
`E-CANNOT-PROVE`.

## 7. Theorems

```subl
@theorem
fun addComm(a: Nat, b: Nat): Null<a + b = b + a> {
    #ring[a + b = b + a]
}
```

`@theorem` declares a theorem with a pre/post form. Its quantified form is
registered and can be cited by later proofs.

Another example:

```subl
@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    #linarith[n + n > 0]
}
```

A theorem is not an unchecked declaration: its body must still prove the
postcondition. `@theorem` saves an already-proved proposition for later use.

## 8. Induction

Nat and recursive-ADT structural induction are automatic, within limits. Goals
like this usually work:

```subl
fun main(): IO[Null] {
    ∴ ∀ xs. (xs : stdlib::List[Nat]) → ∀ ys. (ys : stdlib::List[Nat]) → stdlib::listLength(stdlib::listAppend(xs, ys)) = stdlib::listLength(xs) + stdlib::listLength(ys) ;
    print("ok")
}
```

Standard list properties such as append, length, and reverse have matching
structural-induction patterns.

## 9. What the prover is not

The prover is sound but incomplete:

- Sound: what it proves is usually true.
- Incomplete: many true statements cannot be proved.

Current weak spots:

- general nonlinear arithmetic
- complex existential search
- algorithms needing custom induction invariants
- deep combinations of higher-order functions and container postconditions
- arbitrary mathematical theorems

When a proof fails, first try smaller lemmas, explicit strategies, or stronger
intermediate facts. Do not jump straight to `axiom`. `axiom` is for external
assumptions, not for pretending a proof exists.

## 10. Common errors

| Error | Cause |
|---|---|
| `E-CANNOT-PROVE` | goal not derivable from the current context/strategies |
| `E-STRATEGY-FAIL` | explicit strategy failed |
| `E-STRATEGY-UNKNOWN` | unknown strategy name |
| `E-QUANTIFIER-TYPE` | typed quantifier binder |
| `E-THEOREM-NOT-FOUND` | cited theorem does not exist |
| `E-WITNESS-CONTRACT` | existential witness does not satisfy the proposition |