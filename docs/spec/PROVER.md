# 证明器能力与边界

> 本页记录用 `examples/proofs/` 与临时探针实际验证过的行为，不是设计愿望。
> 复现命令：`./scripts/run-examples.ps1`。

## 可以自动证明

| 能力 | 例子 | 结果 |
|---|---|---|
| 蕴含链 | `p`, `p → q`, `q → r` ⊢ `r` | ✅ |
| 合取消去 | `a ∧ b` ⊢ `a` | ✅ |
| 量词实例化 | `∀ n : Nat. n >= 0`, `m : Nat` ⊢ `m >= 0` | ✅ |
| 存在见证 | ⊢ `∃ k : Nat. k + 1 = 2` | ✅（自动找 `k = 1`） |
| 定理复用 | `∵ ∀ n. n > 0 → n + n > 0, n : Int, n > 0 ∴ n + n > 0` | ✅ |
| 线性算术（Int） | `a <= b`, `b <= a` ⊢ `a = b` | ✅ |
| Farkas / 线性组合 | `x + y <= 0`, `0 <= x`, `0 <= y` ⊢ `x = 0` | ✅ |
| 严格不等式 | ⊢ `2 * n + 1 > 2 * n` | ✅ |
| 有理数线性 | `0 < r < 1` ⊢ `r + r < 2` | ✅ |
| Nat 归纳（线性目标） | `∀ n : Nat. 2 * n >= n`、`n < n + 1`、`n + 0 = n` | ✅ |
| ADT 结构归纳 | `∀ xs ys. listLength(append(xs, ys)) = listLength(xs) + listLength(ys)` | ✅ |
| 符号容器定义展开 | `∀ a b c. nlistSum(nlist3(a, b, c)) = a + b + c` | ✅ |
| 策略语句 | `#simp[...]`、`#linarith[...]`、`#auto[...]` | ✅ |
| 量词蕴含实例化 | `∀ x : Real. ¬Rational<x> → Irrational<x>` + `¬Rational<r>` ⊢ `Irrational<r>` | ✅ |
| 非构造性存在证明 | 无理数的无理数次方为有理数（`examples/proofs/irrational-power/`） | ✅ |

对应示例：

### 无理数的无理数次方（`examples/proofs/irrational-power/`）

用未解释关系 `Pow<x, y, z>` 表示 `z = x^y`，把经典证明写成一次 `if [Rational<r>]` 分支：

- `r` 有理：取 `x = y = sqrt2`
- `r` 无理：取 `x = r`、`y = sqrt2`，因为 `Pow<r, sqrt2, two>` 且 `two` 有理

证明器需要从 `∀ x. ¬Rational<x> → Irrational<x>` 和分支事实 `¬Rational<r>` 推出 `Irrational<r>`，再自动搜索 `∃ x y z` 的见证。这一条同时覆盖了量词实例化、蕴含消去、分支事实与存在见证。

- `examples/proofs/propositional/`
- `examples/proofs/quantifiers/`
- `examples/proofs/linear-arithmetic/`
- `examples/proofs/nat-induction/`
- `examples/proofs/adt-induction/`
- `examples/proofs/theorem-library/`

## 目前不能自动证明

以下是实际写出并观察到的失败，不是猜测。

### 1. 非线性算术

```subl
fun p()<∀ n : Nat. n <= n * n>: Null { axiom True }
fun main(): IO[Null] { p() }
```

报 `E-CANNOT-PROVE`。证明器只做线性算术/Farkas，不处理 `n * n` 这类非线性目标。

### 2. 任意递归函数的性质

```subl
fun tri(n: Nat): Nat = if (n == 0) 0 else n + tri(n - 1)

fun p()<∀ n : Nat. tri(n) >= 0>: Null { axiom True }
fun main(): IO[Null] { p() }
```

报 `E-CANNOT-PROVE`。即使目标本身是线性的，证明器也不会自动对用户递归函数做“函数归纳”。

### 3. 需要辅助引理的容器性质

```subl
∴ ∀ xs : stdlib::List[Nat].
    stdlib::listLength(stdlib::listReverse(xs)) = stdlib::listLength(xs) ;
```

报 `E-CANNOT-PROVE`。`listReverse` 走的是 `listReverseOnto`，需要先证明关于累加器的引理；当前没有交互式/引理组合机制。

### 4. 定义式展开的量化等式

```subl
fun tri(n: Nat): Nat = if (n == 0) 0 else n + tri(n - 1)
∴ ∀ n : Nat. tri(n + 1) = tri(n) + (n + 1)
```

同样报 `E-CANNOT-PROVE`。定义等式可以用于闭项或具体实例，但不会自动在量词目标下做归纳展开。

## 结论

证明器对 **命题逻辑、量词实例化、线性算术、Nat 线性归纳、ADT 结构归纳** 已经足够强，能支撑契约检查、容器长度引理和定理复用。

它的边界也很清晰：

- 不支持非线性算术；
- 不支持对任意递归函数自动归纳；
- 没有辅助引理/交互式证明，复杂容器性质需要人工拆解（当前语言也还没有“引理声明”语法）。

这三条是下一步如果要继续增强证明器时最明确的缺口。

以上三个边界也已固化为 conformance 负例：

```text
prove-nonlinear-fail
prove-recursive-function-fail
prove-reverse-length-fail
```