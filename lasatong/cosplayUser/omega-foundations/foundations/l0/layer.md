# L0 — 高层公理版本

## 状态

L0 完成。`check` 通过。

## 结论的陈述

使用显式见证（注意：显式 `∃` 是独立语句，前面不能加 `∴`）：

```subl
∃ x = mySqrt2(), y = mySqrt2(), z = myR() .
  myIrrational(x) = 1 ∧ myIrrational(y) = 1 ∧
  myPow(x, y, z) = 1 ∧ myRational(z) = 1
```

这就是字面形式的存在命题；不再使用两个见证的析取。

## 定理

`foundations/l0/l0.subl` 的 `theoremL0`：

- 若 `myRational(myR()) = 1`：取 `x = sqrt2, y = sqrt2, z = r`。
- 否则：从 `¬Rat(r) → Irr(r)` 得到 `Irr(r)`，取 `x = r, y = sqrt2, z = 2`。

## 检查

```powershell
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-foundations
# ok: lasatong/cosplayUser/omega-foundations
```

## 删公理测试

在只保留 `base + l0` 的副本中删除：

```subl
axiom myPow(myR(), mySqrt2(), myTwo()) = 1
```

`check` 失败（具体行号见最新隔离副本输出）：

```text
Error[E-CANNOT-PROVE]: 存在见证不满足命题
  --> foundations/l0/l0.subl:16:9
```

说明 L0 的“r^sqrt2 = 2”分支确实依赖这条高层公理。

## L0 的公理

- `myIrrational(mySqrt2()) = 1`
- `myPow(mySqrt2(), mySqrt2(), myR()) = 1`
- `myPow(myR(), mySqrt2(), myTwo()) = 1`（L1 将替换）
- `myRational(myTwo()) = 1`
- `¬(myRational(myR()) = 1) → myIrrational(myR()) = 1`

## 已解决

显式 `∃ x = ... . ...` 可用；之前的失败只是因为多写了 `∴`。内置和自定义类型都支持。
