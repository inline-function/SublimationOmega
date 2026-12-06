# 证明器

[English](../en/prover.md) | 中文

Sublimation Omega 有一个内置证明器，用于检查前置条件、后置条件、`@theorem` 与显式证明语句。
v1 证明器是**可靠但不完备**的：如果它接受一个目标，该目标就能从可用事实推出；如果它拒绝了
一个有效目标，你必须添加事实、使用不同的策略，或重构证明。

实测的能力列表在 [`docs/spec/PROVER.md`](../../docs/spec/PROVER.md)。

## 命题

命题使用 Unicode 联结词书写（量词存在 ASCII 别名）：

```subl
p
p ∧ q
p ∨ q
p → q
p ↔ q
¬p
∀ n. (n : Nat) → n >= 0
∃ k. (k : Nat) ∧ k + 1 = 2
x = y
x ≠ y
x < y
x ≤ y
x > y
x ≥ y
e : T
True
False
⊤
⊥
```

- `∧`、`∨`、`→`、`↔` 与 `¬` 是命题联结词。
- `=`, `≠`, `<`, `≤`, `>`, `≥` 是项上的关系。
- `e : T` 是**稳定**类型的类型成员关系。Trait 满足关系不进入命题（D-014）。
- `True`/`False` 是布尔字面量，同时也充当命题。
- `<p>` 对命题分组；`: <p>` 附加一个没有返回类型的后置条件。
- 量词绑定子是无类型的。论域写成前提：`∀ n. (n : Nat) → P`。形式 `∀ n : Nat. P`
  会被拒绝，并给出 `E-QUANTIFIER-TYPE`。`forall` 与 `exists` 是 ASCII 拼写。

### 自定义命题

你不需要声明自定义命题；直接书写即可：

```subl
Irrational<sqrt2>
Pow<sqrt2, sqrt2, r>
a ∈ b
p<1, 2>
```

自定义命题是不透明的原子。它的含义只来自 `axiom` 与引理；证明器不会展开它。二元自定义命题
可以中缀书写（`a ∈ b`），容器成员关系就是这样表示的。

允许模块限定的自定义命题：`m::p<a>` 与内部名称 `m.p` 是同一个原子。

## 事实

事实从以下来源进入上下文：

- `axiom` 声明与语句；
- 函数前置条件（在调用点）；
- 函数后置条件（在调用点，通过伴生命题）；
- `if`/`when` 中的分支条件；
- 结构体构造后置条件；
- `@theorem` 应用；
- 显式的 `∵ ... ∴ ...` 证明与 `∴` 断言；
- 见证语句 `∃ x = value . P`。

`axiom` 是受信的逃生通道。它无需证明即可被接受，并且可能让不健全的程序通过类型检查；
只对你打算信任的性质使用它（或用于证明器暂时无法推导的事实）。

## 证明语句

证明语句是普通的块语句。它们不产生运行时效果。

### 断言与链

```subl
fun main(): IO[Null] {
    axiom p
    axiom p → q
    axiom q → r
    ∵ p ∴ r

    axiom a ∧ b
    ∴ a

    print("ok")
}
```

- `∴ P` 要求证明器从当前上下文证明 `P`。
- `∵ P, Q ∴ R` 从列出的前提 `P, Q`（以及上下文）证明 `R`。
- `∵` 链可以以定理形式开始；见下文。

证明失败是 `E-CANNOT-PROVE`。

### 分支分析

`if[p]` 与 `when[p]` 是编译期证明构造：

```subl
fun main(): IO[Null] {
    axiom p
    if[p] {
        axiom q
        ∴ q
    } else {
        axiom q
        ∴ q
    }
    ∴ q
    print("ok")
}
```

```subl
fun main(): IO[Null] {
    axiom p
    when[p ∨ q] {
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
    print("ok")
}
```

各分支的公共事实会合并到外围上下文。如果没有公共命题，检查器会警告 `W-NO-COMMON-PROP`。

### 存在见证

```subl
fun main(): IO[Null] {
    ∃a = 1, b = 1 . a = b
    ∴ ∃ a, b. a = b
    print("ok")
}
```

见证语句在检查给定值满足主体之后，引入存在事实。错误的见证是 `E-CANNOT-PROVE`。

### 策略

```subl
fun main(): IO[Null] {
    axiom p
    #simp[3 * 2 + 6 = 12]
    #linarith[1 + 1 = 2]
    #auto[p]
    print("ok")
}
```

| 策略 | 作用 |
|---|---|
| `#simp[P]` | 化简封闭项 |
| `#ring[P]` | 快速半环归一化（`+`、`*`、`0`、`1`、整数事实） |
| `#linarith[P]` | 基于 `Nat`/`Int`/`Rat` 的线性算术证书 |
| `#auto[P]` | 完整自动证明器 |
| `#peano[P]` | 带 Nat 归纳的自动证明器；实现与自动证明器共享入口点 |

如果命名策略无法证明目标，结果是 `E-STRATEGY-FAIL`。未知名称是 `E-STRATEGY-UNKNOWN`。
注意，对纯命题目标使用 `#linarith[p]` 也会失败：它需要线性算术证书。

标准算术库使用 `#ring`：

```subl
@theorem
fun addComm(a: Nat, b: Nat): Null<a + b = b + a> {
    #ring[a + b = b + a]
}
```

<a id="theorems"></a>

## 定理

`@theorem` 是一种函数声明，其后置条件必须被证明，并且其自然形式会被注册以供复用：

```subl
@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    axiom True
}

fun main(): IO[Null] {
    axiom n : Int
    axiom n > 0
    ∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
      n : Int, n > 0
    ∴ n + n > 0
    print("ok")
}
```

- 定理以其量化后的 `pre → post` 形式存储。
- 匹配是 alpha 等价的：绑定名可以被重命名。
- `∵ form, premises ∴ conclusion` 使用定理形式，证明前提，并检查结论是实例化后的后置条件。
- 缺少定理：`E-THEOREM-NOT-FOUND`。结论不匹配：`E-THEOREM-CONCLUSION`。

### 命题参数

定理可以对命题进行量化：

```subl
@theorem
fun selfOr[q](): Null<(q ∨ q)> {
    axiom q ∨ q
}

fun main(): IO[Null] {
    ∵ ∀@q. (q ∨ q), ∴ (q ∨ q)
    print("ok")
}
```

`[q]` 声明一个命题参数；`∀@q` / `∃@q` 量化命题。类型参数与命题参数是分开的命名空间。

<a id="companion-propositions"></a>

## 伴生命题

每个已声明的函数与函数值都有一个**伴生**命题 `f<args>`。对于函数值 `f`，一般形状是：

```text
companion:  f<args>
natural:    ∀ args. f<args> → post_f(args, f(args))
```

对于返回布尔值的函数，还有一座谓词桥：

```text
f<args> ↔ (f(args) is True)
```

在调用点，证明器会：

1. 用实际实参验证前置条件；
2. 注入实例化后的后置条件；
3. 为这次调用注入伴生命题。

直接传入的 lambda 会得到一个以容器方法命名的伴生命题，例如 `$filter`：

```subl
fun nonzero(xs: stdlib::List[Nat], e: Nat): stdlib::List[Nat]<
    (e ∈ $) → (e ≠ 0)
> = xs.filter({ $ != 0 })
```

filter 的后置条件说明结果中的每个 `e` 都满足谓词；lambda 的伴生命题说明
`$filter(e) ↔ (e != 0)`。组合二者即可证明 `e ≠ 0`。完整示例是
[`examples/proofs/context-filter`](../../examples/proofs/context-filter/main.subl)，
模型描述在 [`docs/spec/CONTEXT.md`](../../docs/spec/CONTEXT.md)。

<a id="definitional-equality"></a>

## 定义等式

单表达式函数体会创建一条定义等式：

```subl
fun double(n: Nat): Nat = n + n
// ∀ n. double(n) = n + n
```

块体不会。等式用于展开与重写；证明器只实例化左侧提及目标中符号的等式，这使搜索保持有界。
带有可归约被检查值的 `when` 表达式可以展开；符号匹配会保持卡住，直到已知某个构造子。

`var x = e` 也会引入事实 `x = e`。

## 结构归纳

证明器可以做：

- **Nat 归纳**，用于 `∀ n. 2 * n >= n`、`n < n + 1`、`n + 0 = n` 等线性目标；
- **ADT 结构归纳**，用于递归数据类型，包括嵌套与多变量的容器性质。

这足以得到如下结果：

```subl
∴ ∀ xs. (xs : stdlib::List[Nat]) →
     ∀ ys. (ys : stdlib::List[Nat]) →
     stdlib::listLength(stdlib::listAppend(xs, ys))
       = stdlib::listLength(xs) + stdlib::listLength(ys)
```

参见 [`examples/proofs/adt-induction`](../../examples/proofs/adt-induction/main.subl)。

它**不是**通用的递归函数归纳原理。关于任意用户递归的性质通常需要 `axiom` 或手工证明。

## 能力矩阵

| 能力 | v1 |
|---|---|
| 命题逻辑、蕴含、合取、析取 | 支持 |
| `↔` 双向 | 支持 |
| `∀` 目标、实例化、目标驱动的结论匹配 | 支持 |
| `∃` 见证搜索与 Skolem 化 | 支持（有界） |
| 等式重写与定义展开 | 支持 |
| Nat 归纳 / ADT 结构归纳 | 支持 |
| 嵌套 `∀` 与多变量容器性质 | 支持 |
| 对可归约 `if` 条件进行分支拆分 | 支持 |
| 线性算术 / Farkas 证书 | 支持 |
| 将函数应用作为线性原子 | 支持 |
| 函数值与 lambda 伴生命题 | 支持 |
| 布尔谓词桥 | 支持 |
| 非线性算术（`n * n` 恒等式） | **不**支持；显式失败 |
| 未解释的 `∈` 语义 | 由标准库公理提供 |
| 对任意递归函数的自动归纳 | **不**支持 |
| 内核可检查的证明项 | v1 中不提供 |

<a id="known-limits"></a>

## 已知局限

实测失败（全部产生显式的 `E-CANNOT-PROVE`）：

1. **非线性算术**

   ```subl
   fun p()<∀ n. (n : Nat) → n <= n * n>: Null { axiom True }
   // E-CANNOT-PROVE
   ```

2. **任意递归函数的性质**

   ```subl
   fun tri(n: Nat): Nat = if (n == 0) 0 else n + tri(n - 1)
   fun p()<∀ n. (n : Nat) → tri(n) >= 0>: Null { axiom True }
   // E-CANNOT-PROVE
   ```

3. **需要辅助引理的容器性质**

   ```subl
   ∴ ∀ xs. (xs : stdlib::List[Nat]) →
       stdlib::listLength(stdlib::listReverse(xs))
         = stdlib::listLength(xs)
   // E-CANNOT-PROVE
   ```

   `listReverse` 经过 `listReverseOnto`；需要先给出累加器引理。显式陈述累加器引理时，
   证明器可以证明它，但没有交互式的引理组合命令。

4. **没有归纳的量化定义展开**

   定义等式对封闭项与具体实例有效，但证明器不会自动执行归纳来证明关于任意递归的量化等式。

这些边界是回归用例：`prove-nonlinear-fail`、`prove-recursive-function-fail`、
`prove-reverse-length-fail`。

## 实用证明风格

- 从你拥有的最强事实开始；只对信任的内容使用 `axiom`。
- 优先使用线性算术与等式，而不是非线性恒等式。
- 把辅助引理写成 `@theorem`，即使它们自己的证明使用了 `axiom`。
- 对于容器成员关系，记住 `∈` 是未解释的；标准库为 `filter`/`map`/`append`/`reverse`/`take`/`drop`
  提供了公理。
- 如果 `#auto` 失败，尝试用 `#linarith` 处理算术，或用 `#ring` 做半环归一化；更具体的策略会给出更清晰的失败。
- 开发证明时尽早并经常使用 `∴`；它能定位证明器无法解除的第一个目标。