# Language basics

[中文版](../../zh/language/basics.md) · [Types](types.md) · [Functions](functions.md)

## Comments

Two kinds, like many languages:

```subl
// a one-line comment
/* a block comment
   spanning lines */
```

An unterminated block comment is a lexical error (`E-LEX-UNTERMINATED-COMMENT`).

## Entry points

`.subl` programs enter at `main`. `.subs` script files instead run their
top-level statements in order (see [Getting started](../getting-started.md)).

```subl
fun main(): IO[Null] = print("hello")
```

`main` must return an IO action; see [Effects](effects.md) for why.

## Values and literals

| Kind | Examples | Notes |
|---|---|---|
| `Nat` | `0`, `42` | natural numbers (0, 1, 2 …), arbitrary precision |
| `Int` | `0 - 7` | integers; write negative numbers this way or as `0 - 7` in expressions |
| `Rat` | `3 / 2`, `1.5` | exact rationals; `toStr(3 / 2)` is `"3/2"`, `toStr(1.5 + 0.5)` is `"2"` |
| `Str` | `"hello"` | text; concatenate with the standard library's `strConcat` |
| `Bool` | `True`, `False` | spelled with a capital — treat them as two tiny values |
| `Null` | `Null` | "no value", like `()` |
| Tuple | `(1, "a", True)` | a fixed-size bundle of values |

Operators: arithmetic `+ - * /`, comparisons `== != < <= > >=`,
and the logical `&&` `||` `!`. Proposition symbols `∧ ∨ ¬ → ∈`
appear in contracts and proofs (see [Proofs](proofs.md)).

One special feature: `/` is *context-sensitive*. With no expected type it
produces a `Rat` (`3 / 2` is `3/2`). Where an `Int` or `Nat` is expected it
does integer division instead:

```subl
fun idiv(a: Int, b: Int): Int = a / b

fun blockInteger(): Nat { 3 / 2 }
fun blockRational(): Rat { 3 / 2 }
```

`idiv(3, 2)` is `1`, `blockInteger()` is `1`, `blockRational()` is `3/2`.

## `var` bindings and `do` blocks

`var name = expr` introduces a local binding. Bindings are immutable —
there is no assignment operator — but you may *shadow* a name by declaring
it again; the new binding wins in its scope:

```subl
fun main(): IO[Null] = do {
    var x = 1
    var x = x + 1
    print(toStr(x))
}
```

```text
2
```

A `do { ... }` block sequences statements and its value is the last
expression. Without an explicit type, `var` just infers one:

```subl
fun main(): IO[Null] = do {
    // one line comment
    var x = 40 + 2
    var y: Nat = x
    print(toStr(y))
    print(if (y == 42) "yes" else "no")
    print(toStr(3 / 2))
}
```

```text
42
yes
3/2
```

Notes:

- `var _ = value` is allowed and binds nothing you can refer to later.
- Destructuring a tuple: `var (n, s) = (3, "z")` binds `n` and `s`.
- In a `do` block, a bare expression statement is normally an IO action
  like `print(...)`, executed in order. Plain values there are discarded —
  that is fine, but be aware nothing happens to them.

## `if` as an expression

```subl
if (cond) valueA else valueB
```

Both branches should produce values of a compatible type. Without `else`,
an `if` is statement-like and its branches must be `Null`:

```subl
if (b is True) {
    print("yes")
} else {
    print("no")
}
```

## Printing

- `print(s: Str): IO[Null]` — the two built-ins to know on day one are
  `print` and `toStr`.
- `toStr(x): Str` — pure conversion of any value to text.

`print` does not print immediately: it *describes* printing. The runtime
executes it because it (eventually) flows out of `main` inside a `do`
block. Try printing inside a pure helper and passing the result around —
the type checker will keep you honest: `print` results can only be used
where `IO[Null]` is expected.

## Ranges

`1..10` is an inclusive-both-ends range producing `List[Nat]`
(`1, 2, …, 10`); `5..1` is empty. It lowers to the standard library's
`range`, so the standard library must be mounted — see
[Modules](modules.md) and the [standard library tour](../guides/standard-library.md).

## Pitfalls

- **Strings don't use `+`.** Use `strConcat` from the mounted standard
  library: `stdlib::strConcat("hi ", name)`.
- **`var` is not mutation.** Re-declaring shadows the old name; code that
  could see the old binding still sees the old value.
- **Booleans are `True`/`False`**, capitalised. `true` is just an (unbound)
  name.

## Bindings at a glance

The pieces shown throughout this page, collected. Every binding is
**immutable**: a name is bound once and there is no assignment; "changing"
a value means a new binding shadows the old name.

| Form | Meaning | Example |
|---|---|---|
| `var x = e` | ordinary binding, inferred type | `var x = 40 + 2` |
| `var x: T = e` | binding with a type annotation | `var y: Nat = x` |
| `var _ = e` | discard (cannot be referenced later) | `var _ = 5` |
| `var (a, b) = e` | tuple destructuring | `var (n, s) = (3, "z")` |
| `var x <- io` | IO bind: run the action now, bind its result | `var line <- stdlib::readLine()` |
| `is Ctor(a, b)` | pattern binding (only inside `if`/`when` branches) | `is Cons(h, t) -> h` |
| `{ a = 1, b = 2 => body }` | sequential bindings in a block (BindBlock) | `{ a = 1, b = 2 => a + b }` |
| `∃ a = 1 . P` | existential witness statement | `∃ x = 1 . x > 0` |

### `var` and shadowing

```subl
fun main(): IO[Null] = do {
    var x = 1
    var x = x + 1
    print(toStr(x))
}
```

Prints `2`: the second `x` is a new binding visible only from there on.

### Destructuring

A tuple can be split in one step:

```subl
var (n, s) = (3, "z")
```

Pattern bindings (`is Cons(h, t)`, `is Point(x, y)`) are branch-local:

```subl
fun firstOf(xs: List[Nat]): Nat = when(xs) {
    Nil -> 0
    is Cons(h, _) -> h
}
```

`_` means "match but do not bind". Bindings are only allowed in an
`if (...)` condition; outside one the compiler reports
`E-IS-BINDINGS-OUTSIDE-IF`.

### IO bind `<-`

`var x <- action` requires `action` to be `IO[T]` (otherwise
`E-IO-EXPECTED`), runs it, and binds the produced `T` to `x`. Compare:

```subl
var line <- stdlib::readLine()   // binds the string that was read
var action = stdlib::readLine()  // binds the action itself; nothing runs yet
```

### Bindings inside a block (BindBlock)

Inside a block you can write `{ a = 1, b = 2 => expr }`: bind `a` and `b` in
order, then evaluate the expression:

```subl
fun useBindBlock(): Nat {
    { a = 1, b = 2 => a + b }
}
```

The result is `3`.
