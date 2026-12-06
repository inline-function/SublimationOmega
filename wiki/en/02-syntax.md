# Syntax

[中文](../zh/02-syntax.md) | English

This chapter describes what code looks like. It is practical rather than
formal.

## 1. What is in a file

A normal `.subl` file only allows declarations at the top level:

- `struct`
- `type`
- `trait`
- `fun`
- `@theorem fun`
- `axiom`

Ordinary statements cannot appear at the top level. Put them in the body of
`main`, or use a `.subs` script.

A `.subs` file wraps top-level statements into a generated `main`:

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

Compile the script file or the containing project.

## 2. Comments

```subl
// line comment

/* block comment
   can span lines */
```

Block comments do not nest.

## 3. Literals

```subl
42          // Nat
3.5         // Rat
"hello"     // Str
True        // Bool
False
```

Common traps:

- **There is no unary minus.** `-7` is not an expression; write `0 - 7`.
- **There is no `%` operator.** Use `stdlib::modNat`.
- **`Null` is a type, not a common literal.** An empty block or an
  `IO[Null]` action produces a `Null` value.
- Strings use double quotes. Escapes: `\n`, `\t`, `\r`, `\"`, `\\`, `\$`.
  There is no interpolation; concatenate with `stdlib::strConcat` or `toStr`.
- Decimal literals need a leading digit: `0.5`, not `.5`.

## 4. Variables

```subl
var x = 1
var y: Nat = 2
```

- `var` binds once. There is no assignment.
- Type annotations can usually be omitted.
- A new binding can shadow an old one in the same scope:

```subl
var x = 1
var x = "now a string"
```

- `_` discards a value:

```subl
var _ = 99
```

Destructuring:

```subl
var pair = (1, "one")
var (n, s) = pair

struct Point(x: Nat, y: Nat)
var p = Point(3, 4)
var (a, b) = p
```

You may annotate the whole pattern, but **not** individual components:

```subl
var (a, b): (Nat, Nat) = (1, 2)   // ok
// var (a: Nat, b: Nat) = ...     // E-DESTRUCTURE-TYPE
```

## 5. Functions

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

Rules:

- Parameter types are mandatory.
- The return type is mandatory.
- The body is either an expression after `=` or a block.
- A block evaluates to its last expression; an empty block evaluates to `Null`.

```subl
fun clampToTen(n: Nat): Nat {
    var capped = if (n > 10) 10 else n
    capped
}
```

Entry point:

```subl
fun main(): IO[Null] = do {
    print("hello")
}
```

`main` must return `IO[Null]`.

## 6. Expressions and operators

Typical expressions:

```subl
1 + 2 * 3
if (x > 0) x else 0 - x
when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(h, t) -> 1 + length(t)
}
f(1, 2)
items.map({ x => x + 1 })
```

Precedence from low to high:

| Precedence | Operators | Meaning |
|---|---|---|
| 1 | `\|\|` | logical or |
| 2 | `&&` | logical and |
| 3 | `==` `!=` | equality |
| 4 | `<` `<=` `>` `>=` `is` `..` | comparison, type test, range |
| 5 | `+` `-` | additive |
| 6 | `*` `/` | multiplicative |
| highest | calls, fields, methods | `f(x)`, `p.x`, `xs.map(...)` |

Examples:

```subl
1 + 2 * 3       // 7
(1 + 2) * 3     // 9
1 + 1..3 * 2    // 2..6
```

The range endpoints are `1 + 1` and `3 * 2`, so the result is
`[2, 3, 4, 5, 6]`.

There is no unary `-`; write negative numbers as `0 - n`. `0 - 7` is inferred
as `Int`.

## 7. `if`

```subl
if (cond) thenExpr else elseExpr
```

Branches may be expressions or blocks:

```subl
fun sign(n: Int): Str =
    if (n > 0) "positive"
    else if (n < 0) "negative"
    else "zero"
```

Without `else`, the result type must be `Null`:

```subl
if (n > 0) { var _ = n }
```

An `if` condition may bind with `is`:

```subl
if (x is stdlib::Cons(head, tail)) {
    print(toStr(head))
}
```

The bindings are visible only in the `then` branch.

## 8. `when`

```subl
when(value) {
    0 -> "zero"
    is stdlib::Cons(head, tail) -> "cons"
    _ -> "other"
}
```

Patterns include:

- literals: `0`, `"ok"`, `True`
- constructors: `is stdlib::Cons(h, t)`, `stdlib::Nil`, `None`
- destructuring: `is Point(x, y)`
- tuples: `is (a, b)` or `is (a: Nat, b: Str)`
- binding/wildcard: `x`, `_`
- guards: `x if x > 0 -> ...`
- `else`: the catch-all

Arm bodies go on the same line, or use a `:>` block:

```subl
when(x) {
    0 :> {
        print("zero")
        0
    }
    _ -> 1
}
```

For `Bool` and finite unions, the compiler checks exhaustiveness and reports
`E-NOT-EXHAUSTIVE` for a missing case.

## 9. `->` versus `:>`

- `->` is followed by an expression.
- `:>` is followed by a block.

```subl
when(x) {
    0 :> {
        var y = 1
        y + 1
    }
    _ -> 0
}
```

If you write:

```subl
0 -> {
    1
}
```

`{ 1 }` is parsed as a zero-argument lambda, usually causing a type error, and
the compiler emits a `W-ARROW-BLOCK` warning telling you to use `:>`.

## 10. Ranges

```subl
1..10        // [1, 2, ..., 10]
1..1         // [1]
5..1         // []
1 + 1..3 * 2 // [2, 3, 4, 5, 6]
```

Rules:

- Both endpoints are `Nat`, and both are inclusive.
- If `start > end`, the result is empty.
- The result is `stdlib::List[Nat]`, not a lazy sequence.
- It lowers to `stdlib::range(start, end)`, so `stdlib` must be mounted.

## 11. Tuples and lambdas

```subl
var p = (1, "one")
var (n, s) = p

var inc = { x => x + 1 }
var add = { a, b => a + b }
var zero = { 7 }
```

- Tuples have at least two elements.
- Lambda parameter types are usually inferred from context.
- When the expected type is a unary function, `$` is the implicit parameter:

```subl
stdlib::listMap(1..3, { $ + 1 })
```

In a function contract, `$` means the return value. Context decides.

### Trailing lambdas

When the last parameter is a function, the lambda can follow the call:

```subl
var nonzero = xs.filter { $ != 0 }
var doubled = xs.map { x: Nat => x * 2 }
var filtered = stdlib::listFilter(xs) { x: Nat => x != 0 }
```

Rules:

- `f { ... }` is equivalent to `f({ ... })` when the only argument is a lambda.
- `f(args) { ... }` appends the lambda as the last argument.
- `receiver.method { ... }` and `receiver.method(args) { ... }` work the same way.
- The brace must be on the same logical line as the call; a brace on the next line is still a normal block/statement.
- `with(x) { ... }`, `x.run { ... }`, and `x.apply { ... }` are separate dedicated forms, not the general trailing-lambda rule.

## 12. Calls, fields, methods

```subl
add(1, 2)
point.x
items.map({ x => x + 1 })
```

Modules use `::`:

```subl
stdlib::listLength(xs)
tool::math::double(3)
```

`.` is for fields and methods; `::` is for modules. `stdlib.listLength` reports
`E-QUALIFIED-DOT`.

## 13. Trailing commas and separators

Trailing commas are allowed here:

```subl
fun f(
    a: Nat,
    b: Nat,
): Nat = a + b

struct Point(
    x: Nat,
    y: Nat,
)

var xs = stdlib::Cons(1, stdlib::Cons(2, stdlib::Nil),)
```

Statements are usually separated by newlines, or by `;`. `when` arms need a
newline or `;` between them. A `->` body cannot start on the next line; keep it
on one line or use `:>`.

## 14. Common syntax errors

| Symptom | Cause | Fix |
|---|---|---|
| `E-PARSE-EXPECTED-EXPR` | newline after `->` | keep it on one line or use `:>` |
| `E-PARSE-EXPECTED-SEPARATOR` | missing newline/`;` between arms | add one |
| `E-PARSE-EXPECTED-IDENT` | extra/missing comma in a parameter list | check the list |
| `W-ARROW-BLOCK` | `-> { ... }` used as a block | use `:> { ... }` |
| `E-QUALIFIED-DOT` | `stdlib.foo` | write `stdlib::foo` |
| `E-PARSE-EXPECTED-EXPR` | wrote `-7` | write `0 - 7` |
| `E-PARSE-EXPECTED-RPAREN` | wrote `7 % 2` | use `stdlib::modNat(7, 2)` |