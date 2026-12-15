# Contracts

[中文版](../../zh/language/contracts.md) · [Proofs](proofs.md)

A contract is a promise attached to a function, written as a small
logical proposition. The compiler checks both ends:

- **Precondition** (before the colon, in `<...>`): every *caller* must
  prove it holds at the call site.
- **Postcondition** (on the return type, in `<...>`): the *function*
  must prove it about its result — and after a call, callers may use it
  as a known fact.

Think of it like a labeled exam paper: the caller must show the
preconditions, the function must show the conclusions.

## Preconditions

```subl
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b

fun main(): IO[Null] = do {
    var y = 2
    axiom y != 0
    print(toStr(safeDiv(10, y)))
}
```

```text
5
```

The `<b != 0>` clause says "only call me when `b` isn't zero". The
caller discharges it with `axiom y != 0` (or a proof, see
[Proofs](proofs.md)); if the caller can't, compilation fails with
`E-CANNOT-PROVE`.

Unicode spellings `≠`, `∧`, `∨`, `¬`, `→` mean the same as their
ASCII-ish counterparts in propositions.

## Postconditions and `$`

In a postcondition, `$` is "the return value":

```subl
fun abs(n: Int): Int<$ >= 0> = if (n < 0) 0 - n else n

fun needNat(n: Nat): Nat = n

fun main(): IO[Null] = print(toStr(needNat(abs(0 - 5))))
```

```text
5
```

Because `abs` guarantees `$ >= 0`, its result can be used where `Nat` is
expected. This is how refined types flow through ordinary code.

## Referring to parameters: `$1`, `$2`, …

Inside contracts, `$1`/`$2`/… refer to parameters by position (named
parameters work too — write the name). `$0` is illegal:
`E-PARAM-REF-INDEX`; referencing `$9` when there are fewer parameters:
`E-PARAM-REF-ARITY`. A `$` outside a contract is `E-DOLLAR-OUTSIDE-POST`
— except inside implicit one-parameter lambdas, where `$` is the
parameter (see [Functions](functions.md)).

## Contracts on receiver extensions

Extension methods get contracts too, with `self` available:

```subl
struct Box(value: Nat)

fun Box.add(n: Nat)<self : Box ∧ n > 0>: Nat<n + 1 > 0> = n + 1
```

(Conformance case `extension-pre-post` verifies this shape.)

## Companion propositions

A call `f(args)` also generates a *companion proposition* written
`f<args>`: "the result of this call satisfies f's contracts". The prover
can use it at the call site, so facts about results flow without
re-deriving them.

## What if the prover can't prove it?

You get `E-CANNOT-PROVE` at the obligation's location. Your options,
from most to least preferred:

1. Give the prover more facts (`axiom`, see [Proofs](proofs.md)) — but
   remember every `axiom` is a promise *you* make; `subl-frontend axioms`
   lists them.
2. Weaken the contract.
3. Add a proof strategy (`#ring[...]`, `#auto[...]`, …) in the body.

Honest limitation: some goals are beyond the prover today (non-linear
arithmetic, certain inductions). See [Limitations](../guides/limitations.md).

## Common mistakes

| Mistake | Error |
|---|---|
| Calling without discharging the precondition | `E-CANNOT-PROVE` at the call |
| `$0` or `$9` in a contract | `E-PARAM-REF-INDEX` / `E-PARAM-REF-ARITY` |
| `$` in a plain expression | `E-DOLLAR-OUTSIDE-POST` |
| Function-type contract mismatch | `E-WITNESS-CONTRACT` (when building trait witnesses) |
