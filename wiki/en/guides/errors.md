# Common errors and diagnostics

[Back to English Wiki](../README.md) | [中文](../../zh/guides/errors.md)

> Error codes and messages on this page come from actual output under `target/wiki-verify/errors/` and `target/wiki-verify/limits/`.

## What a diagnostic looks like

```text
Error[E-TYPE-MISMATCH]: 类型不匹配：实际 `Nat`，期望 `Str`
  --> main.subl:1:24
```

- `Error[...]` is an error; `Warning[...]` is a warning.
- `-->` gives the file, line and column.
- A successful `check` prints `ok: <path>`.
- If any `Error` is present, the command exits non-zero.

## Frequent errors

| Code | Typical message | Usual cause | Fix |
|---|---|---|---|
| `E-TYPE-MISMATCH` | `类型不匹配：实际 Nat，期望 Str` | `print(1)` passed a non-string | `print(toStr(1))` |
| `E-UNBOUND-NAME` | `未绑定名字 nope` | variable/function not defined | define it or fix spelling |
| `E-NAME-UNKNOWN` | `未知函数 tool.deep.triple` | module not mounted, or wrong path | compile the project directory; check `mount` |
| `E-ARITY` | `期望 2 个实参，实际 1 个` | wrong number of arguments | pass the right number |
| `E-UNKNOWN-FIELD` | `类型没有字段 z` | wrong field name | use a real field |
| `E-NOT-EXHAUSTIVE` | `when 没有覆盖所有可能分支` | missing union constructor | add the arm or `else` |
| `E-TRAIT-NOT-SATISFIED` | `当前作用域内类型不满足 trait Show` | trait methods not implemented | add extension methods, or a constraint |
| `E-CANNOT-PROVE` | `无法证明函数的前件` | missing call-site fact | add `axiom`, change the call, or prove it |
| `E-CANNOT-PROVE` | `无法证明 ∴ 后的结论` | conclusion does not follow | add facts, split steps, use a strategy |
| `E-STRATEGY-FAIL` | `策略 #simp 未能证明命题` | strategy cannot prove the goal | change strategy or add intermediate facts |
| `E-NOT-TERMINATING` | `递归调用没有在结构上递减的实参` | recursion does not decrease | make an argument structurally smaller |
| `E-PARSE-*` | `语句之间需要换行或 ;`, etc. | invalid syntax | inspect the location; add separators/brackets |

## Complete examples

### Type mismatch

```subl
fun main(): IO[Null] = print(1)
```

```text
Error[E-TYPE-MISMATCH]: 类型不匹配：实际 `Nat`，期望 `Str`
  --> main.subl:1:24
```

### Unbound name

```subl
fun main(): IO[Null] = print(nope)
```

```text
Error[E-UNBOUND-NAME]: 未绑定名字 `nope`
  --> main.subl:1:30
```

### Non-exhaustive match

```subl
struct A
struct B
type AB = A | B

fun f(x: AB): Nat = when(x) {
    A -> 1
}
```

```text
Error[E-NOT-EXHAUSTIVE]: `when` 没有覆盖所有可能分支
  --> main.subl:5:21
```

### Precondition

```subl
fun positive(n: Nat)<n > 0>: Nat = n

fun main(): IO[Null] = print(toStr(positive(0)))
```

```text
Error[E-CANNOT-PROVE]: 无法证明函数的前件
  --> main.subl:3:36
```

### Proof failure

```subl
fun main(): IO[Null] {
    ∴ 1 = 2
    print("x")
}
```

```text
Error[E-CANNOT-PROVE]: 无法证明 `∴` 后的结论
  --> main.subl:2:5
```

### Strategy failure

```subl
fun main(): IO[Null] {
    #simp[1 + 1 = 3]
    print("x")
}
```

```text
Error[E-STRATEGY-FAIL]: 策略 `#simp` 未能证明命题
  --> main.subl:2:5
```

### Non-terminating recursion

```subl
fun loop(n: Nat): Nat = loop(n)
```

```text
Error[E-NOT-TERMINATING]: 递归调用没有在结构上递减的实参：调用 `loop(n)`；...
```

## Warning: `W-UNUSED-IO`

```subl
fun main(): IO[Null] {
    print("a")
    print("b")
}
```

Only `b` is printed, and the compiler warns:

```text
Warning[W-UNUSED-IO]: 该 `IO` 动作没有连接到块的结果，不会被执行；如需顺序执行请使用 `do { ... }`
```

Fix: change it to `fun main(): IO[Null] = do { ... }`.

## Verified

- Probes: `target/wiki-verify/errors/`, `target/wiki-verify/limits/`
- Commands:

```powershell
cargo run -q -p subl-frontend -- check target/wiki-verify/errors/type-mismatch
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/termination
```

Replace the path with the subdirectory you want to reproduce.
