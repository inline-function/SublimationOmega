# Examples

[中文](../zh/12-examples.md) | English

The examples under `examples/` are the best material for learning syntax and
checking the compiler. Each has a clear theme.

Run every project with `main.subl`:

```powershell
.\scripts\run-examples.ps1
```

It compiles, emits, runs, and compares with each `expected.txt`. `hello.subl` is a
single-file example and is compiled manually.

## 1. `hello.subl`

Smallest complete pipeline:

```subl
fun main(): IO[Null] = print("hello")
```

Output:

```text
hello
```

Learning points: `main`, `IO[Null]`, builtin `print`.

## 2. `calculator/`

An evaluator built from unions and recursion:

```subl
struct Lit(value: Int)
struct Add(lhs: Expr, rhs: Expr)
struct Sub(lhs: Expr, rhs: Expr)
struct Mul(lhs: Expr, rhs: Expr)
struct Div(lhs: Expr, rhs: Expr)
type Expr = Lit | Add | Sub | Mul | Div
```

Evaluation returns `Result[Int, Str]`; division by zero is a value, not a crash:

```subl
fun eval(e: Expr): stdlib::Result[Int, Str] = when(e) {
    is Lit(v) -> stdlib::Ok(v)
    is Add(a, b) -> ...
    is Div(a, b) -> ...
}
```

Learning points:

- unions + recursion
- `Result` propagation
- exhaustive `when`
- precondition `<$2 != 0>`
- multi-module `.settings`

Output:

```text
13
error
5
```

## 3. `inventory/`

An immutable inventory report:

```subl
struct Item(sku: Str, price: Nat, qty: Nat)

fun Item.show(): Str = self.sku

fun itemTotal(it: Item): Nat = it.price * it.qty
```

The driver uses `listMap`, `listFilter`, `listSort`, `listFold`, and a `Show`
witness.

Learning points:

- struct fields
- higher-order functions
- list API
- trait upcast
- lambda inference

Output:

```text
25
2
kiwi;apple;pear;
apple
```

## 4. `sorting/`

Functions as values:

```subl
var byAge = stdlib::listSort(people, { a, b => a.age < b.age })
```

Learning points:

- comparators as arguments
- `listSort`, `listFilter`, `listMap`
- `listFold` for string concatenation

Output:

```text
alice,bob,carol
bob,carol
90
```

## 5. `traits/`

Structural interfaces:

```subl
trait Area { fun area(): Nat }

struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

Learning points:

- trait declaration
- extension implementation
- implicit upcast
- witness dispatch

Output:

```text
24
10
```

## 6. `text-io/`

Effects as values:

```subl
fun main(): IO[Null] = do {
    stdlib::writeFile("note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

Learning points:

- `IO`
- `do`
- `<-`
- file read/write

Output:

```text
HELLO OMEGA
```

## 7. `mutual/`

Mutual recursion and size-change:

```subl
fun evenDepth(t: Tree): Bool = when(t) {
    Leaf -> True
    is Node(_, n) -> oddDepth(n)
}

fun oddDepth(t: Tree): Bool = when(t) {
    Leaf -> False
    is Node(_, n) -> evenDepth(n)
}
```

Learning points:

- recursive unions
- mutual recursion
- structural decrease

Output:

```text
3
odd
even
```

## 8. `proofs/`

A catalogue of prover capabilities:

| Directory | Theme |
|---|---|
| `nat-induction` | Nat induction and linear arithmetic |
| `adt-induction` | structural induction for append/length |
| `case-analysis` | `when [P]` case split |
| `context-filter` | filter/lambda companion propositions |
| `irrational-power` | non-constructive existence proof |
| `linear-arithmetic` | integer/rational linear arithmetic |
| `proof-if` | `if [P]` case split |
| `propositional` | propositional chains |
| `quantifiers` | universal/existential quantifiers |
| `strategies` | explicit strategies |
| `theorem-library` | `@theorem` declaration and use |

Start with `propositional` and `linear-arithmetic`, then read `context-filter`.

## 9. `large-interpreter/`

The largest example: a small-language interpreter written in Sublimation Omega.

Modules:

```text
syntax/    Token, Expr, Name, precedence
lexer/     character scanner
parser/    recursive descent + precedence
eval/      Int evaluator, environments, builtins
pretty/    precedence-aware printer
data/      Stack[T], Queue[T], NatList, Render trait
laws/      pre/postconditions, #ring, list contracts
main/      test suite and demos
```

It demonstrates:

- a multi-module layout (7 directory modules plus the root)
- recursive ADTs and generic containers
- `Result` propagation
- traits and witnesses
- contracts and `#ring`
- fuel-based termination
- `do`/IO

Output sections:

```text
== programs ==
== errors ==
== tokens ==
== generic stack ==
== generic queue ==
== traits ==
== nat lists ==
== laws ==
```

Suggested reading:

1. `syntax/ast.subl` for the interpreted language’s AST.
2. `lexer/` and `parser/`.
3. `eval/` for environment-based evaluation.
4. `laws/` to connect contracts with implementations.

## 10. How to use the examples

Do not read them all at once. Pick a theme:

- pattern matching: `calculator`
- lists: `inventory`, `sorting`
- traits: `traits`
- IO: `text-io`
- proofs: `proofs/propositional` → `proofs/linear-arithmetic`
- project organization: `large-interpreter`

Change something and rerun:

```powershell
target/debug/subl-frontend.exe check examples/calculator
```

See which step fails first. The error is part of the tutorial.