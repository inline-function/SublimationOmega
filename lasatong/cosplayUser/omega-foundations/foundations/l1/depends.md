# L1 依赖

## 依赖层

- `foundations/base`：`MyReal` 与谓词符号。
- 不依赖 `foundations/l0` 的高层定理或 `myPow(r,sqrt2,2)` 公理。
- L1 的 `l0` 目录可以不存在；删公理测试就是在 `base + l1` 上做的。

## 证明依赖

| 前提 | 用途 |
|---|---|
| `myPow(sqrt2, sqrt2, r) = 1` | r 的定义 |
| `myPow(sqrt2, 2, 2) = 1` | 2 的平方 |
| `myMul(sqrt2, sqrt2) = 2` | 指数相加 |
| 规则实例 | 从两个幂事实推出 r^sqrt2=2 |

## 公理依赖

见 `layer.md` 的“L1 剩余公理”。

## 未完成的下沉

- `myPow(sqrt2,2,2)` 应由 `myMul(sqrt2,sqrt2)=2` 和幂的定义推出。
- `myMul` 应由 MyReal 的乘法定义推出。
- 这些需要 L2 的 `MyReal` 表示与实数乘法，当前证明器无法展开相关函数。