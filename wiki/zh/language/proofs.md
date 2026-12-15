# 证明（温和入门）

[English](../../en/language/proofs.md) · [契约](contracts.md)

这一页写给从没写过证明的读者。好消息：在 Sublimation Omega 里大多数
证明就一行，繁琐步骤由编译器的证明器替你做。把证明器想象成一台
认真的逻辑计算器：你说清楚什么应该成立，它来核对。

## 最小的证明：事实进来，结论出去

```subl
fun main(): IO[Null] = do {
    axiom p
    axiom p → q
    ∴ q
    print("ok")
}
```

```text
ok
```

这样读：「假定 `p`……假定 `p → q`……所以 `q`。」`∴`（因此）后面是
一条*义务*：证明器推不出 `q`，编译就过不了关，会报 `E-CANNOT-PROVE`。

你已经见过其他部件：

- `axiom P`——告诉证明器「把 P 当作已知事实」。这是*你*作的承诺。
  `subl-frontend axioms <路径>` 会列出顶层 axiom，让承诺保持可见。
  请节制、诚实地使用。
- `∴ P`——「现在，用作用域里的事实证明 P」。（类似断言。）

## 定理：打包好的证明

`@theorem` 函数返回 `Null<命题>`：它全部的活儿就是那个命题，运行时
会被擦除（证明不执行）。函数体里的策略（如 `#ring`）告诉证明器怎么搜：

```subl
@theorem
fun addComm(a: Nat, b: Nat): Null<a + b = b + a> {
    #ring[a + b = b + a]
}
```

`#ring` 对环表达式做归一化，所以交换律一步就好。标准库
`stdlib/theorems.subl` 里就有五条这样的定理
（`addComm`、`addAssoc`、`addZero`、`mulOne`、`mulZero`）。

## 算术矛盾（Farkas）

线性算术目标由 Farkas 风格引擎处理：找假设的非负组合，推出矛盾。

```subl
fun impossible(x: Int, y: Int, z: Int)<x <= y ∧ y <= z ∧ z < x>: Nat<False> = 0
```

`x ≤ y ≤ z < x` 不可能成立，所以 `<False>`（推出任何东西）成立。
「这些假设自相矛盾」类目标就是这样证的。

## 量词

命题可以带量词：`∀ n. (n : Nat) → n >= 0`（「对每个自然数 `n`……」）、
`∃ k. …`（「存在 `k` 使得……」），甚至唯一存在 `∃! x. …`。
全称目标有个常用诀窍：把目标写成契约，函数体只给一句 `axiom True`，
归纳/量词的活儿由证明器做：

```subl
fun doubleNonneg()<∀ n. (n : Nat) → 2 * n >= n>: Null {
    axiom True
}
```

## 策略名字

证明体里用 `#名字[目标]` 语句。当前注册表
（`crates/subl-frontend/src/strategy.rs`）有十六个：

| 策略 | 行为（简述） |
|---|---|
| `#simp` | 化简 / 归一化 |
| `#rw` | 用事实重写 |
| `#ring` | 环归一化（交换环恒等式） |
| `#linarith` | 线性算术 |
| `#omega` | 整数/Nat 算术 |
| `#decide` | 有界判定过程 |
| `#cases` | 分情况 |
| `#induction` | 归纳 |
| `#inst` | 实例化假设 |
| `#apply` | 应用已知蕴含 |
| `#contradiction` | 推出矛盾 |
| `#split` | 拆合取 |
| `#intro` | 引入蕴含前提 |
| `#exact` | 事实精确匹配 |
| `#auto` | 依次尝试证明引擎（仅默认 profile） |
| `#blast` | 激进搜索（仅默认 profile） |

Profile：项目（或子树里的 `.settings`）可声明 `profile kernel`。
kernel 模块里禁用 `#auto`、`#blast`（`E-STRATEGY-NOT-IN-PROFILE`）
——基础库代码必须说清用的是哪个策略。用 `subl-frontend profiles <目录>`
审计任意项目。

## `prove` 风格块与存在量词

证存在命题时，在块里用 `∃ x = v . P` 证明语句给出 witness；
*用*存在命题时，`obtain` 消去它，引入一个新名字和它的性质。
也有单表达式形式：`{ p by { …证明… } => 函数体 }` 先证 `p`，
再在 `p` 的作用域里求值 `函数体`。

## 证明器今天不做的事

- 非线性算术目标，比如带变量指数的 `n * n` 恒等式——
  `E-STRATEGY-FAIL` / `E-CANNOT-PROVE`。
- 对任意用户递归函数的任意归纳；某些容器引理目前仍靠体内 `axiom`
  撑着（见 `stdlib/list.subl` 头部注释——文件诚实地写明了哪些后件
  已证明、哪些是假设）。
- 没有由内核检查的证明*项*：证明器只回答是/否（带内部证书）。
  `formal/` 里的 Lean 形式化建模的是核心语言语义，不是这个搜索过程。

## 新手清单

1. 用 `∴` 或契约说清目标。
2. 搜集事实：`axiom`、你调过的函数的契约、分支条件。证明器自动看得见。
3. 卡住了就加策略提示（`#ring`、`#linarith`、`#auto`）。
4. 还不行就缩小目标——用 `∧` 拆开或放弱——而不是加强 `axiom`。
