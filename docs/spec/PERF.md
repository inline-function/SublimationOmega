# 编译性能

## 计时开关

```text
SUBL_TIMING=1
```

`SUBL_TIMING` 输出 project load / parse / lower 各阶段耗时，以及超过 4ms 的单函数/扩展耗时。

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

### 4. 事实栈改为长度检查点

`lower` 中大量

```text
let saved = self.facts.clone();
... push ...
self.facts = saved;
```

改为记录 `facts.len()` 并在作用域结束时 `truncate`。每个 `when` 分支、`if`
分支、lambda 和证明块不再深拷贝整个事实集合；函数入口也直接在已有全局事实上
继续 push，结束时回到基线，而不是每个函数都 `global_facts.to_vec()`。

实测 `stdlib-usage` 的 `lower bodies`：

```text
约 458ms → 约 264ms
```

### 5. 后件按合取拆分并优先命中事实

`verify_goal` 现在：

1. 先把 `And` 后件递归拆成独立子目标；
2. 每个子目标先做忽略 span 的结构相等匹配，直接命中已有的 `axiom` 事实；
3. 再尝试 `#ring` / `#simp` 的归一化快速路径；
4. 最后才进入完整证明器与 Farkas 证书提取。

这让 `filter` / `map` / `append` / `reverse` / `take` / `drop` 这类已经把后件写成
`axiom` 的扩展不再对量词成员关系做完整搜索，也避免对已命中的事实运行线性算术
证书提取。

实测：

```text
扩展后件检查：约 12–47ms → 约 0.1–0.25ms
算术定理后件：约 20ms   → 小于 0.1ms
```

### 6. 避免函数签名重复克隆

函数体主循环直接借用 `&FunSig`，不再对每个函数执行
`sigs.get(&key).cloned()`。顶层扩展也直接复用全局事实基线，不再每次复制。

### 7. 并行解析

各源文件在 CST 合并前互相独立。现在按文件并行 lex/parse，再按原始文件顺序合并
token、node、诊断与模块，保持输出确定性。并行度取
`available_parallelism`，上限 8；文件数少于 4 时仍走单线程，避免调度开销。

实测 `stdlib-usage`：

```text
parse：约 20ms → 约 11ms
```

并行解析不改变输出：对 `stdlib-usage` 连续 `emit --dump-ir` 三次，dump 的
SHA256 完全相同。

### 9. `$` 后件快速路径

`verify_goal` 在“直接命中事实 / `#ring` / `#simp`”之前，先把后件中的 `$`
替换成函数体返回项。这样 `<$ = a + b>` 这类后件不会进入完整事实搜索。

实测 `examples/large-interpreter/laws`：

```text
addNat / doubleNat / sum3 / tokenCount：约 65–84ms → 小于 1ms
large-interpreter lower：约 800ms → 约 480ms
```

### 10. 深 IO 链鲁棒性

长 `do` 块和长 `<-` 绑定链会把 HIR 变成很深的 `Then` / `Bind` 嵌套。此前
JS 发射和前端 lowering 都会栈溢出。

- 后端对 `Then` / `Bind` 链做迭代展平，不再逐层递归发射
- 前端 lowering 与后端 JS 发射都在 64 MiB 栈线程上运行
- 新增 conformance 回归：`deep-do-block`（80 条 print）与
  `deep-bind-chain`（70 条 `<-` 绑定）

### 11. 综合结果

`tests/conformance/cases/stdlib-usage`（12 个文件，完整 stdlib）：

```text
lower bodies：约 458ms → 约 45–55ms
lower 总计：  约 480ms → 约 49–55ms
compile 总计：约 500ms → 约 68–73ms
```

`examples/large-interpreter`（22 个文件，约 1660 行用户代码）：

```text
parse：约 119ms
lower：约 480ms
compile：约 540–950ms（debug，随系统负载波动）
```

阶段计时现在还会输出 `lower fn-loop` 与 `lower ext-loop`，便于区分普通函数与
扩展函数的成本。

## 多线程边界

当前安全收益最高的是：

1. 并行 conformance / 独立编译单元
2. 并行文件解析（已落地；读取仍串行）
3. 保持 lower/prove 单线程，确保 `DefId`、symbol 顺序和 `.sir` 确定性

不直接并行 lower/prove：共享 `TypeTable` / `SymbolTable` / 证明上下文，且会破坏确定性。