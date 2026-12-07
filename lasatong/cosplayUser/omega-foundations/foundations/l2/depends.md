# L2 依赖

## 已完成定义

- `MyNat` / `MyInt` / `MyRat` / `MyReal` 的类型骨架。
- `myNatAdd` / `myNatMul` / `myNatEq` 的结构递归函数。
- `MyReal` 的 cut 字段与 `mySqrt2Real` 占位。

## 尚未提供的证明依赖

- `MyNat` 归纳原理（对象层）。
- `MyRat` 的约分、序、域公理/引理。
- Dedekind cut 的单调性、闭合性。
- `mySqrt2Cut` 的正确性（平方小于 2）。

## 对 L1 的影响

L1 的 `myMul` 与 `myPow` 公理尚未被 L2 替换；L1 仍然依赖它们。L2 完成后应删除：

- `myMul(mySqrt2(), mySqrt2()) = myTwo()`
- `myPow(mySqrt2(), myTwo(), myTwo()) = 1`

并用 `MyReal` 乘法和幂定义证明。

## 证明器边界

见 `layer.md` 的 `#simp` / `E-CANNOT-PROVE` 复现。当前无法把 `MyNat` 的递归函数展开到证明中，因而无法完成 L3 的奇偶性/无限下降证明。