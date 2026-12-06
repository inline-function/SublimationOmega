# Current limitations

[Back to English Wiki](../README.md) | [中文](../../zh/guides/limitations.md)

> This page lists only constructs that **failed or behaved differently in measurement**. Old documentation may mention them; trust this page and the compiler output.

## Syntax and expressions

| Construct | Measured result | Workaround |
|---|---|---|
| `x = 2` reassignment | `E-PARSE-EXPECTED-SEPARATOR` | bind a new `var`, or express the change recursively |
| `return x` | `E-PARSE-EXPECTED-EXPR` | put `x` on the last line of the block |
| `-7` unary minus | `E-PARSE-EXPECTED-EXPR` | `0 - 7` |
| `a % b` | `E-PARSE-EXPECTED-RPAREN` | `a - (a / b) * b` (integer context) |
| `"hello $name"` interpolation | no error, but prints `$name` literally | `stdlib::strConcat` / `strJoin` |
| `{ _ * 2 }` | `E-WILDCARD-MISUSE` or `E-PARSE-EXPECTED-RPAREN` | `{ x => x * 2 }` or `{ $ * 2 }` |
| `fun f(x: Nat = 1)` default arguments | `E-PARSE-EXPECTED-RPAREN` | pass arguments explicitly |
| `f(name = "x")` named arguments | `E-PARSE-EXPECTED-RPAREN` | pass arguments positionally |
| `while (...) { ... }` | `E-NAME-UNKNOWN` (`while` treated as a function) | recursion, or `List` functions |
| `for (...) { ... }` | `E-PARSE-EXPECTED-RPAREN` | recursion, or `listMap` / `listFold` |

## Type system

| Construct | Measured result | Workaround |
|---|---|---|
| `forall [T] (T) => T` as a value type | `E-RANK-N-UNSUPPORTED` | use a monomorphic function type or a generic function |
| `F[_]` / `F[A]` higher-kinded types | `E-HKT-UNSUPPORTED` | write functions for concrete types |
| `when(t) { (a, b) -> ... }` tuple pattern | `E-PARSE-EXPECTED-PATTERN` | `var (a, b) = t` or `if (t is (a: Nat, b: Nat))` |

## Traits and effects

| Construct | Measured result | Workaround |
|---|---|---|
| `@impure` | `E-PARSE-EXPECTED-ROOT` | express effects with `IO[T]` |
| `show(u)` free call of an extension | `E-NAME-UNKNOWN` | `u.show()` |
| `do { var a = print("x"); ... }` storing an IO action | runtime `TypeError: Cannot read properties of null` | use `var a <- action` to bind a result, or call `print("x")` directly |

## Termination checking

```subl
fun loop(n: Nat): Nat = loop(n)
```

```text
Error[E-NOT-TERMINATING]: 递归调用没有在结构上递减的实参：调用 `loop(n)`；...
```

Recursion must be structurally decreasing, for example:

```subl
fun countdown(n: Nat): Nat = if (n == 0) 0 else countdown(n - 1)
```

## Do not rely on

- Examples, commands and claims in old `docs/` (mutable variables, default arguments, string interpolation, etc.) are not guaranteed to match the current compiler.
- A feature missing from this wiki is not necessarily supported. Write a minimal probe and verify with `check` / `emit` / `node`.

## Verified

- Probes: `target/wiki-verify/limits/assignment/`, `return/`, `unary-minus/`, `modulo/`, `underscore-lambda/`, `default-args/`, `while/`, `for/`, `rankn/`, `hkt/`, `tuple-pattern/`, `impure/`, `free-extension-call/`, `termination/`, `termination-ok/`, `target/wiki-verify/io-bind-value/`
- Example commands:

```powershell
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/assignment
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/hkt
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/termination
```
