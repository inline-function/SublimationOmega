# L1 — 下沉 r^sqrt2 = 2

## 状态

L1 完成。`check` 通过。

## 替换了什么

L0 直接使用：

```subl
axiom myPow(myR(), mySqrt2(), myTwo()) = 1
```

L1 不再使用它，而是用一条**幂组合规则的具体实例**：

```text
(sqrt2^sqrt2 = r) ∧ (sqrt2^2 = 2) ∧ (sqrt2*sqrt2 = 2)
  → r^sqrt2 = 2
```

`derivePowR` 从三个较低事实和这条规则推出目标。目标本身不是公理。

原本想写成全称规则：

```text
∀ a b c d e. Pow(a,b,c) ∧ Pow(a,b*d,e) → Pow(c,d,e)
```

但证明器不能可靠实例化带函数项的多变量量词；因此退化为规则的一个具体实例。

## 定理

`theoremL1` 使用显式见证（独立语句，不加 `∴`）：

```subl
∃ x = mySqrt2(), y = mySqrt2(), z = myR() .
  myIrrational(x) = 1 ∧ myIrrational(y) = 1 ∧
  myPow(x, y, z) = 1 ∧ myRational(z) = 1
```

无理分支用 `x = r, y = sqrt2, z = 2`。

## 检查

```powershell
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-foundations
# ok: lasatong/cosplayUser/omega-foundations
```

## 删公理测试

只保留 `base + l1` 的副本，删除规则实例：

```subl
axiom ((myPow(mySqrt2(), mySqrt2(), myR()) = 1) ∧ ... ) → (myPow(myR(), mySqrt2(), myTwo()) = 1)
```

`check` 失败：`derivePowR` 与定理分支报 `E-CANNOT-PROVE`，存在语句报“存在见证不满足命题”。

## L1 剩余公理

- `myIrrational(mySqrt2()) = 1`
- `myPow(mySqrt2(), mySqrt2(), myR()) = 1`
- `myPow(mySqrt2(), myTwo(), myTwo()) = 1`
- `myMul(mySqrt2(), mySqrt2()) = myTwo()`
- `myRational(myTwo()) = 1`
- `¬(myRational(myR()) = 1) → myIrrational(myR()) = 1`
- 幂组合规则的具体实例

## 下一步（L2 已部分推进）

L2 已定义 MyNat/MyInt/MyRat/MyReal，并证明 `myAddZero`、`myMulZero`。`myMul`/`myPow` 公理仍未替换。
