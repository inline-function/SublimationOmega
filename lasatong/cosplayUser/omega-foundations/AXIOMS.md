# AXIOMS — Omega Foundations

## 原则

- 没有 `axiom False`。
- 最终结论不是公理；L0/L1 的结论由具体见证的析取证明。
- 每层是独立模块；单项目里公理全局可见，所以删公理测试用“只保留 base + 本层”的隔离副本。

## L0（高层）

| 编号 | 公理 | 类型 | 被谁使用 | 删除后果 |
|---|---|---|---|---|
| L0.1 | `myIrrational(mySqrt2()) = 1` | foundational | L0/L1 结论 | 未单独删；应使 sqrt2 分支失败 |
| L0.2 | `myPow(mySqrt2(), mySqrt2(), myR()) = 1` | foundational | L0/L1 有理分支 | 未单独删；应使有理分支失败 |
| L0.3 | `myPow(myR(), mySqrt2(), myTwo()) = 1` | foundational/high | L0 无理分支 | **已删测试：L0 失败** |
| L0.4 | `myRational(myTwo()) = 1` | foundational | L0/L1 无理分支 | 未单独删；应使 2 有理失败 |
| L0.5 | `¬(myRational(myR()) = 1) → myIrrational(myR()) = 1` | logical/definitional bridge | L0/L1 无理分支 | 未单独删；应使 Irr(r) 失败 |

## L1（下沉 r^sqrt2=2）

| 编号 | 公理 | 类型 | 被谁使用 | 删除后果 |
|---|---|---|---|---|
| L1.1 | `myIrrational(mySqrt2()) = 1` | foundational | L1 结论 | 未单独删 |
| L1.2 | `myPow(mySqrt2(), mySqrt2(), myR()) = 1` | foundational | 规则实例前提 | 未单独删 |
| L1.3 | `myPow(mySqrt2(), myTwo(), myTwo()) = 1` | foundational | 规则实例前提 | 未单独删 |
| L1.4 | `myMul(mySqrt2(), mySqrt2()) = myTwo()` | foundational | 规则实例前提 | 未单独删 |
| L1.5 | `myRational(myTwo()) = 1` | foundational | 结论 | 未单独删 |
| L1.6 | `¬(myRational(myR()) = 1) → myIrrational(myR()) = 1` | logical/definitional bridge | 无理分支 | 未单独删 |
| L1.7 | `(Pow(sqrt2,sqrt2,r) ∧ Pow(sqrt2,2,2) ∧ Mul(sqrt2,sqrt2)=2) → Pow(r,sqrt2,2)` | derived-rule instance | `derivePowR` | **已删测试：L1 失败** |

“derived-rule instance”表示它是幂组合规则的一个具体实例，不是把目标直接写成公理；全称规则因证明器不能实例化多变量/函数项量词而无法使用。

## L2（定义 + 两个基础引理）

### 全局公理（递归方程与归纳步骤）

| 编号 | 公理 | 类型 | 被谁使用 |
|---|---|---|---|
| L2.1 | `∀ b. myNatAdd(MyZero,b)=b` | foundational recursion equation | myAddZero |
| L2.2 | `∀ n b. myNatAdd(MySucc(n),b)=MySucc(myNatAdd(n,b))` | foundational recursion equation | myAddZero |
| L2.3 | `myNatAdd(MyZero,MyZero)=MyZero` | derived/base instance | myAddZero |
| L2.4 | `∀ n. myNatAdd(n,MyZero)=n → myNatAdd(MySucc(n),MyZero)=MySucc(n)` | induction step instance | myAddZero |
| L2.5 | `myNatMul(MyZero,MyZero)=MyZero` | derived/base instance | myMulZero |
| L2.6 | `∀ n. myNatMul(n,MyZero)=MyZero → myNatMul(MySucc(n),MyZero)=MyZero` | induction step instance | myMulZero |

### 证明局部前提

`myAddZero` / `myMulZero` 的 `∵` 前提中包含具体归纳公式：

```text
(base ∧ step) → ∀ n. ...
```

它不是全局 `axiom`，而是该证明的显式前提。删除它后 `myAddZero` 报 `E-THEOREM-NOT-FOUND`。

## L3（阻塞）

未完成。具体归纳可用于 L2 两个引理，但通用谓词归纳 `P(n)` 不可表达；sqrt2 cut 与奇偶性/无限下降尚未证明。

## 逻辑基座

L0/L1 的证明还依赖本语言的推理规则：

- 证明级 `if [P]` 的穷尽分支；
- 蕴含消去/引入；
- 合取消去与析取引入；
- 等式代换（在证明器支持的范围内）。

这些不是数学公理，而是语言内核的证明规则；它们不在本文件逐条展开。

## 删公理测试复现

```powershell
# L0-only 副本，删除 L0.3
cargo run -q -p subl-frontend -- check target/cosplayUser/omega-foundations-l0only
# Error[E-CANNOT-PROVE]: ... l0.subl:16:9

# L1-only 副本，删除 L1.7
cargo run -q -p subl-frontend -- check target/cosplayUser/omega-foundations-l1only
# Error[E-CANNOT-PROVE]: ... l1.subl:17:5
```

完整输出记录在 `foundations/l0/layer.md` 与 `foundations/l1/layer.md`。


### L2 追加（代数定律的 base/step）

| 编号 | 公理 | 用于 |
|---|---|---|
| L2.7 | `myNatAdd` 结合律 base | myAddAssoc |
| L2.8 | `myNatAdd` 结合律 step | myAddAssoc |
| L2.9 | `myNatAdd` 交换律 base | myAddComm |
| L2.10 | `myNatAdd` 交换律 step | myAddComm |
| L2.11 | `myNatMul` 分配律 base | myMulAddDistrib |
| L2.12 | `myNatMul` 分配律 step | myMulAddDistrib |
| L2.13 | `myNatMul` 结合律 base | myMulAssoc |
| L2.14 | `myNatMul` 结合律 step | myMulAssoc |

这些是具体归纳的 base/step 公理，不是目标定律本身。每条定律的证明还使用 `∵` 前提里的具体归纳公式；删除该公式后，对应 `∴` 会报 `E-THEOREM-NOT-FOUND`（与 `myAddZero` 的删除测试同型）。

MyInt / MyRat 的代数定律未证明，也没有新增相关公理。
