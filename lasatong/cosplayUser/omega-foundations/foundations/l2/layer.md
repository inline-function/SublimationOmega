# L2 — 对象层定义与部分证明

## 状态

**定义层完成；已证明 `myAddZero`、`myMulZero`、`myAddAssoc`、`myAddComm`、`myMulAddDistrib`、`myMulAssoc`；`MyInt`/`MyRat` 的代数定律尚未完成。**

`foundations/l2/l2.subl` 的 `check` 通过。

## 已定义

- `MyNat = MyZero | MySucc(MyNat)`，`myNatAdd` / `myNatMul` / `myNatEq` / `myNatCmp` / `myNatSub`。
- `MyInt(sign, mag)`，零/正/负构造、`myIntAdd` / `myIntMul` / `myIntEq` / `myIntNegate`。
- `MyRat(num: MyInt, den: MyNat)`，零/一、`myRatAdd` / `myRatMul` / `myRatEq`（未约分）。
- `MyReal(cut: (MyRat) => Bool)`（Dedekind cut 的外壳）。
- `mySqrt2Cut(r) = myRatLt(myRatSquare(r), myRatTwo())`：按“平方小于 2”定义，不再是恒 False 占位。

## 已证明

- `myAddZero`: `∀ n. (n : MyNat) → myNatAdd(n, MyZero) = n`
- `myMulZero`: `∀ n. (n : MyNat) → myNatMul(n, MyZero) = MyZero`
- `myAddAssoc`: `∀ a b c. myNatAdd(myNatAdd(a,b),c) = myNatAdd(a,myNatAdd(b,c))`
- `myAddComm`: `∀ a b. myNatAdd(a,b) = myNatAdd(b,a)`
- `myMulAddDistrib`: `∀ a b c. myNatMul(a,myNatAdd(b,c)) = myNatAdd(myNatMul(a,b),myNatMul(a,c))`
- `myMulAssoc`: `∀ a b c. myNatMul(myNatMul(a,b),c) = myNatMul(a,myNatMul(b,c))`

证明方式：把具体归纳公理写成 implication，然后用：

```subl
∵ (base ∧ step) → ∀ n. ...,
  base,
  step
∴ ∀ n. ...
```

这是可用的；不是 `#simp`，也不是把结论直接设成公理。

## 检查

```powershell
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-foundations
# ok: lasatong/cosplayUser/omega-foundations
```

## 删公理测试

L2 的 `myAddZero` 依赖证明中 `∵` 前提里的具体归纳公式。隔离副本删除该前提：

```subl
∵ (myNatAdd(MyZero, MyZero) = MyZero ∧ ...) → ∀ n. ...
```

`check` 失败：

```text
Error[E-THEOREM-NOT-FOUND]: 找不到匹配的定理形式
  --> foundations/l2/l2.subl:170:5
```

这说明 `myAddZero` 不是直接公理，而是依赖显式归纳前提。

## 卡点

1. **通用谓词归纳不可用**：`∀@P` 只支持 nullary 命题参数，`P(n)` 不能作为命题。因此不能写通用 Peano 归纳；每个具体性质都要手写归纳公式。
2. **`#simp` 不展开递归函数**：`myNatAdd(n,MyZero)` 不会自动化成 `n`；必须把递归方程作为基础公理/引理。
3. **`mySqrt2Cut` 只是定义**：还没有证明它满足 Dedekind cut 的单调/闭合性质，也没有 `sqrt2^2=2`。
4. **L3 的奇偶性/无限下降仍需大量具体归纳实例**，尚未完成。

## 为什么没有继续堆到 5000 行

具体归纳是可行的，但每个性质都需要单独的归纳公式与基础/步骤公理；要完成 sqrt2 无理性还需要 `MyRat` 约分、序、乘法引理等大量具体实例。当前先把已能证明的两个基础定律落地，避免用空洞定义充数。
## 跳过的定律（原因）

- `MyInt` 加法交换/结合/零元：需要按符号/绝对值分类并展开 `myIntAdd`，证明器不展开函数；没有把它直接设为公理。
- `MyRat` 等价关系的自反/对称/传递：需要 `myIntMul`/`myRatEq` 的展开与重写，当前同样卡住。
- `mySqrt2Cut` 的合法 cut 性质（非空、向下封闭、无最大元）：需要 `myRatLt`/`myRatMul` 的序与域引理；`mySqrt2Cut` 已按定义写出，但性质未证明。

这些不是“忘了做”，而是同一类证明器展开/分类限制。

### MyInt/MyRat 尝试的报错

最小尝试：

```subl
∴ ∀ a. (a : MyInt) → myIntAdd(a, myIntZero()) = a
∴ ∀ a. (a : MyRat) → myRatEq(a, a) = True
```

实际均为：

```text
Error[E-CANNOT-PROVE]: 无法证明 `∴` 后的结论
  --> foundations/probe7/probe7.subl:2:5
  --> foundations/probe7/probe7.subl:6:5
```

需要先让证明器能展开 `myIntAdd` / `myRatEq`，或为每个符号组合提供具体分类引理。
