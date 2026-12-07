# L0 依赖

## 对象层

`foundations/base/base.subl` 提供：

- `MyReal = MySqrt2 | MyR | MyTwo`
- `mySqrt2()`, `myR()`, `myTwo()`
- 指示函数 `myRational`, `myIrrational`, `myPow`
- `myMul`

base 中没有公理，只有符号与默认函数体。

## 逻辑依赖

`theoremL0` 使用：

- 证明级 `if [myRational(myR()) = 1]` 分类讨论
- `¬(myRational(myR()) = 1) → myIrrational(myR()) = 1`
- 析取引入（从具体合取得到析取）

## 公理依赖

| 公理 | 用途 |
|---|---|
| `myIrrational(mySqrt2()) = 1` | 两个分支的 sqrt2 无理 |
| `myPow(mySqrt2(), mySqrt2(), myR()) = 1` | 有理分支 x^y=r |
| `myPow(myR(), mySqrt2(), myTwo()) = 1` | 无理分支 r^sqrt2=2（L1 替换） |
| `myRational(myTwo()) = 1` | 2 是有理数 |
| `¬(myRational(myR()) = 1) → myIrrational(myR()) = 1` | 分支二得到 Irr(r) |

## 不依赖

- `MyNat` / `MyInt` / `MyRat` 的具体定义（L2/L3）。
- 任何数论引理（sqrt2 无理性的具体证明）。