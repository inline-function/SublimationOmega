# 模式匹配

[返回中文 Wiki](../README.md) | [English](../../en/language/pattern-matching.md)

> 本页代码在 `target/wiki-verify/match/` 跑通。

## `when`

```subl
when(x) {
    0 -> "zero"
    is Some(v) -> "some"
    _ -> "other"
}
```

- 每个分支是 `模式 -> 表达式`。
- 分支之间用换行分隔。
- `else` 和 `_` 都表示兜底。

## 常见模式

### 构造子

```subl
struct A(x: Nat)
struct B(s: Str)
struct C(b: Bool)
type Tag = A | B | C

fun tagName(t: Tag): Str = when(t) {
    is A(a) -> "A"
    is B(s) -> "B"
    is C(b) -> "C"
}
```

`is A(a)` 表示“如果是 `A`，把字段绑定到 `a`”。

空构造子直接写名字：

```subl
struct Nil
struct Cons(head: Nat, tail: List)
type List = Nil | Cons

fun isEmpty(xs: List): Bool = when(xs) {
    Nil -> True
    is Cons(_, _) -> False
}
```

### 字面量与守卫

```subl
fun label(n: Nat): Str = when(n) {
    0 -> "zero"
    1 -> "one"
    k if k < 10 -> "small"
    else -> "many"
}
```

`k if k < 10` 先绑定 `k`，再检查守卫。

### 类型分支

```subl
fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    else -> "rat"
}
```

### `:>` 证明块

`->` 后面是普通表达式；`:>` 后面是块，可以在分支里使用该分支带来的事实：

```subl
fun nonNegative(n: Int): Str = when(n) {
    is Nat :> {
        ∴ n : Nat
        "non-negative"
    }
    else -> "negative"
}
```

### 布尔

```subl
fun boolText(b: Bool): Str = when(b) {
    True -> "true"
    False -> "false"
}
```

## 穷尽性

如果 `when` 没有覆盖所有构造子，也没有 `else`，会报 `E-NOT-EXHAUSTIVE`。

```subl
struct A
struct B
type AB = A | B

fun f(x: AB): Nat = when(x) {
    A -> 1
}
```

修复：补上 `B -> ...` 或 `else -> ...`。

`Bool` 的 `True` / `False` 两个分支都被认为是穷尽的。

## `if (... is ...)`

`if` 里也可以用 `is` 收窄并绑定：

```subl
var p: Any = A(7)
if (p is A(n)) {
    print(toStr(n))
} else {
    print("no")
}
```

## 元组

`var` 解构元组：

```subl
fun tupleSum(t: (Nat, Nat)): Nat {
    var (a, b) = t
    a + b
}
```

`if` 里可按带类型的形式匹配元组：

```subl
if (t is (n: Nat, s: Str)) { ... }
```

`when` 的**元组模式**当前不支持：

```subl
when(t) {
    (a, b) -> a + b   // E-PARSE-EXPECTED-PATTERN
}
```

请改用 `var (a, b) = t` 或 `if (t is (a: Nat, b: Nat))`。

## 完整例子

```subl
struct A(x: Nat)
struct B(s: Str)
struct C(b: Bool)

type Tag = A | B | C

fun tagName(t: Tag): Str = when(t) {
    is A(a) -> "A"
    is B(s) -> "B"
    is C(b) -> "C"
}

fun label(n: Nat): Str = when(n) {
    0 -> "zero"
    1 -> "one"
    k if k < 10 -> "small"
    else -> "many"
}

fun classify(x: Rat): Str = when(x) {
    is Nat -> "nat"
    is Int -> "int"
    else -> "rat"
}

fun nonNegative(n: Int): Str = when(n) {
    is Nat :> {
        ∴ n : Nat
        "non-negative"
    }
    else -> "negative"
}

fun tupleSum(t: (Nat, Nat)): Nat {
    var (a, b) = t
    a + b
}

fun boolText(b: Bool): Str = when(b) {
    True -> "true"
    False -> "false"
}

fun wild(n: Nat): Str = when(n) {
    0 -> "zero"
    _ -> "other"
}

fun hasA(t: Tag): Bool = when(t) {
    is A(_) -> True
    else -> False
}

fun main(): IO[Null] = do {
    print(tagName(A(1)))
    print(tagName(B("s")))
    print(label(0))
    print(label(5))
    print(label(50))
    print(classify(3))
    print(classify(0 - 3))
    print(classify(1.5))
    print(nonNegative(4))
    print(nonNegative(0 - 4))
    print(toStr(tupleSum((2, 3))))
    print(boolText(True))
    print(boolText(False))
    print(wild(9))
    print(toStr(hasA(A(1))))

    var p: Any = A(7)
    if (p is A(n)) {
        print(toStr(n))
    } else {
        print("no")
    }
}
```

预期输出：

```text
A
B
zero
small
many
nat
int
rat
non-negative
negative
5
true
false
other
true
7
```

## 已验证

- 探针：`target/wiki-verify/match/main.subl`
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/match -o target/wiki-verify/out/match.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/match.sir -o target/wiki-verify/out/match
node target/wiki-verify/out/match/main.mjs
```
