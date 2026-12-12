# 证明语句

[返回中文 Wiki](../README.md) | [English](../../en/language/proofs.md)

> 本页代码在 `target/wiki-verify/proofs/` 跑通。

Sublimation Omega 把命题也写进源码。编译器会尝试从已有事实推出你写的结论；推不出来就报错。

> 本页只讲**怎么用**，不讲证明器内部算法。

## `axiom`：引入事实

```subl
axiom p
axiom p → q
```

`axiom` 可以写在函数体里（局部事实），也可以写在文件顶层（全局事实）：

```subl
axiom globalFact

fun useGlobal(): Null {
    ∴ globalFact
}
```

## `∴`：断言结论

```subl
axiom p
axiom p → q
∴ q
```

编译器会检查：从当前上下文（`axiom`、分支事实、契约后件等）能否推出 `q`。

## `∵ ... ∴ ...`：给出前提

普通写法：

```subl
∵ p ∴ q
```

用于定理形式时，先写量化的定理，再写前提：

```subl
∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
  n : Int, n > 0
∴ n + n > 0
```

> `∵ a, b ∴ c` 这种“多个普通事实”的写法当前不会自动当成蕴含链；请拆成 `∵ a ∴ b` 再 `∵ b ∴ c`，或使用量化的定理形式。

## 常用符号

| 写法 | 含义 |
|---|---|
| `→` | 蕴含 |
| `∧` | 且 |
| `∨` | 或 |
| `¬` | 非 |
| `↔` | 当且仅当 |
| `∀ n. ...` | 对所有 n |
| `∃ k. ...` | 存在 k |
| `x : T` | x 的类型是 T |
| `a = b` / `a ≠ b` | 相等 / 不等 |
| `a <= b` / `a >= b` | 大小关系 |
| `e ∈ xs` | 成员关系 |

例子：

```subl
fun structure(): Null {
    axiom a ∧ b
    ∴ a
    ∴ a ∨ b
    ∴ a → a
}
```

## 量词

全称实例化：

```subl
axiom ∀ n. (n : Nat) → n >= 0
∴ 3 >= 0
```

存在见证可以自动搜索：

```subl
∴ ∃ k. (k : Nat) ∧ k + 1 = 2
```

也可以显式给出见证。注意它是**独立证明语句**，前面不能加 `∴`：

```subl
∃ x = mySqrt2(), y = mySqrt2(), z = myR() .
  myIrrational(x) = 1 ∧ myPow(x, y, z) = 1
```

多绑定用逗号；绑定值可以是任意表达式，也可以是自定义类型。

## 类型命题

```subl
var n: Nat = 1
∴ n : Int
∴ n : Any
```

## 策略

在语句前写 `#策略名[命题]`：

```subl
#simp[3 * 2 + 6 = 12]
#linarith[1 + 1 = 2]
#auto[p]
#ring[2 * 2 = 4]
#peano[∀ k. (k : Nat) → k + 0 = k]
#cases[∀ b. (b : Bool) → b = True ∨ b = False]
```

以上策略实测通过。失败会得到 `E-STRATEGY-FAIL`，并附带下一步建议。

- `#simp` 会做字面计算，并展开当前作用域里可见的函数定义（包括 `when` 分支），但不会做量词消解或一般搜索。
- `#peano` 对内置 `Nat` 做归纳；对自定义 ADT（如 `type MyNat = Zero | Succ`）也会按构造子做结构归纳。
- `#cases` 对 ADT / 结构体做分情况：`Bool` 字段拆成 `True` / `False`，并加入字段投影等式。

## 谓词归纳

命题参数可以应用到项上，因此可以声明通用归纳原理：

```subl
struct Zero
struct Succ(pred: MyNat)
type MyNat = Zero | Succ

fun myAdd(a: MyNat, b: MyNat): MyNat = when(a) {
    Zero -> b
    is Succ(p) -> Succ(myAdd(p, b))
}

axiom ∀@P. P(Zero) →
    (∀ n. (n : MyNat) → P(n) → P(Succ(n))) →
    ∀ n. (n : MyNat) → P(n)

fun main(): IO[Null] {
    #induct[∀ n. (n : MyNat) → myAdd(n, Zero) = n]
    print("ok")
}
```

`P(Zero)`、`P(n)`、`P(Succ(n))` 是谓词参数应用。`#induct` 会把 `P(t)` 实例化成目标谓词，证明 base / step 后接受结论。没有声明 `∀@P` 归纳公理时，`#induct` 会失败。

## 自动归纳

简单的一元自然数目标可以直接断言，编译器会尝试归纳：

```subl
axiom p
∴ ∀ k. (k : Nat) → 2 * k >= k
```

## 证明级分支

### `if [P]`

```subl
axiom p
if [p] {
    axiom q
} else {
    axiom q
}
∴ q
```

### `when [P ∨ Q]`

```subl
axiom p
when[p ∨ q] {
    p -> { axiom r }
    q -> { axiom r }
}
∴ r
```

两个分支都能建立 `r`，所以分支之后 `r` 成立。

## `@theorem`：注册定理

```subl
@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    axiom True
}
```

注册后可以按量化的前后件形式复用：

```subl
axiom n : Int
axiom n > 0
∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
  n : Int, n > 0
∴ n + n > 0
```

## 失败时

```subl
fun main(): IO[Null] {
    ∴ 1 = 2
    print("x")
}
```

会得到：

```text
Error[E-CANNOT-PROVE]: 无法证明 `∴` 后的结论
```

这不是“运行时异常”，而是编译期证明失败。补充 `axiom`、拆分步骤，或使用合适的策略。

## 完整例子

```subl
// 顶层 axiom 是全局事实。
axiom globalFact

fun useGlobal(): Null {
    ∴ globalFact
}

fun basic(): Null {
    axiom p
    axiom p → q
    ∵ p ∴ q
}

fun structure(): Null {
    axiom a ∧ b
    ∴ a
    ∴ a ∨ b
    ∴ a → a
}

fun quantifiers(): Null {
    axiom ∀ n. (n : Nat) → n >= 0
    ∴ 3 >= 0
    ∴ ∃ k. (k : Nat) ∧ k + 1 = 2
}

fun strategies(): Null {
    axiom p
    #simp[3 * 2 + 6 = 12]
    #linarith[1 + 1 = 2]
    #auto[p]
    #ring[2 * 2 = 4]
    #peano[∀ k. (k : Nat) → k + 0 = k]
    #cases[∀ b. (b : Bool) → b = True ∨ b = False]
    ∴ ∀ k. (k : Nat) → 2 * k >= k
}

fun typing(): Null {
    var n: Nat = 1
    ∴ n : Int
    ∴ n : Any
}

fun branch(): Null {
    axiom p
    if [p] {
        axiom q
    } else {
        axiom q
    }
    ∴ q
}

fun split(): Null {
    axiom p
    when[p ∨ q] {
        p -> { axiom r }
        q -> { axiom r }
    }
    ∴ r
}

@theorem
fun doublePos(n: Int)<n > 0>: Null<n + n > 0> {
    axiom True
}

fun main(): IO[Null] = do {
    basic()
    useGlobal()
    structure()
    quantifiers()
    strategies()
    typing()
    branch()
    split()

    axiom n : Int
    axiom n > 0
    ∵ ∀ n. (n : Int) → n > 0 → n + n > 0,
      n : Int, n > 0
    ∴ n + n > 0

    axiom x : Int
    axiom y : Int
    axiom x <= y
    axiom y <= x
    ∴ x = y

    print("ok")
}
```

预期输出：

```text
ok
```

## 已验证

- 探针：`target/wiki-verify/proofs/main.subl`
- 符号补充探针：`target/wiki-verify/proofs-extra2/`（`¬`、`↔`、`∈`、`≠`）
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/proofs -o target/wiki-verify/out/proofs.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/proofs.sir -o target/wiki-verify/out/proofs
node target/wiki-verify/out/proofs/main.mjs
```
