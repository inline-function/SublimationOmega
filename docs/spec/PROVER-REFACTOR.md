# 证明器重构执行文档（Prover Refactor）

> 状态：**待执行**（2026-12-12）
> 执行者：subagent（证明器重构）
> 监督者：主代理（负责编译器本体，见 `SINGLE-EXPR.md`，与本文互不阻塞）
> 本文优先级：高于 `PROVER.md` 的历史描述，低于 `SINGLE-EXPR.md` 已拍板条目。

---

## 0. 目标与硬约束

### 0.1 目标

1. **独立性**：证明器成为一个纯函数式的独立组件——输入（事实集、目标、类型表、
   定义环境、预算、策略），输出（是否证明、Farkas 证书、失败信息、统计）。
   不读写任何跨调用残留的全局状态。
2. **缓存机制**：在纯函数接口之上加多层缓存（单次证明内的子目标缓存、
   跨 obligation 的会话缓存、跨进程的持久缓存），键只由输入决定。
3. **算法优化**：降低搜索与匹配开销，**不得降低可证明的命题集合**。
   凡是"优化"后原本能过的目标变为失败，一律视为回归。

### 0.2 硬约束（违反即不合并）

- **能力不降级**：基准工程（§6）的错误数不得增加；`tests/soundness` 门禁必须继续拒绝假命题。
- **健全性**：不得重新引入 `SUBL_UNSOUND_INST_FALLBACK` 之类的不健全路径；
  删除该环境变量分支（见 §4.6）。任何捷径必须在失败时回退到完整搜索，而不是返回 true。
- **无全局可变状态**：删除证明器路径上的 `thread_local!` 可变状态与 `static AtomicU32`
  （清单见 §3.1），改为显式上下文对象。
- **确定性**：相同输入必须产生相同输出与相同统计；不得依赖 `HashSet` 迭代顺序。
- **接口冻结面**：`crates/subl-ir` 不改；`lower.rs` 对证明器的调用通过一个门面
  （§5.2），门面之外的调用点由主代理在编译器本体分支里迁移。

### 0.3 分工边界

| 谁 | 范围 |
|---|---|
| subagent | `crates/subl-frontend/src/prove.rs`、`prove2.rs`、`prove2/engines.rs`、`config.rs` 的证明器部分、证明器相关测试；新增 `crates/subl-frontend/src/prover/` |
| 主代理 | `parser.rs`、`lower.rs`（非证明器部分）、`subl-ir`、LSP、语法迁移 |

subagent 不改 parser/lower 的语法逻辑；需要调用点配合时，在 PR 描述里列出
`lower.rs` 需要替换的调用点清单，由主代理执行。

---

## 1. 现状审查结论（证据）

### 1.1 规模

```text
prove.rs          5,164 行   v1 核心：归一化、DNF、线性算术/Farkas、ring/simp、归纳
prove2.rs         9,928 行   v2/v3：调度器、δ-规则、事实实例化、策略分派、缓存
prove2/engines.rs 1,633 行   三引擎：resolution / forward / backward
合计             16,725 行
```

### 1.2 耦合问题

1. **全局可变状态**（prove2.rs:61-74, 244-247, 2967-2971, 5696, 8296）：
   `PROTECTED_TERMS`、`DEFS`、`EXPLODING`、`REWRITE_STEP_LIMIT`、`REWRITE_SIZE_LIMIT`、
   `ACTIVE_STRATEGY`、`PROOF_CACHE`、`PROOF_CACHE_HITS/MISSES`、`LAST_FAILURE`、
   `PROOF_STEPS`、`PROOF_DEADLINE`、`ARITH_NAT_TY`、`FACT_INSTANCE_DEPTH`、
   `TRAILING_ACTIVE`，以及 `QUANTIFIER_FRESH: AtomicU32`。
   `prove.rs` 另有 `NORMALIZE_DEPTH` / `REWRITE_DEPTH` 两个递归深度计数器。
   这些状态让证明器不可重入、不可并行、不可测试隔离。
2. **配置耦合**：`proof_budget_expired()` 直接读 `crate::config`；
   `prove.rs` 读 `crate::config::is_nat_returning`。证明器行为依赖进程级环境。
3. **缓存不纯**：现有持久缓存（`lower.rs` 的 `PROOF_CACHE` + `target/.subl-proof-cache`）
   以「全部源码文本」为命名空间、以 `format!("{key:?}")` 的调试字符串为键，
   并住在 lowering 里而不是证明器里；`PROOF_CACHE_VERSION` 需要手工递增
   （当前 13）才能失效。
4. **接口面过宽**：`prove2` 公开 20 个 `pub fn`，`prove` 公开 18 个，
   调用方（lower.rs）直接触达内部细节（`augment_goal_with_forall`、`rewrite_prop_occurrence`、
   预算重置等）。没有单一入口。
5. **热点**：事实匹配是全表线性扫描（`facts.iter()` 在 prove2 中 32 处，
   prove.rs 中 12 处），没有按谓词头/形状的索引；`Prop` 深度克隆 400+ 处；
   `match_fact_instantiation` 对每个目标尝试所有 ∀ 事实。
6. **历史遗留开关**：`SUBL_FACT_APPLY_V2`（实验匹配器）、
   `ENABLE_TRAILING_FORALL = false`（拖慢约 5×）、`SUBL_UNSOUND_INST_FALLBACK`（不健全）。

### 1.3 测试现状

- 单元测试：`prove.rs` 19 个、`prove2.rs` 30 个。
- 集成测试：`engine_chain.rs`、`equality_demodulation*.rs`、`proof_bridge.rs`（14 个）等。
- conformance 378 例（跨前后端，需 node）。
- 基准工程：`target/mini2`、`sprobe`、`reflect2`、`filter10`、`real1`、`iotest`、`div1/div2`
  与 `tools/golden.ps1`。

---

## 2. 目标架构

```
crates/subl-frontend/src/prover/
    mod.rs        门面：Prover::new(Config) -> Prover；prove(&self, task) -> Outcome
    config.rs     纯数据配置（预算、开关、profile），无环境变量读取
    context.rs    ProofContext：不可变输入（facts、types、defs、nat_ty、self_term）
    outcome.rs    Outcome { status, certificate, engine traces, stats, failure }
    cache.rs      ProofCache（内存，键=输入指纹）+ PersistentCache（磁盘，版本化）
    normalize.rs  项/命题归一化（从 prove.rs 迁出，深度计数器改为参数）
    arith.rs      线性算术 + Farkas 证书（从 prove.rs 迁出）
    engine/
        mod.rs    Engine trait / 共享的 Clause、合一、子句化
        forward.rs backward.rs resolution.rs   （从 engines.rs 迁出）
    strategy.rs   策略分派（纯 match，从 lower 的 Strategy 分支迁入证明器侧）
    scheduler.rs  Auto 调度：理论快路径 → forward → backward → resolution
```

不要求一次搬完全部 16k 行；分阶段（§7），每阶段保持编译与测试通过。

---

## 3. 纯函数化

### 3.1 消除全局状态

| 状态 | 现位置 | 替代 |
|---|---|---|
| `PROOF_STEPS` / `PROOF_DEADLINE` | prove2.rs:73-74 | `Budget { deadline, steps_left }` 作为 `&mut` 参数或 `RefCell` 放 `Prover` 实例内 |
| `DEFS`（δ-规则） | prove2.rs:64 | `ProofContext.defs: &BTreeMap<String, DefRule>` |
| `PROTECTED_TERMS` | prove2.rs:62 | `Rewriter` 结构体字段 |
| `REWRITE_STEP/SIZE_LIMIT` | prove2.rs:66-67 | `Rewriter` 字段 |
| `ACTIVE_STRATEGY` | prove2.rs:68 | `ProofTask.strategy` 参数 |
| `PROOF_CACHE` + 统计 | prove2.rs:69-71 | `Prover.cache: ProofCache`（可注入） |
| `LAST_FAILURE` | prove2.rs:72 | `Outcome.failure` 返回值 |
| `ARITH_NAT_TY` | prove2.rs:247 | `ProofContext.nat_ty` |
| `FACT_INSTANCE_DEPTH` | prove2.rs:2971 | 递归参数 |
| `TRAILING_ACTIVE` | prove2.rs:8297 | 递归参数 / 配置 |
| `QUANTIFIER_FRESH` | prove2.rs:5696 | `&mut u32` 计数器（引擎已有此模式） |
| `NORMALIZE_DEPTH` / `REWRITE_DEPTH` | prove.rs:11-12 | 递归参数（`DepthGuard` 改显式 depth） |
| `NAT_RETURNING` | config.rs:49 | `ProofContext.nat_returning: &BTreeSet<String>` |

验收：`rg 'thread_local!|AtomicU32|static .*Mutex' crates/subl-frontend/src/prove*.rs crates/subl-frontend/src/prover/` 在证明器路径上无匹配（测试辅助除外）。

### 3.2 纯函数接口

```rust
/// 一次证明的完整输入。所有字段都不变。
pub struct ProofTask<'a> {
    pub facts: &'a [Prop],
    pub goal: &'a Prop,
    pub types: Option<&'a TypeTable>,
    pub defs: &'a BTreeMap<String, DefRule>,
    pub nat_ty: TypeId,
    pub nat_returning: &'a BTreeSet<String>,
    pub self_term: Option<&'a Term>,
    pub strategy: Strategy,
}

/// 一次证明的完整输出。
pub struct Outcome {
    pub status: Status,                    // Proved | Exhausted | BudgetExceeded
    pub certificate: Option<FarkasCertificate>,
    pub engine_traces: Vec<EngineTrace>,    // 每个引擎的 EngineReport
    pub stats: ProofStats,                 // steps, inferences, cache hits/misses, elapsed
    pub failure: Option<FailureInfo>,
}

impl Prover {
    pub fn new(config: ProverConfig) -> Self;
    pub fn prove(&self, task: &ProofTask<'_>) -> Outcome;     // 纯：不修改 self
}
```

约束：
- `prove` 不修改 `self`；缓存是 `&self` 上的内部可变性（`RefCell`/`Mutex`），
  但**缓存内容不得影响结果**（缓存只是记忆化，删掉缓存结果不变）。
- 不读环境变量：`ProverConfig` 由调用方（lower / CLI / 测试）构造。
  `SUBL_*` 解析移到 `config.rs` 的构造辅助函数，证明器本体不直接读。
- 无 `&mut TypeTable`：类型表只读传入。
- 证书收集改为返回值（`Outcome.certificate`），不再传 `&mut Vec<FarkasCertificate>`。
  （这需要 lower.rs 调用点配合，由主代理执行。）

### 3.3 门面与兼容层

迁移期保留旧函数名作为薄包装：`prove_with_types(...)` → 构造默认 `ProverConfig` 与
`ProofTask` → `Prover::new(...).prove(...)` → 取 `status`。这样 lower.rs 可以逐步迁移，
且旧测试不需要一次改完。薄包装**不得**持有独立全局状态。

---

## 4. 缓存机制

三层，键都必须只由输入决定（确定性哈希，建议 `blake3` 或 `DefaultHasher` 的稳定封装）。

### 4.1 层 1：单次证明内

- **子目标记忆化**：`(goal 指纹, 归一化事实集指纹)` → `Outcome`，作用域仅一次 `prove` 调用。
  键含预算剩余？不：预算只影响能否找到证明，不影响是否可证；缓存命中时仍需检查预算是否耗尽以保持行为可预测。建议：只缓存 `Proved`，不缓存 `Exhausted`（避免掩盖后来的发现）。
- **子句去重**：引擎的 `seen` 集合改为有序结构（已部分存在）。
- **事实索引**：`FactIndex`：按谓词头（`Atom(name)`、`Rel(op)`、`Custom(name)`、
  `Companion(name)`、`TypeOf` 的项头）分桶，匹配时只扫同头桶 + 无头事实。
  这是算法优化的核心（§5）。

### 4.2 层 2：跨 obligation 会话缓存

- `Prover.cache: ProofCache`，生命周期 = 一次项目编译。
- 键：`(strategy, goal 指纹, 排序后的事实集指纹, types 指纹, defs 指纹, nat_ty)`。
- 事实集指纹：对每个事实的规范序列化做增量哈希，排序后合并（顺序无关）。
- 只缓存 `Proved`（失败不入缓存，与现有 CACHE.md 原则一致）。
- 提供统计：命中/未命中/条目数，`Outcome.stats` 暴露。

### 4.3 层 3：持久缓存

- 现实现迁入证明器（`cache.rs`）：文件格式升级为带版本头的二进制或文本：
  `subl-proof-cache v2` + 每行 `键哈希 结果`。
- `PROOF_CACHE_VERSION` 不再是手工常量：键包含**证明器语义版本**
  （`PROVER_VERSION`，重构者负责在行为变化时递增）与 `TypeTable` 的 schema 指纹。
- 命名空间不再用「全部源码文本」：改为 `(源文件内容哈希, 编译器版本, 配置指纹)`，
  细粒度失效留给主编译器（obligation graph 的 `invalidate_span`）。
- 开关保持 `SUBL_NO_PROOF_CACHE` / `SUBL_PROOF_CACHE_DIR` 兼容。

### 4.4 缓存正确性要求

- **缓存不得改变结果**：测试 `cache_never_changes_result`：对基准工程分别开关缓存，
  错误集合必须完全相同。
- **缓存不得改变健全性**：`tests/soundness/soundness-false-eq` 在缓存开启时仍失败（exit=1）。
- **键必须覆盖全部输入**：任何影响结果的事实、定义、类型、策略、配置变化必须改变键。
  测试：逐一修改每个输入维度，断言缓存未命中。
- 不使用指针地址作为键（现有 `types_id` 用 `*const TypeTable as usize`，§5.4 修正）。

### 4.5 性能验收

```text
target/mini2 热缓存（第二次 check）  目标 <= 现有 302ms
target/mini2 冷缓存                  目标 <= 现有 9.2s（不得更慢；优化后应更快）
单条失败语句（8s 预算域）             不得比现状多消耗预算域
```

以 `tools/golden.ps1` 对比：exit/错误数/文件归因不得变差。

### 4.6 删除项

- `SUBL_UNSOUND_INST_FALLBACK` 分支（prove2.rs:8081-8086, 8531-8533）删除。
- `SUBL_FACT_APPLY_V2` 若最终未进默认路径，迁入配置开关并默认关闭；不得保留环境变量直读。
- `ENABLE_TRAILING_FORALL` 保持关闭，直到 §5.2 的索引与硬截止就位。

---

## 5. 算法优化（能力不降级）

按收益排序；每项都必须有「优化前通过、优化后仍通过」的正例集与负例集。

### 5.1 事实索引（最高优先）

- `FactIndex` 按谓词头分桶（§4.1），`match_fact_instantiation`、
  `prove_typeof_with_facts`、`definitional_prove_depth` 等扫描点全部改走索引。
- 目标：把「每个目标 × 每条事实」降为「每个目标 × 同头事实」。
- 证据：现有 HANDOFF 记录 `subsetRefl` 单函数 7,522ms、`mini2` 约 19 分钟
  （或 SOUNDNESS.md 的 8s 快照，二者以新测量为准重测）。优化后重测并记录。

### 5.2 尾部 ∀ 匹配器

- 在索引 + 硬截止（每事实 ≤ N ms）就位后，可重新评估 `ENABLE_TRAILING_FORALL`。
- 验收：子集消去定理（`subsetTrans` 等）可证，且 `mini2` 不慢于基线。

### 5.3 分配削减

- `Prop`/`Term` 在匹配与重写路径的克隆（prove2.rs 中 400+ `.clone()`）：
  改为借用或 `Arc` 共享；热路径（归一化、匹配、子句化）优先。
- 基准：用 `SUBL_TIMING` / `--progress` 的 fn-done 时间对比。

### 5.3a 归一化与重写

- `normalize_term` / `rewrite_term` 在每次调用时重算；改为在 `ProofContext` 构造时预计算
  一次，或在 `Prover` 内按项指纹记忆化���

### 5.4 引擎

- `backward_engine` 已有谓词/arity 索引，扩展为与 `FactIndex` 共用。
- `resolution_engine` 保持短子句优先、unit/ground subsumption；补充活跃子句索引。
- 引擎 `Limits` 从硬编码常量改为 `ProverConfig` 的可调字段（保持默认值不变）。

### 5.5 不做的优化

- 不引入新的不健全捷径；
- 不改变 `Auto` 的引擎顺序（除非有基准证据且能力不降）；
- 不把 `Prop` 改成有损表示。

---

## 6. 验收基准与测试

### 6.1 必跑

```powershell
cargo fmt --all --check
cargo clippy -p subl-frontend --all-targets -- -D warnings
cargo test -p subl-frontend
cargo test -p subl-backend-js --test conformance     # 378 例，需要 node
```

### 6.2 基准工程（release 二进制）

```text
target/reflect2   target/filter10   target/real1   target/iotest
target/div1       target/sprobe（期望 exit=1）      target/div2（期望 exit=1）
target/mini2      target/mini3（如存在）
tools/golden.ps1 全量对比
```

### 6.3 新增测试

- `tests/prover_purity.rs`：同一 `ProofTask` 连续调用两次结果一致；删除缓存后结果一致。
- `tests/prover_cache.rs`：缓存键覆盖性（逐维度改动必须未命中）。
- `tests/prover_no_regression.rs`：把现有 conformance 中证明相关用例作为能力基线，
  断言优化前后错误集合相同（可用 `target/golden_before.txt` 风格快照）。
- 每个算法优化附「优化前可证」的正例。

---

## 7. 分阶段实施

| 阶段 | 内容 | 验收 |
|---|---|---|
| P0 | 纯函数门面：`ProofTask`/`Outcome`/`Prover`，旧函数改为薄包装 | 全部现有测试通过；无新增全局状态 |
| P1 | 消除全局状态（§3.1 全部） | §3.1 的 `rg` 验收 |
| P2 | 层 1/2 缓存（内存）+ 键覆盖测试 | `cache_never_changes_result` |
| P3 | 持久缓存迁入证明器（层 3） | `mini2` 热缓存 ≤ 302ms |
| P4 | 事实索引（§5.1） | `mini2` 实测变快，能力不降 |
| P5 | 克隆/归一化优化（§5.3） | 基准对比 |
| P6 | 删除遗留开关、更新 `CACHE.md`/`PROVER.md` | 文档与实现一致 |

每阶段独立提交，提交信息引用本文阶段号（如 `prover refactor P1: remove thread-local state`）。
每阶段结束必须贴出 §6.1 的命令输出摘要与基准数字。

---

## 8. 交付物

1. `crates/subl-frontend/src/prover/` 新结构（可分阶段迁移，不必一次清空旧文件）。
2. 纯函数接口 + 三层缓存 + 索引化匹配。
3. 新增测试（§6.3）。
4. 更新后的 `docs/spec/CACHE.md`（新的键与版本机制）与 `docs/spec/PROVER.md`。
5. 一份 `docs/spec/PROVER-REFACTOR-REPORT.md`：每阶段的基准数字、能力对比
   （错误集合 diff）、遗留问题。
6. 给主代理的 `lower.rs` 调用点替换清单（§0.3）。

---

## 9. 风险与回退

- 16.7k 行证明器一次重构风险高：按阶段小步提交，任阶段失败可停在该阶段前的最后绿点。
- 缓存正确性风险：严格「只缓存成功」「键覆盖全部输入」「缓存不得改变结果」三条测试先行。
- 能力回归风险：以 conformance + 基准工程 + 健全性门禁三线并行判定，任一失败即回退该阶段。
- 与编译器本体并行：`prove*.rs` 由 subagent 独占；`lower.rs` 由主代理独占；
  需要交叉的调用点通过 §0.3 的清单交换，避免同一文件双写。
