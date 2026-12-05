# 编译性能

## 计时开关

```text
SUBL_TIMING=1
SUBL_TIMING_PROOF=1
```

`SUBL_TIMING` 输出 project load / parse / lower 各阶段耗时；`SUBL_TIMING_PROOF` 输出单次后件证明耗时。

## 已落地优化

### 1. conformance 有界并行

独立 conformance 用例并行执行（编译、发射、Node）。并行度取
`available_parallelism`，上限 8。

实测：

```text
顺序执行：约 183s
并行执行：约 75s（4 核）
```

### 2. stdlib map 后件公理量词化

`List.map` 的成员关系公理从开放公式：

```text
(x ∈ self) → (f(x) ∈ $)
```

改为完整量化形式：

```text
∀ x. (x : T) → (x ∈ self) → (f(x) ∈ $)
```

这样后件检查可以直接命中公理，避免在大上下文里做无谓搜索。

实测 `lower ext stdlib.map`：

```text
约 462ms → 约 11ms
```

### 3. `#ring` 快速半环归一化

新增 `#ring[命题]`：

- 加法交换/结合
- `a + 0 = a`
- `a * 0 = 0`
- `a * 1 = a`

用于标准定理库，避免在大量全局事实下调用完整证明器。

## 多线程边界

当前安全收益最高的是：

1. 并行 conformance / 独立编译单元
2. 并行文件读取和解析（后续可选）
3. 保持 lower/prove 单线程，确保 `DefId`、symbol 顺序和 `.sir` 确定性

不直接并行 lower/prove：共享 `TypeTable` / `SymbolTable` / 证明上下文，且会破坏确定性。