# 契约

[English](../../en/language/contracts.md) · [证明](proofs.md)

契约是贴在函数上的承诺，写成一个小的逻辑命题。编译器检查两头：

- **前置条件**（冒号前 `<...>` 里的）：每个*调用者*必须在调用点证明它成立。
- **后置条件**（返回类型上 `<...>` 里的）：*函数本身*必须证明它的结果
  满足它——调用之后，调用者可以把它当已知事实用。

可以把契约想成一张贴了标签的考卷：调用方出示前提条件，函数方出示结论。

## 前置条件

```subl
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b

fun main(): IO[Null] = do {
    var y = 2
    axiom y != 0
    print(toStr(safeDiv(10, y)))
}
```

```text
5
```

`<b != 0>` 这句的意思是「只在 `b` 不为零时调我」。调用方用
`axiom y != 0`（或证明，见[证明](proofs.md)）把它兑现；兑现不了的话
编译会在调用点报 `E-CANNOT-PROVE`。

Unicode 写法 `≠`、`∧`、`∨`、`¬`、`→` 和它们的 ASCII 风格同义。

## 后置条件与 `$`

后置条件里，`$` 表示「返回值」：

```subl
fun abs(n: Int): Int<$ >= 0> = if (n < 0) 0 - n else n

fun needNat(n: Nat): Nat = n

fun main(): IO[Null] = print(toStr(needNat(abs(0 - 5))))
```

```text
5
```

因为 `abs` 保证 `$ >= 0`，它的结果可以放在期望 `Nat` 的地方用。
精化后的类型就这样在普通代码里流动。

## 按位置引用参数：`$1`、`$2`……

契约里 `$1`/`$2`/……按位置指参数（用参数名写同样可以）。
`$0` 不合法：`E-PARAM-REF-INDEX`；只有两个参数却写 `$9`：
`E-PARAM-REF-ARITY`。契约外使用 `$` 是 `E-DOLLAR-OUTSIDE-POST`——
隐式单参 lambda 里除外，那时 `$` 是参数本身（见[函数](functions.md)）。

## 接收者扩展上的契约

扩展方法也有契约，块里能用 `self`：

```subl
struct Box(value: Nat)

fun Box.add(n: Nat)<self : Box ∧ n > 0>: Nat<n + 1 > 0> = n + 1
```

（conformance 用例 `extension-pre-post` 验证了这种形状。）

## 伴生命题

一次调用 `f(args)` 还生成一条*伴生命题*，写成 `f<args>`：
「这次调用的结果满足 f 的契约」。证明器在调用点能用它，所以关于
结果的事实可以流动，不必重复推导。

## 证明器证不出来怎么办

义务所在位置会报 `E-CANNOT-PROVE`。办法从最优到次优：

1. 给证明器多一点事实（`axiom`，见[证明](proofs.md)）——但记住每条
   `axiom` 都是*你*作的承诺；`subl-frontend axioms` 能列出它们。
2. 放弱契约。
3. 在函数体里加证明策略（`#ring[...]`、`#auto[...]` 等）。

诚实的限制：有些目标今天的证明器搞不定（非线性算术、某些归纳）。
见[限制](../guides/limitations.md)。

## 常见错误

| 错误 | 错误码 |
|---|---|
| 调用时没能兑现前置条件 | 调用点 `E-CANNOT-PROVE` |
| 契约里写 `$0` 或 `$9` | `E-PARAM-REF-INDEX` / `E-PARAM-REF-ARITY` |
| 普通表达式里用 `$` | `E-DOLLAR-OUTSIDE-POST` |
| 函数类型契约对不上 | 构造 trait witness 时 `E-WITNESS-CONTRACT` |
