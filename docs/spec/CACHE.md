# 持久化证明缓存 / Persistent Proof Cache

## 目的 / Purpose

`check` 每次都会重新证明所有目标；本缓存把成功的证明结果写入磁盘，
源码未变化时第二次 `check` 直接复用，跳过证明搜索。

## 三层结构 / Three Layers

实现位于 `crates/subl-frontend/src/prover/cache.rs`（P0–P3 重构后）：

1. **单次证明内**：`ProofCtx.memo`（子目标记忆化，只存成功）；
2. **跨 obligation 会话**：`Prover.cache` / `ProofCache`（生命周期 = 一次编译或一个 `Prover`）；
3. **跨进程持久化**：`PersistentCache`（`target/.subl-proof-cache` 文件）。

## 键与失效 / Key and Invalidation

- 键只由输入决定：`task_key(ProofTask)` 依次哈希
  `PROVER_VERSION`、策略、`nat_ty`、**按原序**的事实集、目标、`$` 项、
  δ-规则、Nat 返回函数名、以及 `TypeTable` 的完整结构指纹
  （`types_fingerprint`，不再使用指针地址）。
- 兼容层（lowering）仍用字符串键 `hash(ns, key)`：
  - 命名空间 `ns` = `DefaultHasher(PROOF_CACHE_VERSION, 所有源文件 (path,text))`；
  - 义务：`kind | goal.kind`；策略：`strategy | 策略名 | 命题 | 完整可见事实集`。
- 任一端变化（源码、目标、事实集、类型表、定义、策略）→ 键变化 → 自动失效；
- 只缓存成功；失败不入缓存，避免掩盖后续改进；
- `PROOF_CACHE_VERSION` 现在引用 `prover::cache::PROVER_VERSION`
  （证明器语义版本），行为变化时由证明器维护者递增，不再手工填数字。

## 文件与开关 / File and Switches

```text
默认文件：target/.subl-proof-cache      （v2 文本格式）
  第 1 行：subl-proof-cache v2
  其后：   <16 位十六进制哈希> <0|1>
SUBL_PROOF_CACHE_DIR=<dir>              自定义目录
SUBL_NO_PROOF_CACHE=1                   禁用缓存
```

旧格式（无版本头的 `哈希 0/1` 行）仍可被读取；写入总是 v2 格式。

## 文件与开关 / File and Switches

```text
默认文件：target/.subl-proof-cache      （文本：16 位十六进制哈希 + 0/1）
SUBL_PROOF_CACHE_DIR=<dir>              自定义目录
SUBL_NO_PROOF_CACHE=1                   禁用缓存
```

## 验证 / Evidence（重构前记录的基准，重构后需复测）

`target/mini2`（set/lemmas + recur 至 myNatTrans）：

```text
冷启动（无缓存）：      ms = 9214，缓存条目 86
热启动（命中缓存）：    ms = 302
修改源文件后（失效）：  ms = 8526
再次运行（命中）：      ms = 296
SUBL_NO_PROOF_CACHE=1： ms = 8682
以上每次结果均为 set/lemmas = 0、recur = 0 错误
假命题门禁 target/sprobe：exit = 1（假命题仍被拒绝）
```

## 限制 / Limitations

- 缓存文件路径相对当前工作目录；`cargo test` 的 CWD 与 CLI 不同，缓存不共享。
- 源文件任一改动会使该次编译的整个命名空间失效（保守但安全）。
- 细粒度（只失效受影响定理及其下游）需要证明器记录 winning derivation 使用的事实子集；
  当前实现以“完整可见事实集”为键，属阶段 1。

## 为什么“改了源码还是很慢” / Why edits are still slow

缓存键包含全部源文件文本，因此：

```text
未改动：       mini2 9.2s → 302ms（命中）
改一行源码：   整个命名空间失效，全部重证（冷启动成本）
```

冷启动的另一个主要成本是**失败的证明搜索**。实测（`SUBL_PROOF_BUDGET_MS` 控制）：

```text
同一条失败语句默认预算（8s）：73077 ms（约 9 个 8s 预算域）
同一条失败语句预算 300ms：    3025 ms
```

原因：`decide` / `cases` 的递归会再次调用 `reset_proof_budget_ms(8000)`，
把绝对截止时间不断后移，一条失败语句可以消耗 4–9 个预算域。

修复：

1. 嵌套搜索只重置步数计数器（`refill_proof_steps`），**不再延长**绝对截止时间；
   `decide` 每层递归都检查截止时间。
2. 新增 `SUBL_PROOF_BUDGET_MS`（毫秒），用于开发时缩短预算：
   ```text
   SUBL_PROOF_BUDGET_MS=800 subl-frontend check <project>
   ```
3. 改证明器后必须递增 `PROOF_CACHE_VERSION`，否则旧缓存会掩盖新行为。