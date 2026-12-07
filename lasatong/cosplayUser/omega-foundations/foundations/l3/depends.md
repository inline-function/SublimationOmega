# L3 依赖（阻塞状态）

## 需要但尚未提供

- `MyNat` 归纳原理。
- `myNatAdd` / `myNatMul` 的代数引理（结合律、交换律、消去律）。
- `MyInt` 的符号/绝对值运算。
- `MyRat` 的约分与唯一表示。
- `MyReal` 的 Dedekind cut 与序。
- `sqrt2` 的 cut 定义与 `sqrt2^2=2`。
- 奇偶性、最小反例/无限下降。

## 当前上游

`l2` 只提供定义骨架；`l1` 仍使用 `myPow`/`myMul` 公理。L3 完成后应删除这些公理。

## 结论

L3 未开始正式证明，阻塞在自定义 ADT 归纳与函数展开。详见 `layer.md`。