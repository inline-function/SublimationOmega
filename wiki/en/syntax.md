[中文](../zh/syntax.md) | English

# Syntax

This page describes the surface syntax: tokens, expressions, blocks, patterns,
lambdas, and the newline rules that most often surprise newcomers. The grammar
draft is [`docs/spec/grammar.ebnf`](../../docs/spec/grammar.ebnf); this page explains it
with examples and notes where the implementation is stricter than the draft.

## Lexical structure

### Comments

```subl
// line comment
/* block comment */
```

Block comments do **not** nest. An unterminated block comment is
`E-LEX-UNTERMINATED-COMMENT`.

### Identifiers

Identifiers are Unicode XID sequences and may start with `_`. Examples from the
repository use Chinese identifiers as well as ASCII:

```subl
var 名字 = "小明"
```

`_` alone is a wildcard. It can be declared as a discard binding, but using `_`
as an expression is `E-WILDCARD-MISUSE`.

### Keywords

The lexer recognises:

```text
fun struct type trait axiom theorem root impure mut var if else when do is
with apply run return by forall exists True False Null
```

Several are deliberately not usable in v1: `impure`, `mut`, `unchecked`,
`return` and `by` are either removed features or reserved diagnostics. See
[limitations](limitations.md#removed-or-rejected-features).

`forall` and `exists` are ASCII spellings of `∀` and `∃` in propositions.
`∀`/`∃` are the idiomatic forms.

### Literals

| Literal | Examples | Notes |
|---|---|---|
| `Nat` | `0`, `42` | Decimal, non-negative, arbitrary precision at runtime (BigInt) |
| `Rat` | `1.5`, `0.25` | Decimal point and at least one fractional digit |
| `Str` | `"hello"`, `"line\n"` | Escapes: `\n`, `\t`, `\r`, `\"`, `\\`, `\$` |
| `Bool` | `True`, `False` | `Bool` has the surface definition `type Bool = True \| False` |
| `Null` | `Null` | The unit-like value and type |

There is **no unary minus in expression syntax**. A negative integer expression
is written as subtraction from zero:

```subl
var neg: Int = 0 - 7
```

Inside a *proposition*, the parser accepts `-1` as sugar for `0 - 1` (used in
conformance cases such as `x = -1`). Do not rely on that in ordinary
expressions.

### Operators and precedence

From tightest to loosest:

| Level | Operators | Associativity |
|---|---|---|
| 6 | `*`, `/` | left |
| 5 | `+`, `-` | left |
| 4 | `<`, `<=`, `>`, `>=`, `is`, `..` | left |
| 3 | `==`, `!=` | left |
| 2 | `&&` | left |
| 1 | `\|\|` | left |

Comparisons and `is` produce `Bool`. Arithmetic requires numeric operands.
`&&`/`||` require `Bool`. There is no expression-level `!`; write `x == False`,
compare with `!=`, or use an `if`.

The range operator `..` is discussed [below](#ranges).

## Expressions

An expression is one of:

- a literal, variable, field access, call, or method call;
- `if (...) ... else ...`;
- `when (...) { ... }`;
- `do { ... }`;
- a lambda `{ ... }`;
- a block `{ ... }`;
- `var` binding (inside a block);
- a tuple `(e1, e2, ...)`;
- a proof chain `∵ ... ∴ ...`;
- a binary expression.

### Calls and postfix chains

```subl
f(1, 2)
identity[Nat](3)
xs.length()
tool::deep::triple(3)
p.first
```

The three bracket kinds are distinct:

| Syntax | Meaning |
|---|---|
| `f(x, y)` | value arguments |
| `f[T]` | type arguments / explicit instantiation |
| `f<p>` | evidence/proposition (used by contracts and propositions) |
| `.name` / `.name(args)` | field access / method call |

Module qualification uses `::`, never `.`:

```subl
stdlib::listLength(xs)   // correct
stdlib.listLength(xs)    // E-QUALIFIED-DOT
```

### `if`

```subl
if (x == 0) "zero" else "nonzero"

if (ready) {
    print("go")
}
```

`if` is an expression. Without `else`, the then-branch must have type `Null`.
The condition may bind constructor fields, but only in an `if` condition:

```subl
if (value is Cons(head, tail)) {
    print(toStr(head))
}
```

This binds `head` and `tail` in the then-branch and narrows `value` to `Cons`.
Using `is Ctor(...)` bindings outside an `if` condition is
`E-IS-BINDINGS-OUTSIDE-IF`.

### `when` and patterns

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    _ -> "rat"
}
```

A `when` arm is:

```text
pattern [if guard] ("->" expression | ":>" block)
```

Patterns:

| Pattern | Example | Meaning |
|---|---|---|
| Constructor | `Nil`, `Leaf` | Match a nullary constructor |
| Constructor with fields | `is Cons(h, t)` | Test and bind fields |
| Tuple | `is (a, b)` or `(a, b)` | Destructure a tuple |
| Literal | `0`, `"ok"`, `True` | Match a literal value |
| Wildcard | `_` or `else` | Match anything |
| Binding | `x` | Bind the whole scrutinee (when `x` is not a constructor) |
| Guard | `is Cons(h, t) if h > 0` | Match plus a Boolean condition |

The first matching arm wins. `when` must be exhaustive:

- for a union, cover every constructor (or use `_`/`else`);
- for `Bool`, cover `True` and `False`;
- for a numeric or trait type, cover the relevant type branches or use `_`;
- otherwise the checker reports `E-NOT-EXHAUSTIVE`.

A block arm uses `:>`:

```subl
fun printList(xs: stdlib::List[Nat]): IO[Null] = when(xs) {
    stdlib::Nil -> print("end")
    is stdlib::Cons(h, t) :> {
        do {
            print(toStr(h))
            printList(t)
        }
    }
}
```

Use `:>` when you mean a block. `-> { ... }` is parsed as a **lambda value**,
not a block; if the expected type is not a function, the checker warns
`W-ARROW-BLOCK` and suggests `:>`.

### Blocks, `var`, and values

```subl
fun main(): IO[Null] {
    var x = 2
    var y: Nat = x + 3
    print(toStr(y))
}
```

- A block is `{ statement* expression? }`.
- Statements are separated by a newline or `;`.
- The value of a block is its final expression; if there is no final expression,
  the value is `Null`.
- There is no assignment and no early `return`. `var` binds once; shadowing a
  name is allowed and creates a distinct binding.

Statements may be:

```text
var x = expr
var x: T = expr
var (a, b) = expr
var x <- ioAction
fun local(...): T = expr
axiom prop
∵ prop, ... ∴ prop
∴ prop
if [prop] { ... } else { ... }
when [prop] { ... }
#strategy[prop]
∃ x = value . prop
expr
```

`do { ... }` is the explicit IO sequencing scope; see [IO](io.md).

### Tuples and destructuring

Tuple values need at least two elements:

```subl
var t = (1, "a", True)
var (n, s, b) = t
```

Tuple types are written `(Nat, Str, Bool)`. `(T)` is grouping, not a
one-element tuple.

Destructuring works in `var` and lambda parameters:

```subl
var (a, b) = pair
var f = { (x, y) => x + y }
```

Component type annotations are not allowed in `var` or lambda destructuring
(`E-DESTRUCTURE-TYPE`); they are allowed in tuple `is` patterns:

```subl
if (t is (n: Nat, s: Str)) { ... }
```

### `is` expressions

`x is T` is a Boolean expression. It performs a runtime test and narrows in
`if`/`when` branches:

```subl
if (x is Nat) "nat" else "not nat"
var ok = value is (Nat, Str)
```

`is` is value-aware for numeric types:

- an integral `Rat` is `Int`;
- a non-negative `Int` or integral `Rat` is `Nat`.

So `3.0 is Int` is `True`, `3.0 is Nat` is `True`, and `3.5 is Int` is
`False`. See [types](types.md#value-aware-is).

### Lambdas

```subl
var inc: (Nat) => Nat = { x => x + 1 }
var add: (Nat, Nat) => Nat = { x, y => x + y }
var swap = { (a, b) => (b, a) }
var zero: () => Nat = { 7 }
var nothing = { }
```

Forms:

| Form | Meaning |
|---|---|
| `{ x => e }` | one parameter |
| `{ x, y => e }` | two parameters |
| `{ (a, b) => e }` | one destructured tuple parameter |
| `{ e }` | zero parameters when the expected type is `() => T`; if the expected type is a unary function, `$` is the implicit parameter |
| `{ }` | zero parameters, value `Null`; can be wrapped as `IO[Null]` |
| `{ [T] (x: T) => x }` | rank-1 generic lambda |

Inside an implicit single-parameter lambda, `$` is the parameter, like Kotlin's
`it`:

```subl
xs.filter({ $ != 0 })
```

In a function contract, `$` is instead the return value. The two uses are
contextual; see [contracts](contracts.md#dollar-and-n).

### Ranges

The working tree adds inclusive ranges:

```subl
var xs = 1..10        // List[Nat] = [1, 2, ..., 10]
var empty = 10..1     // List[Nat] = []
```

Semantics:

- both endpoints must be `Nat`;
- the result is `List[Nat]`;
- the range is **inclusive** of both endpoints;
- if `start > end`, the result is the empty list;
- it is ordinary `List[Nat]`, so list functions accept it:

```subl
print(toStr(stdlib::listSum(1..10)))       // 55
print(toStr(stdlib::listLength(1..10)))    // 10
```

The syntax lowers to `stdlib::range(start, end)`, so a `stdlib` mount is
required. The conformance case
[`range-basic`](../../tests/conformance/cases/range-basic/main.subl) checks
inclusive endpoints, the empty range, a one-element range, expression endpoints
and use with `listMap`. The range operator has the precedence of comparison
operators (level 4); parenthesize mixed expressions when in doubt:

```subl
var a = 1 + 1..3 * 2       // 2..6
var b = stdlib::listMap(1..3, { x: Nat => x * x })
```

### Trailing commas

Trailing commas are accepted in comma-separated lists, including struct fields,
parameters, call arguments, type arguments and patterns:

```subl
struct Pair3[A, B, C](
    first: A,
    second: B,
    third: C,
)

fun sum3(
    a: Nat,
    b: Nat,
    c: Nat,
): Nat = a + b + c

var p = Pair3(1, 2, 3,)
print(toStr(sum3(p.first, p.second, p.third,)))
```

A trailing comma is **not** a statement separator. Statements and `when` arms
still need a newline or `;` between them (`E-PARSE-EXPECTED-SEPARATOR`).

## Newlines and statement termination

The lexer emits `Newline` tokens. Their meaning depends on context:

- At top level (`in_block == 0`), newlines are trivia.
- Inside parentheses, brackets and braces opened by a call/type/argument list,
  newlines are trivia (the parser tracks nesting).
- Inside a `{ ... }` block, a newline or `;` ends a statement or a `when` arm.

Consequences:

1. **Keep the first token of a `when` arm body on the same line as `->` or
   `:>`.** This is valid:

   ```subl
   when(x) {
       Nil -> 0
       is Cons(h, t) :> {
           h + 1
       }
   }
   ```

   This fails with a parse error because the newline ends the arm before the
   expression starts:

   ```subl
   when(x) {
       Nil ->
           0
   }
   ```

   Use `:> { ... }` for multi-line bodies, or put the expression on the arrow
   line.

2. The same rule applies to `var x =` inside a block: keep the first token of
   the initializer on the `=` line, or wrap the expression in parentheses.

3. Long expressions can span lines inside parentheses or argument lists:

   ```subl
   var total = stdlib::listSum(
       stdlib::listMap(xs, { x: Nat => x * 2 }),
   )
   ```

## Common syntax errors

| Diagnostic | Typical cause | Fix |
|---|---|---|
| `E-PARSE-EXPECTED-EXPR` after `->` | Arm body starts on the next line | Put it on the arrow line or use `:> { ... }` |
| `E-PARSE-EXPECTED-ARROW` | Used `=>` in a `when` arm | `when` arms use `->` or `:>`; `=>` is only for function types and lambdas |
| `E-PARSE-EXPECTED-SEPARATOR` | Two statements/arms on one line without `;` | Insert `;` or a newline |
| `E-PARSE-EXPECTED-FATARROW` | Lambda parameters without `=>` | Write `{ x => ... }` |
| `E-LAMBDA-EMPTY-ARROW` | `{ x => }` | Give the lambda a body or remove the arrow |
| `E-UNBOUND-NAME` | Typo or out-of-scope name | Bind it or qualify it |
| `E-QUALIFIED-DOT` | `stdlib.List` | Use `stdlib::List` |
| `W-ARROW-BLOCK` | `-> { ... }` | Use `:>` for a block arm |

More runtime/type/proof errors are covered in
[limitations](limitations.md#troubleshooting).