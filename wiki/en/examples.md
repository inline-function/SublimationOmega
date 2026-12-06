[中文](../zh/examples.md) | English

# Examples

Every program under [`examples/`](../../examples/) is compiled by
[`scripts/run-examples.ps1`](../../scripts/run-examples.ps1) and compared with
its `expected.txt`. The examples are the best end-to-end documentation of the
language: they are small enough to read and large enough to exercise the type
checker, prover and IO runtime.

Run one example:

```powershell
cargo run -p subl-frontend -- check examples/calculator
cargo run -p subl-frontend -- emit examples/calculator -o demo.sir
cargo run -p subl-backend-js -- build demo.sir -o dist
node dist/main.mjs
```

Run all:

```powershell
./scripts/run-examples.ps1
```

## Overview

| Example | Highlights | Output |
|---|---|---|
| [`hello.subl`](../../examples/hello.subl) | Smallest pipeline: `main`, `print` | `hello` |
| [`calculator/`](../../examples/calculator/main.subl) | ADT, recursive evaluator, `Result`, `$n` contract | `13`, `error`, `5` |
| [`inventory/`](../../examples/inventory/main.subl) | Records, `List`, higher-order functions, `Show` | see below |
| [`sorting/`](../../examples/sorting/main.subl) | Comparators as values, `listSort`/`listFilter`/`listMap` | see below |
| [`traits/`](../../examples/traits/main.subl) | Trait values, witnesses, implicit upcast | `24`, `10` |
| [`mutual/`](../../examples/mutual/main.subl) | Mutual recursion + size-change termination | `3`, `odd`, `even` |
| [`text-io/`](../../examples/text-io/main.subl) | `IO`, `do`, `<-`, file roots | `HELLO OMEGA` |
| [`proofs/`](../../examples/proofs/) | Propositional, quantifier, arithmetic and induction proofs | `ok` |
| [`large-interpreter/`](../../examples/large-interpreter/main.subl) | Multi-module lexer/parser/evaluator, generics, traits, contracts | a long transcript |

Each example directory (when it uses `stdlib`) has a `.settings` file:

```text
mount stdlib ../../stdlib
```

## `hello.subl`

```subl
fun main(): IO[Null] = print("hello")
```

This is the smallest complete program. It uses only the `print` builtin, so it
can be compiled as a single file.

## `calculator`

[`calculator/main.subl`](../../examples/calculator/main.subl) defines an
expression ADT:

```subl
struct Lit(value: Int)
struct Add(lhs: Expr, rhs: Expr)
struct Sub(lhs: Expr, rhs: Expr)
struct Mul(lhs: Expr, rhs: Expr)
struct Div(lhs: Expr, rhs: Expr)
type Expr = Lit | Add | Sub | Mul | Div
```

The evaluator returns `stdlib::Result[Int, Str]`, so division by zero is a
value:

```subl
fun eval(e: Expr): stdlib::Result[Int, Str] = when(e) {
    is Lit(v) -> stdlib::Ok(v)
    is Add(a, b) -> when(eval(a)) {
        is stdlib::Ok(x) -> when(eval(b)) {
            is stdlib::Ok(y) -> stdlib::Ok(x + y)
            is stdlib::Err(msg) -> stdlib::Err(msg)
        }
        is stdlib::Err(msg) -> stdlib::Err(msg)
    }
    // ...
}
```

The contract example uses `$2`:

```subl
// The divisor must be provably non-zero at the call site.
fun safeDiv(a: Int, b: Int)<$2 != 0>: Int = a / b
```

`main` builds `Add(Lit(1), Mul(Lit(2), Sub(Lit(10), Lit(4))))`, evaluates it,
checks an error case, and calls `safeDiv(10, 2)`. Output:

```text
13
error
5
```

This example exercises nested `when`, `Result` propagation, `$n`, and the
call-site precondition check.

## `inventory`

[`inventory/main.subl`](../../examples/inventory/main.subl) models items and
uses higher-order list functions:

```subl
struct Item(sku: Str, price: Nat, qty: Nat)

fun Item.show(): Str = self.sku

fun itemTotal(it: Item): Nat = it.price * it.qty

fun joinSkus(acc: Str, it: Item): Str =
    stdlib::strConcat(acc, stdlib::strConcat(it.sku, ";"))
```

It builds a `stdlib::List[Item]`, sums `price * qty`, filters cheap items,
sorts by price with a comparator lambda, folds the names, and upcasts an `Item`
to `stdlib::Show`:

```subl
var shown: stdlib::Show = Item("apple", 3, 2)
print(shown.show())
```

Output:

```text
25
2
kiwi;apple;pear;
apple
```

## `sorting`

[`sorting/main.subl`](../../examples/sorting/main.subl) is the comparator
example:

```subl
var byAge = stdlib::listSort(people, { a, b => a.age < b.age })
print(stdlib::listFold(byAge, "", joinNames))

var older = stdlib::listFilter(people, { p => p.age > 28 })
print(stdlib::listFold(older, "", joinNames))

print(toStr(stdlib::listSum(stdlib::listMap(people, { p => p.age }))))
```

Output:

```text
alice,bob,carol
bob,carol
90
```

It shows functions as values, explicit lambda parameter types, and the
`listSort`/`listFilter`/`listMap` family.

## `traits`

[`traits/main.subl`](../../examples/traits/main.subl) defines an interface and
two implementations:

```subl
trait Area { fun area(): Nat }

struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

struct Rect(w: Nat, h: Nat)
fun Rect.area(): Nat = self.w * self.h

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

`main` calls `total(Circle(2), Rect(3, 4))` and upcasts a `Rect` to `Area`:

```subl
var shape: Area = Rect(2, 5)
print(toStr(shape.area()))
```

Output:

```text
24
10
```

This is the shortest demonstration of structural satisfaction, witness
construction and dictionary dispatch.

## `mutual`

[`mutual/main.subl`](../../examples/mutual/main.subl) uses a tree and two
mutually recursive predicates:

```subl
struct Node(value: Nat, next: Tree)
struct Leaf
type Tree = Node | Leaf

fun evenDepth(t: Tree): Bool = when(t) {
    Leaf -> True
    is Node(_, n) -> oddDepth(n)
}

fun oddDepth(t: Tree): Bool = when(t) {
    Leaf -> False
    is Node(_, n) -> evenDepth(n)
}
```

Each recursive edge descends into `n` (the `next` field), so the size-change
checker accepts the SCC. Output:

```text
3
odd
even
```

## `text-io`

[`text-io/main.subl`](../../examples/text-io/main.subl):

```subl
fun main(): IO[Null] = do {
    stdlib::writeFile("note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

Output:

```text
HELLO OMEGA
```

It demonstrates `do`, `<-`, and real file system roots. The file is written in
the process working directory of the generated program.

## Proof examples

Most proof examples print `ok`; the point is that they **compile**.
`context-filter` is the exception: it also prints a computed list length (`1`).

### `proofs/propositional`

[`propositional/main.subl`](../../examples/proofs/propositional/main.subl)
covers implication chains, conjunction elimination, arithmetic consequences and
strategies:

```subl
axiom p
axiom p → q
axiom q → r
∵ p ∴ r

axiom a ∧ b
∴ a

axiom x : Nat
axiom x > 3
∴ x > 0

#simp[3 * 2 + 6 = 12]
#linarith[1 + 1 = 2]
#auto[p]
```

### `proofs/quantifiers`

[`quantifiers/main.subl`](../../examples/proofs/quantifiers/main.subl) uses
untyped binders with domain premises and witness search:

```subl
axiom ∀ n. (n : Nat) → n >= 0

fun hasWitness()<∃ k. (k : Nat) ∧ k + 1 = 2>: Null {
    axiom True
}
```

`main` proves `∴ ∃ k. (k : Nat) ∧ k + 1 = 2` and calls the quantified
postcondition functions.

### `proofs/linear-arithmetic`

[`linear-arithmetic/main.subl`](../../examples/proofs/linear-arithmetic/main.subl)
shows antisymmetry, Farkas-style non-negativity, strict gaps and rational
linear arithmetic:

```subl
axiom a : Int
axiom b : Int
axiom a <= b
axiom b <= a
∴ a = b

axiom r : Rat
axiom r > 0
axiom r < 1
∴ r + r < 2
```

### `proofs/nat-induction`

[`nat-induction/main.subl`](../../examples/proofs/nat-induction/main.subl)
states quantified Nat goals:

```subl
fun doubleNonneg()<∀ n. (n : Nat) → 2 * n >= n>: Null { axiom True }
fun successorBigger()<∀ n. (n : Nat) → n < n + 1>: Null { axiom True }
fun zeroIdentity()<∀ n. (n : Nat) → n + 0 = n>: Null { axiom True }
```

### `proofs/adt-induction`

[`adt-induction/main.subl`](../../examples/proofs/adt-induction/main.subl)
proves the append/length homomorphism and a symbolic `nlist` unfolding:

```subl
∴ ∀ xs. (xs : stdlib::List[Nat]) →
     ∀ ys. (ys : stdlib::List[Nat]) →
     stdlib::listLength(stdlib::listAppend(xs, ys))
       = stdlib::listLength(xs) + stdlib::listLength(ys)
```

### Other proof examples

- [`theorem-library`](../../examples/proofs/theorem-library/main.subl) —
  `@theorem` registration and reuse.
- [`strategies`](../../examples/proofs/strategies/main.subl) — `#simp`,
  `#linarith`, `#auto`.
- [`proof-if`](../../examples/proofs/proof-if/main.subl) — `if[p]` common facts.
- [`case-analysis`](../../examples/proofs/case-analysis/main.subl) — `when[p ∨ q]`.
- [`irrational-power`](../../examples/proofs/irrational-power/main.subl) —
  non-constructive existence with uninterpreted `Pow`/`Rational`/`Irrational`.
- [`context-filter`](../../examples/proofs/context-filter/main.subl) — the
  `$filter` companion example; output `1`.

## `large-interpreter`

[`large-interpreter/`](../../examples/large-interpreter/README.md) is the
multi-module showcase. It implements a mini language:

```text
expr ::= number | true | false | ident
       | expr (+|-|*|/|==|!=|<|<=|>|>=) expr
       | expr && expr | expr || expr
       | -expr | (expr)
       | if (expr) then expr else expr
       | let ident = expr in expr
       | ident ( expr, ... )
```

Modules:

| Module | Responsibility |
|---|---|
| `syntax` | token unions, expression AST, names, precedence |
| `lexer` | character scanner over a JSON-encoded source string |
| `parser` | recursive descent + `Result` errors |
| `eval` | `Int` evaluator, environment, builtins |
| `pretty` | precedence-aware renderer |
| `data` | generic `Stack[T]`, `Queue[T]`, Nat-list utilities, `Render` |
| `laws` | postconditions, `#ring`, preconditions, list contracts |
| `main` | program suite and demos |

The driver demonstrates ADTs, generic containers, traits, contracts, `do`,
`print`, and fuel-based termination. Its
[`expected.txt`](../../examples/large-interpreter/expected.txt) is a long
transcript; run it to see the full output.

## Reading order for examples

If you are learning the language, read in this order:

1. `hello.subl`
2. `calculator` (ADTs and `Result`)
3. `traits` (interfaces and witnesses)
4. `sorting` and `inventory` (higher-order list code)
5. `mutual` (termination)
6. `text-io` (effects)
7. `proofs/propositional` → `proofs/quantifiers` → `proofs/linear-arithmetic`
8. `proofs/nat-induction` and `proofs/adt-induction`
9. `large-interpreter` (everything together)

The [missing features](limitations.md) page explains what these programs
deliberately avoid.