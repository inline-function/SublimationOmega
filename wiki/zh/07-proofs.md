# 证明

[English](../en/07-proofs.md) | 中文

契约把命题写进类型，证明器负责检查命题。这一页讲命题长什么样、能写哪些证明语句，以及证明器实际能做什么。

## 1. 命题

命题不是普通表达式，但和表达式共用很多符号：

```subl
x > 0
x = y
x ≠ 0
x ≤ y
x ∈ xs
x : Nat
p ∧ q
p ∨ q
p → q
p ↔ q
¬p
∀ n. (n : Nat) → n + 0 = n
∃ k. (k : Nat) ∧ k + 1 = 2
```

要点：

- `=` 是命题里的相等；表达式里的相等是 `==`。
- `≠`、`≤`、`≥` 是 `!=`、`<=`、`>=` 的命题写法。
- `:` 表示类型归属，例如 `n : Nat`。
- `∈` 是成员关系，常见于列表契约。
- `∧` 与、`∨` 或、`→` 蕴含、`↔` 当且仅当、`¬` 非。
- 量词的绑定不写类型；域写成前提：

```subl
∀ n. (n : Nat) → n >= 0
```

不要写成 `∀ n : Nat. ...`，那会报 `E-QUANTIFIER-TYPE`。

存在量词：

```subl
∃ k. (k : Nat) ∧ k + 1 = 2
```

`True` / `False` 是 Bool 值；命题里的真/假是 `⊤` / `⊥`。写 `axiom True` 在实现里也能用，但概念上不要把 Bool 和命题混为一谈。

## 2. 在函数体里写证明

### `axiom`

```subl
axiom p
```

把 `p` 加进当前假设。它是假设，不是自动证明。

### `∴`

```subl
∴ n + 0 = n
```

要求证明 `n + 0 = n`。证明成功后，这个事实进入上下文。

### `∵ ... ∴ ...`

```subl
∵ p, p → q ∴ q
```

从前提推出结论。也可以写多行：

```subl
∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
  n : Int, n > 0
∴ n + n > 0
```

## 3. 策略

显式策略写在 `#名字[命题]` 里：

```subl
#simp[3 * 2 + 6 = 12]
#linarith[1 + 1 = 2]
#ring[a + b = b + a]
#auto[p]
#peano[∀ n. (n : Nat) → n + 0 = n]
```

| 策略 | 适合什么 | 注意 |
|---|---|---|
| `#simp` | 化简算术/布尔表达式 | 不是万能的，复杂目标仍可能失败 |
| `#linarith` | 线性整数/有理数不等式与等式 | 非线性通常不行 |
| `#ring` | 交换环等式，精确除法 | 不会把 `3 / 2` 截断成 `1` |
| `#auto` | 命题逻辑、简单量词和已有假设 | 复杂组合可能超时或失败 |
| `#peano` | Nat 上的归纳/化简 | 主要面向 Nat 等式 |

策略失败会报 `E-STRATEGY-FAIL` 或 `E-CANNOT-PROVE`。

## 4. 自动证明

很多目标不需要显式策略。下面这些是常见可自动完成的：

- 线性算术：由 `x > 0` 推出 `x + 1 > 0`。
- 命题逻辑：由 `p` 和 `p → q` 推出 `q`。
- 等式归一：`n + 0 = n`。
- Nat 归纳：`∀ n. (n : Nat) → ...`。
- 递归 ADT 的结构归纳：例如列表 append 的长度性质。

例子：

```subl
fun main(): IO[Null] {
    axiom p
    axiom p → q
    ∵ p ∴ q

    axiom x : Nat
    axiom x > 3
    ∴ x > 0

    print("ok")
}
```

## 5. 分情况证明

### `if [P]`

```subl
if [p] {
    axiom q
    ∴ q
} else {
    axiom q
    ∴ q
}
∴ q
```

如果两个分支都证明了 `q`，后面就可以使用 `q`。

### `when [P]`

```subl
when [p ∨ q] {
    p -> {
        axiom r
        ∴ r
    }
    q -> {
        axiom r
        ∴ r
    }
}
∴ r
```

每个分支都证明同一个结论后，该结论可以在后面使用。

## 6. 存在见证

```subl
∃a = 1, b = 1 . a = b
∴ ∃ a, b. a = b
```

第一行给出具体见证；第二行证明存在命题。

见证值必须真的满足命题，否则报 `E-CANNOT-PROVE`。

## 7. 定理

```subl
@theorem
fun addComm(a: Nat, b: Nat): Null<a + b = b + a> {
    #ring[a + b = b + a]
}
```

`@theorem` 声明一个带前后件的定理。它的量化形式会被注册，后续证明可以引用。

另一个例子：

```subl
@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    #linarith[n + n > 0]
}
```

定理不是“免检声明”：函数体仍然要证明后件。`@theorem` 只是把这条已经证明的命题保存下来供以后使用。

## 8. 归纳

Nat 和递归 ADT 的结构归纳是自动的，但有边界。下面这种目标通常可以直接证明：

```subl
fun main(): IO[Null] {
    ∴ ∀ xs. (xs : stdlib::List[Nat]) → ∀ ys. (ys : stdlib::List[Nat]) → stdlib::listLength(stdlib::listAppend(xs, ys)) = stdlib::listLength(xs) + stdlib::listLength(ys) ;
    print("ok")
}
```

列表的 `append`、长度、反转等标准性质都有对应的结构归纳模式。

## 9. 证明器不是什么

证明器是“健全但不完备”的：

- 健全：能证明的目标通常是真的。
- 不完备：很多真命题它证不出来。

当前明显不擅长：

- 一般非线性算术。
- 复杂的存在量词搜索。
- 需要自定义归纳不变式的算法。
- 高阶函数和容器后件的深层组合。
- 任意数学定理。

证不出来时，先尝试更小的引理、显式策略或更强的中间事实；不要直接用 `axiom` 跳过。`axiom` 适合表达“这是外部假设”，不适合当成证明。

## 10. 常见错误

| 错误 | 原因 |
|---|---|
| `E-CANNOT-PROVE` | 目标无法由当前上下文和策略推出 |
| `E-STRATEGY-FAIL` | 显式策略失败 |
| `E-STRATEGY-UNKNOWN` | 策略名字不存在 |
| `E-QUANTIFIER-TYPE` | 量词绑定写了类型 |
| `E-THEOREM-NOT-FOUND` | 引用了不存在的定理 |
| `E-WITNESS-CONTRACT` | 存在见证不满足命题 |