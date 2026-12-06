# Proof statements

[Back to English Wiki](../README.md) | [中文](../../zh/language/proofs.md)

> The code on this page was run from `target/wiki-verify/proofs/`.

Sublimation Omega lets propositions live in source. The compiler tries to derive the conclusions you state from the facts in context, and reports an error when it cannot.

> This page explains **usage only**, not the internal prover algorithms.

## `axiom`: introduce facts

```subl
axiom p
axiom p → q
```

`axiom` may appear inside a function (a local fact) or at the top level (a global fact):

```subl
axiom globalFact

fun useGlobal(): Null {
    ∴ globalFact
}
```

## `∴`: assert a conclusion

```subl
axiom p
axiom p → q
∴ q
```

The compiler checks whether `q` follows from the current context (`axiom`s, branch facts, contract postconditions, …).

## `∵ ... ∴ ...`: give premises

Ordinary form:

```subl
∵ p ∴ q
```

For a theorem form, write the quantified theorem first, then its premises:

```subl
∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
  n : Int, n > 0
∴ n + n > 0
```

> `∵ a, b ∴ c` with several ordinary facts is not currently treated as an implication chain. Split it into `∵ a ∴ b` then `∵ b ∴ c`, or use a quantified theorem form.

## Notation

| Syntax | Meaning |
|---|---|
| `→` | implication |
| `∧` | and |
| `∨` | or |
| `¬` | not |
| `↔` | if and only if |
| `∀ n. ...` | for all n |
| `∃ k. ...` | there exists k |
| `x : T` | x has type T |
| `a = b` / `a ≠ b` | equality / inequality |
| `a <= b` / `a >= b` | ordering |
| `e ∈ xs` | membership |

Example:

```subl
fun structure(): Null {
    axiom a ∧ b
    ∴ a
    ∴ a ∨ b
    ∴ a → a
}
```

## Quantifiers

Universal instantiation:

```subl
axiom ∀ n. (n : Nat) → n >= 0
∴ 3 >= 0
```

Existential witnesses can be found automatically:

```subl
∴ ∃ k. (k : Nat) ∧ k + 1 = 2
```

## Type propositions

```subl
var n: Nat = 1
∴ n : Int
∴ n : Any
```

## Strategies

Prefix a statement with `#strategy[proposition]`:

```subl
#simp[3 * 2 + 6 = 12]
#linarith[1 + 1 = 2]
#auto[p]
#ring[2 * 2 = 4]
#peano[∀ k. (k : Nat) → k + 0 = k]
```

All five passed in this page's probe. A failure reports `E-STRATEGY-FAIL`.

## Automatic induction

Simple goals over `Nat` can be asserted directly; the compiler attempts induction:

```subl
axiom p
∴ ∀ k. (k : Nat) → 2 * k >= k
```

## Proof-level branches

### `if [P]`

```subl
axiom p
if [p] {
    axiom q
} else {
    axiom q
}
∴ q
```

### `when [P ∨ Q]`

```subl
axiom p
when[p ∨ q] {
    p -> { axiom r }
    q -> { axiom r }
}
∴ r
```

Both branches establish `r`, so `r` holds after the split.

## `@theorem`: register a theorem

```subl
@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    axiom True
}
```

Once registered, reuse it through its quantified pre/post form:

```subl
axiom n : Int
axiom n > 0
∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
  n : Int, n > 0
∴ n + n > 0
```

## When it fails

```subl
fun main(): IO[Null] {
    ∴ 1 = 2
    print("x")
}
```

reports:

```text
Error[E-CANNOT-PROVE]: 无法证明 `∴` 后的结论
```

This is a compile-time proof failure, not a runtime exception. Add an `axiom`, split the step, or choose a suitable strategy.

## Complete example

```subl
// A top-level axiom is global.
axiom globalFact

fun useGlobal(): Null {
    ∴ globalFact
}

fun basic(): Null {
    axiom p
    axiom p → q
    ∵ p ∴ q
}

fun structure(): Null {
    axiom a ∧ b
    ∴ a
    ∴ a ∨ b
    ∴ a → a
}

fun quantifiers(): Null {
    axiom ∀ n. (n : Nat) → n >= 0
    ∴ 3 >= 0
    ∴ ∃ k. (k : Nat) ∧ k + 1 = 2
}

fun strategies(): Null {
    axiom p
    #simp[3 * 2 + 6 = 12]
    #linarith[1 + 1 = 2]
    #auto[p]
    #ring[2 * 2 = 4]
    #peano[∀ k. (k : Nat) → k + 0 = k]
    ∴ ∀ k. (k : Nat) → 2 * k >= k
}

fun typing(): Null {
    var n: Nat = 1
    ∴ n : Int
    ∴ n : Any
}

fun branch(): Null {
    axiom p
    if [p] {
        axiom q
    } else {
        axiom q
    }
    ∴ q
}

fun split(): Null {
    axiom p
    when[p ∨ q] {
        p -> { axiom r }
        q -> { axiom r }
    }
    ∴ r
}

@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    axiom True
}

fun main(): IO[Null] = do {
    basic()
    useGlobal()
    structure()
    quantifiers()
    strategies()
    typing()
    branch()
    split()

    axiom n : Int
    axiom n > 0
    ∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
      n : Int, n > 0
    ∴ n + n > 0

    axiom x : Int
    axiom y : Int
    axiom x <= y
    axiom y <= x
    ∴ x = y

    print("ok")
}
```

Expected output:

```text
ok
```

## Verified

- Probe: `target/wiki-verify/proofs/main.subl`
- Notation probe: `target/wiki-verify/proofs-extra2/` (`¬`, `↔`, `∈`, `≠`)
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/proofs -o target/wiki-verify/out/proofs.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/proofs.sir -o target/wiki-verify/out/proofs
node target/wiki-verify/out/proofs/main.mjs
```
