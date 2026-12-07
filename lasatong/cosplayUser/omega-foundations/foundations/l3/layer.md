# L3 — 尝试与当前状态

## 状态

**未完成，但比上一轮前进了一步。**

- 具体归纳公理可以解析，并被 `∵` 应用。
- L2 已证明 `myAddZero`、`myMulZero`。
- 通用谓词归纳 `P(n)` 仍不可表达；L3 的奇偶性/无限下降尚未完成。

## 目标

1. `MyNat` Peano 归纳（通用性质）。
2. `MyInt` 由 `MyNat` 构造，`MyRat` 由 `MyInt` 构造。
3. 假设 `sqrt2 = p/q`，推出 `p^2 = 2 q^2`。
4. 奇偶性推出 `p,q` 同为偶数，得到无限下降/最小反例矛盾。
5. 回头删除 L0/L1 的 `myIrrational(mySqrt2()) = 1` 公理。

## 已尝试

### `#simp` 不展开递归函数

```subl
fun myAddZero(n: MyNat): Null<myAdd(n, Z) = n> {
    #simp[myAdd(n, Z) = n]
}
```

```text
Error[E-STRATEGY-FAIL]: 策略 `#simp` 未能证明命题
Error[E-CANNOT-PROVE]: 无法证明后件
```

### 具体归纳公式 + `∵` 可行

L2 中：

```subl
∵ (base ∧ (∀ n. (n:MyNat) → P(n) → P(Succ(n)))) → ∀ n. (n:MyNat) → P(n),
  base,
  (∀ n. ... → ...)
∴ ∀ n. (n:MyNat) → myNatAdd(n, MyZero) = n
```

这条路径成功，`myAddZero` / `myMulZero` 已证明。

### 通用谓词归纳不可用

`∀@P` 只支持 nullary 命题参数：`axiom ∀@P. P` 可以解析，但 `P(n)` 报 `E-PARSE-EXPECTED-PROP`。因此无法写出通用 Peano 归纳，只能为每个具体性质手写归纳公式。

## 仍然阻塞

1. **通用谓词归纳**：无法表达 `∀P. ...`，每个性质要单独写公式。
2. **递归函数不展开**：`myNatAdd` / `myNatMul` 的定义不参与证明重写；只能把递归方程作为基础公理。
3. **sqrt2 cut 性质未证**：`mySqrt2Cut` 已按“平方小于 2”定义，但单调性、闭合性、`sqrt2^2=2` 未证明。
4. **奇偶性/无限下降**：需要大量具体归纳实例与 `MyRat` 约分/序引理，尚未完成。

## 结论

L2 的定义与两个基础引理是真实前进；L3 的 sqrt2 无理性仍未完成。不是“再写几百行就一定过”，但也不是完全无路：需要继续把具体归纳公式与算术引理一层层写出来。当前时间点停在 L2 的两个基础定律，并如实记录 L3 缺口。