# Proofs (gentle introduction)

[中文版](../../zh/language/proofs.md) · [Contracts](contracts.md)

This page is for readers who have never written a proof. Good news:
in Sublimation Omega most proofs are one line, and the compiler's
prover does the fiddly steps for you. Think of the prover as a careful
calculator for logic: you state what should be true, it checks.

## The smallest proof: facts in, conclusion out

```subl
fun main(): IO[Null] = do {
    axiom p
    axiom p → q
    ∴ q
    print("ok")
}
```

```text
ok
```

Read it as: "assume `p` … assume `p → q` … therefore `q`." The `∴`
(thus/therefore) statement is an *obligation*: the compiler must not
finish compiling until the prover derives `q` from the facts. If it
can't, you get `E-CANNOT-PROVE`.

You already met the other pieces:

- `axiom P` — tells the prover "take P as a given fact". It is a promise
  *you* make. `subl-frontend axioms <path>` lists top-level axioms so
  promises stay visible. Use axioms sparingly and honestly.
- `∴ P` — "prove P now, from the facts in scope". (`assert`-style.)

## Theorems: proofs you package

A `@theorem` function returns `Null<proposition>`: its whole job is
that proposition, and it is erased at runtime (proofs don't execute).
Strategies like `#ring` instruct the prover how to search:

```subl
@theorem
fun addComm(a: Nat, b: Nat): Null<a + b = b + a> {
    #ring[a + b = b + a]
}
```

`#ring` normalises ring expressions, so commutativity is one step.
The standard library ships five such theorems in
`stdlib/theorems.subl` (`addComm`, `addAssoc`, `addZero`, `mulOne`,
`mulZero`).

## Arithmetic contradictions (Farkas)

Linear arithmetic goals are handled by a Farkas-style engine: it finds a
non-negative combination of hypotheses that yields a contradiction.

```subl
fun impossible(x: Int, y: Int, z: Int)<x <= y ∧ y <= z ∧ z < x>: Nat<False> = 0
```

`x ≤ y ≤ z < x` cannot hold, so `<False>` (anything) follows. This
pattern is how "these assumptions are inconsistent" goals are proved.

## Quantifiers

Propositions can quantify: `∀ n. (n : Nat) → n >= 0` ("for every natural
`n`…"), `∃ k. …` ("there exists a `k` such that…"), and even unique
existence `∃! x. …`. A common trick for universal goals is to state the
goal as a contract and give a trivial `axiom True` body — the prover
then does the induction/quantifier work:

```subl
fun doubleNonneg()<∀ n. (n : Nat) → 2 * n >= n>: Null {
    axiom True
}
```

## Strategy names

Proof bodies use `#name[goal]` statements. The current registry
(`crates/subl-frontend/src/strategy.rs`) has sixteen:

| Strategy | Behaviour (short) |
|---|---|
| `#simp` | simplify / normalise |
| `#rw` | rewrite with facts |
| `#ring` | ring normalisation (commutative ring identities) |
| `#linarith` | linear arithmetic |
| `#omega` | integer/Nat arithmetic |
| `#decide` | bounded decision procedure |
| `#cases` | case split |
| `#induction` | induction |
| `#inst` | instantiate hypotheses |
| `#apply` | apply a known implication |
| `#contradiction` | derive a contradiction |
| `#split` | split conjunctions |
| `#intro` | introduce implication premises |
| `#exact` | a fact matches exactly |
| `#auto` | try the prover engines in sequence (default profile only) |
| `#blast` | aggressive search (default profile only) |

Profiles: a project (or a `.settings` in a subtree) can declare
`profile kernel`. In kernel modules `#auto` and `#blast` are banned
(`E-STRATEGY-NOT-IN-PROFILE`) — foundations code must say *which*
strategy it used. Audit any project with `subl-frontend profiles <dir>`.

## `prove`-style blocks and `exists`

To prove an existential, supply a witness with an `∃ x = v . P` proof
statement inside the block; to *use* one, `obtain` eliminates it,
introducing a fresh name plus its property. Single-expression forms
exist too: `{ p by { …proof… } => body }` proves `p` then evaluates
`body` with `p` in scope.

## What the prover refuses to do (today)

- Non-linear arithmetic goals such as `n * n` identities with variable
  exponents — `E-STRATEGY-FAIL` / `E-CANNOT-PROVE`.
- Arbitrary induction over user recursive functions; some container
  lemmas still rest on in-body `axiom`s (see `stdlib/list.subl` header
  comment — the file is honest about which postconditions are proven
  and which are assumed).
- There is no proof *term* checked by a kernel: the prover answers
  yes/no (with internal certificates). The Lean formalisation in
  `formal/` models the core language semantics, not this search.

## Beginner's checklist

1. State the goal with `∴` or as a contract.
2. Gather facts: `axiom`s, function contracts you've called, branch
   conditions. The prover sees those automatically.
3. If stuck, add a strategy hint (`#ring`, `#linarith`, `#auto`).
4. If it still fails, shrink the goal — split it with `∧` or weaken it —
   rather than adding stronger `axiom`s.
