# Basics

[Back to English Wiki](../README.md) | [中文](../../zh/language/basics.md)

> The code on this page was run from `target/wiki-verify/basics/`; expected output is at the bottom.

## Source files and entry point

- `.subl`: a normal source file. The top level holds `fun` / `struct` / `type` / `trait` / `axiom` declarations.
- `.subs`: a script. Top-level statements are accepted and wrapped into `main` automatically.
- Entry point:

```subl
fun main(): IO[Null] = print("hello")
```

`main` returns `IO[Null]`; `print` is itself an `IO` action.

## Comments

```subl
// line comment
/* block comment
   may span lines */
```

## Values

```subl
0                 // Nat
7                 // Nat
1.5               // Rat (rational)
"hello"           // Str
True              // Bool
False             // Bool
(1, "pair", True) // a 3-tuple
```

`Int` can represent negative numbers, but there is no unary minus. Write `0 - 7`; see [Current limitations](../guides/limitations.md).

### Strings

Strings support escapes such as `\n` and `\t`.

**Strings do not interpolate**: `"hello, $who"` prints the literal text `hello, $who`.

```subl
var who = "world"
print(who)           // world
print("hello, $who") // hello, $who
```

To concatenate strings, mount the standard library and use `strConcat`:

```subl
stdlib::strConcat("hello, ", who)
```

## Variables

Variables are introduced with `var`. **There is no assignment statement**, so a binding cannot be reassigned:

```subl
var n = 1
var m = n + 1
print(toStr(m))   // 2
```

Writing `n = 2` is a syntax error (see [Current limitations](../guides/limitations.md)). To “update” a value, bind a new name or express the change with a recursive function.

## Operators

Supported:

```text
+  -  *  /       arithmetic
== != < <= > >=  comparison
&& ||            boolean and / or
```

There is no unary minus and no `%`:

- Negative number: `0 - 7`
- Remainder: `a - (a / b) * b` (in an integer context)

### The result of `/`

`/` produces a `Rat` by default:

```subl
print(toStr(7 / 2))       // 7/2
print(toStr(3 / 2))       // 3/2
```

When the expected type is `Nat` or `Int`, integer division is used:

```subl
var a = 7
var b = 2
var q: Nat = a / b
print(toStr(q))           // 3
```

`Rat` values print as fractions:

```subl
var r = 3.5
var s = 1.25
print(toStr(r + s))       // 19/4
print(toStr(r / s))       // 14/5
```

## Conditionals

`if` requires parentheses and both branches produce values:

```subl
var label = if (n == 0) "zero" else "nonzero"
```

Branches may also be blocks:

```subl
if (n == 0) {
    print("zero")
} else {
    print("many")
}
```

A block's value is its last expression.

## Sequencing IO with `do`

`print` is an `IO` action. Use `do { ... }` to sequence several actions:

```subl
fun main(): IO[Null] = do {
    print("a")
    print("b")
}
```

Without `do`:

```subl
fun main(): IO[Null] {
    print("a")
    print("b")
}
```

only the last `IO` action runs, so output is just `b`, and the compiler emits a `W-UNUSED-IO` warning. **That warning usually means a missing `do`.**

## Complete example

```subl
// line comment
/* block comment
   may span lines */

fun main(): IO[Null] = do {
    var who = "world"
    print(who)
    print("hello, $who")          // $who is ordinary text here
    print("a\tb\nc")

    var n = 1
    var m = n + 1
    print(toStr(m))

    var a = 7
    var b = 2
    print(toStr(a + b))
    print(toStr(a - b))
    print(toStr(a * b))
    print(toStr(a / b))           // Rat by default: 7/2
    var q: Nat = a / b
    print(toStr(q))               // expected Nat: integer division 3
    print(toStr(a == b))
    print(toStr(a != b))
    print(toStr(a > b && b > 0))
    print(toStr(a == 7 || b == 7))

    var r = 3.5
    var s = 1.25
    print(toStr(r + s))
    print(toStr(r / s))
    print(toStr(3 / 2))           // Rat by default

    var t = (1, "pair", True)
    print(toStr(t is (Nat, Str, Bool)))
}
```

Expected output:

```text
world
hello, $who
a	b
c
2
9
5
14
7/2
3
false
true
true
true
19/4
14/5
3/2
true
```

## Reserved words and operators

These identifiers are keywords and cannot be used as variable, field or module
names:

```text
fun struct type trait axiom theorem root impure mut var
if else when do is with apply run return by
forall exists True False Null
```

Common operators:

| Operator | Meaning | Notes |
|---|---|---|
| `+ - * /` | arithmetic | `/` defaults to `Rat`; annotate `Nat` for integer division |
| `%` | modulo | `Nat` / `Int` only |
| `-x` | unary minus | result is `Int`; a `Rat` operand stays `Rat` |
| `!p` | logical negation | `p` must be `Bool` |
| `s[i]` | string index | `i : Nat`, returns a one-character `Str`; requires stdlib |
| `== != < <= > >=` | comparisons | |
| `&& \|\|` | boolean connectives | never leave the operator alone at end of line |

## Verified

- Probe: `target/wiki-verify/basics/main.subl`
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/basics -o target/wiki-verify/out/basics.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/basics.sir -o target/wiki-verify/out/basics
node target/wiki-verify/out/basics/main.mjs
```
