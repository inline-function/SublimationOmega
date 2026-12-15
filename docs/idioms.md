# Idiomatic Sublimation Omega

> A programming philosophy for this language: how to write code that *belongs*
> in Sublimation Omega, not merely code that compiles in it.
> Layout rules (indentation, spacing, wrapping) live in `style-guide.md`;
> this document is about design and proof habits. Written for programmers
> coming from Java, C#, Python, Go, or OCaml.
> Every "good" example below was checked with `subl-frontend check`;
> "bad" examples are marked and shown with the error they produce.

## 1. What "idiomatic" means here

Three pillars, in order:

1. **Pure, total, immutable.** Functions compute values and nothing else.
   All bindings are immutable (no assignment operator at all). Every
   function terminates by structural recursion — the compiler checks it.
   Effects live inside `IO[T]` values and only happen when a `do` block
   (or `main`) runs them.
2. **Types carry guarantees.** The type of a value should say what the
   value *is*, not merely what it is made of. If a state cannot occur,
   give it no constructor.
3. **Proofs are part of the design, not an afterthought.** A precondition
   `<P>` and a postcondition `T<P>` are declarations of intent that the
   compiler verifies. Writing them while designing a function is the
   idiomatic way to specify it; bolting checks on afterwards is not.

If you remember one sentence: **make illegal states unrepresentable, and
make the remaining obligations explicit in the type.**

## 2. The mental shift

| You are used to… | In Sublimation Omega… |
|---|---|
| `x = 5` assignment | a new, shadowing binding: `var x = 5` |
| `null` / `None` | `Option[T]` (`Some` / `None`), or `Null` for unit |
| exceptions for control flow | `Result[T, E]` returned as a value |
| classes + inheritance | `struct` + `trait` + extension functions |
| `for` / `while` loops | structural recursion over the data itself |
| interfaces + implementers | a `trait` whose members are *visible* extension functions |
| stringly-typed state | one union type per state machine |
| runtime asserts | preconditions `<P>`, proved by every caller |
| unit tests written later | `@theorem` laws checked at compile time |

## 3. Model first, logic second

Design the data before the functions. A sum type (`type`) is the tool for
"this value is exactly one of these shapes":

```subl
struct NewOrder(id: Nat)
struct PaidOrder(id: Nat, amount: Nat)
struct ShippedOrder(id: Nat, amount: Nat, tracking: Str)
type OrderState = NewOrder | PaidOrder | ShippedOrder
```

The illegal state "shipped but not paid" has no constructor, so no
function downstream has to guard against it. Compare with the boolean-flag
version:

```subl
// bad: four booleans, 2^4 combinations, most of them nonsense
struct OrderBad(paid: Bool, shipped: Bool, amount: Nat, tracking: Str)
```

Idiomatic rule: **if two fields can disagree, they are one type, not two
fields.**

## 4. Match exhaustively

`when` is the idiomatic way to consume a union. It is checked for
exhaustiveness, and each arm may bind fields (`is Ctor(a, b)`):

```subl
fun describe(o: OrderState): Str = when(o) {
    is NewOrder(_) -> "new"
    is PaidOrder(_, amount) -> if (amount > 0) "paid" else "bad"
    is ShippedOrder(_, _, tracking) -> tracking
}
```

- Prefer a `when` over a chain of `if`s on tags/flags: the compiler then
  proves you handled every state.
- Reach for `_` only when the value is genuinely irrelevant.
- Guards (`p if p > 0 ->`) narrow the branch for the prover; the arm's
  negation flows into later arms.
- A missing arm is `E-NOT-EXHAUSTIVE` — treat that error as design advice:
  a state you forgot to model.

## 5. Small and total

Every function terminates by structural recursion on its own input.
The idiomatic shape recurses on the *subterm*, in the same function:

```subl
fun listLength[T](xs: List[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(_, t) -> 1 + listLength(t)
}

fun treeCount(t: Tree): Nat = when(t) {
    Empty -> 0
    is Leaf(_) -> 1
    is Node(l, r) -> treeCount(l) + treeCount(r) + 1
}
```

- Do not `normalize` first and recurse on the result: the termination
  checker only sees descent on fields of the current argument, so
  recursing on `normalize(xs)` is rejected with `E-NOT-TERMINATING`.
- Mutual recursion through helpers is also rejected; fold the recursion
  into one function, or pass a fuel counter explicitly.
- `fuel` is the escape hatch for genuinely non-structural algorithms
  (divide-and-conquer, Euclidean algorithms). Write the fuel as a plain
  `Nat` parameter decremented by 1, document its meaning, and seed it
  from the input size at the call site. Reaching for `fuel` everywhere
  hides design smells; reaching for it nowhere is dogma.

## 6. Contracts are intent, not defence

Declare what must hold with `<P>` (precondition) and `T<P>`
(postcondition). The caller proves the precondition; your body proves
the postcondition. Inside both, `$` is the result value and `$1`, `$2`,
… are the parameters by position.

```subl
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b

fun half(n: Nat): Nat<n * 2 <= n + n> =
    if (n == 0) { 0 } else { n / 2 }
```

- A missing proof is reported at the *call site*, naming the callee's
  precondition — that is the system working as designed, not a nuisance.
- Put invariants on structs (`struct Positive(n: Int)<n > 0>`): the
  constructor then enforces them, so every use site inherits the fact.
- Postconditions compose: a caller's obligations can reuse the facts a
  callee exported. State the law once, at the lowest level that owns it.
- Narrowing types with postconditions is normal: after `checkPositive`,
  the prover knows the result is positive and can use it downstream.

## 7. Proofs belong to the design

### 7.1 Theorems, not axioms

`@theorem` is a function whose postcondition must be proved; it then
becomes a reusable fact. `axiom` is a trusted assumption — a debt.

```subl
fun addZero(n: Nat): Null<n + 0 = n> { #simp[n + 0 = n] }

fun addCommProof(a: Nat, b: Nat): Null<a + b = b + a> {
    #ring[a + b = b + a]
}
```

Idiomatic rules:

- **No in-body `axiom` placeholders in new code.** If a contract cannot
  be proved yet, say so with a comment (`// TODO(alice): prove, do not
  axiomatize`) and track it; several stdlib container postconditions are
  still axiomed, and that is recorded technical debt, not a pattern to
  copy.
- Build a **lemma ladder**: tiny `@theorem`s (`addZero`, `addComm`) that
  bigger proofs instantiate. Small lemmas are the unit of reuse.
- Prove lemmas about your own types the way `foundations/` does:
  base/step induction as a reusable hypothesis, not inline folklore.

### 7.2 The strategy ladder

Use the weakest strategy that closes the goal, in this order:

1. `#simp[P]` — definitional equality, unfolding, normalization.
2. `#ring[P]` — ring identities over `Nat`/`Int`/`Rat`.
3. `#linarith[P]` — linear arithmetic (Farkas certificates).
4. `#induction[P]` — induction over `Nat` or a user ADT.
5. `#auto[P]` — the full three-engine search; last resort.

`#auto` everywhere hides both performance problems and missing lemmas.
If `#simp` almost works, the missing piece is a lemma, not a bigger
search.

### 7.3 Proof chains

State the derivation like a proof on paper (`∵` = because, `∴` therefore):

```subl
∵ ∀ n. (n : Int) → n + n > 0 | n : Int, n > 0
∴ n + n > 0
```

Premises are facts you `axiom`ed, facts a previous call exported, or
hypotheses of the current function. The one-line form `∴ P` asserts `P`
directly. Keep chains short: each premise is a fact the reader can check.

## 8. IO at the edges

Keep the core pure; put effects in `do` blocks at the boundary:

```subl
fun process(rows: List[Nat]): IO[Null] = do {
    var total = sum(rows)
    print(toStr(total))
}
```

- `sum` above is a pure function; `process` owns the effect.
- Bind IO results with `<-`; a bare `IO` expression in a plain block is
  **not executed** and draws `W-UNUSED-IO`. If it printed nothing,
  that warning is your bug report.
- `var action = readLine()` binds the *action*; `var line <- readLine()`
  binds the *result*. Confusing the two is the classic beginner bug.
- Fallible effects return `Result[T, Str]` as values — no exceptions,
  no hidden failure channels.

## 9. Naming and modules (summary)

Layout details live in `style-guide.md`. The design-level rules:

- Types PascalCase, functions/values camelCase, behaviors named for what
  they *do* (`listLength`, not `getLen`).
- One concept per module; directories are modules; cross-module names are
  fully qualified (`stdlib::List` is written `stdlib::List`, never
  `List`-by-hope).
- A module exports its types and the laws about them; internal helpers
  stay unexported by convention (prefix them by module).

## 10. Anti-patterns

| Anti-pattern | Symptom | Idiomatic fix |
|---|---|---|
| boolean blindness | `Bool` flags that can disagree | one union type per state |
| the universal `Nat` | error codes, counts and ids all `Nat` | distinct structs per concept |
| `Any` escapes | `Any` where a type was needed | name the type; `Any` provides no operations |
| if-chains on tags | nested `if (x is A) … else if (x is B)` | one exhaustive `when` |
| recursion on a computed value | `E-NOT-TERMINATING` on `f(normalize(x))` | recurse on subterms of the input |
| `fuel` everywhere | every function takes a `Nat` nobody explains | structural recursion; fuel only where the algorithm demands it |
| axiom to silence the prover | in-body `axiom` in new code | a lemma, or an honest tracked TODO |
| `#auto` everywhere | slow checks, mystery failures | the strategy ladder (§7.2) |
| defence in depth at runtime | `if (b == 0) Err` inside a function that also has `<b != 0>` | one source of truth: the precondition |
| IO mixed into logic | `print` inside a "calculator" | pure core, `do` shell (§8) |
| redesigning stdlib | local `myLength` next to `stdlib::listLength` | mount `stdlib` and reuse it |

## 11. Refactoring drills

Four before/after pairs. The "after" code is what a reviewer expects to see.

### 11.1 Loop with accumulator → structural recursion

```subl
// before: mutable accumulator mindset (this does not even type-check here)
fun badSum(n: Nat): Nat = n + badSum(n - 1)

// after: recursion on the predecessor, checked for termination
fun sumTo(n: Nat): Nat = if (n == 0) { 0 } else { n + sumTo(n - 1) }
```

### 11.2 Boolean flag state → union type

```subl
// before: (in another language it would be) paid/shipped flags
// after (Subl): see §3 — NewOrder | PaidOrder | ShippedOrder
```

### 11.3 Runtime guard → precondition

```subl
// before: returns a sentinel the caller must remember to check
fun badDiv(a: Nat, b: Nat): Int = if (b == 0) { 0 - 1 } else { a / b }

// after: the contract is the guard, and the prover enforces it at call sites
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b
```

### 11.4 Test written later → law written now

```subl
// instead of a test that abs(-3) == 3, state the law and let the checker run it
fun abs(n: Int): Int<$ >= 0> = if (n < 0) { 0 - n } else { n }
```

## 12. Pre-commit checklist

Ask these before committing Subl code:

1. Can an illegal state be constructed in my types? If yes, split the type.
2. Does every `when` handle every constructor (or justify `_`)?
3. Does recursion descend on a subterm of the argument?
4. Are preconditions/postconditions stated where the intent lives?
5. Did any new in-body `axiom` appear? If so, is there a tracked TODO?
6. Is the weakest sufficient strategy used (`#simp` before `#auto`)?
7. Is IO confined to `do` blocks, with `<-` bindings where results are used?
8. Did I reuse `stdlib` instead of re-deriving it locally?
9. Are names intent-bearing and formatted per `style-guide.md`?
10. Would a reader understand the argument of this proof without running it?
