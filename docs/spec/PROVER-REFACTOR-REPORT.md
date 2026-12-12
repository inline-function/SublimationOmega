# 证明器重构报告（PROVER-REFACTOR 交付物）

> 执行依据：`docs/spec/PROVER-REFACTOR.md`（P0–P6 分阶段）。
> 约束：能力不降级（基准错误数不得增加）、不引入不健全捷径、工作区持续可构建。

## 阶段记录

### P0：纯函数门面

- 新增 `crates/subl-frontend/src/prover/`：
  - `mod.rs`：`Prover::new(ProverConfig)`、`Prover::prove(&self, &ProofTask) -> Outcome`；
  - `config.rs`：`ProverConfig` / `TraceFlags`（纯数据；`from_env` 为唯一环境入口）；
  - `context.rs`：`ProofCtx`（不可变输入 facts/goal/types/defs/nat_ty/nat_returning/self_term/strategy
    + 预算窗口、活跃策略槽、重写帧、fresh 计数器、统计、调用级 memo）；
  - `outcome.rs`：`Outcome { status, certificate, engine_traces, stats, failure }`；
  - `cache.rs`：三层缓存、输入指纹、`PROVER_VERSION`、v2 持久格式；
  - `fact_index.rs`：谓词头索引。
- 旧 API 保留为薄包装：`prove_with_types`、`prove_with_strategy`、`prove`、
  `instantiate_prove(_budgeted)`、`custom_goal_prove`、`point_exists_prove`、
  `point_rel_prove`、`cases_prove`、`induct_prove`、`decide_with_definitions`、
  `simp_prove_with_facts` 等均委托到 `*_ctx` 实现，签名不变。
- 验证：`cargo build -p subl-frontend` 通过；`cargo test -p subl-frontend --lib` 64/64 通过。

### P1：消除全局状态

删除的全局状态（`prove.rs` / `prove2.rs` / `prove2/engines.rs` 路径）：

- `prove2.rs` 的 `thread_local!` 块（`DEFS`、`PROTECTED_TERMS`、`EXPLODING`（无读写点，
  直接删除）、`REWRITE_STEP/SIZE_LIMIT`、`ACTIVE_STRATEGY`、`PROOF_CACHE` 及统计、
  `LAST_FAILURE`、`PROOF_STEPS`、`PROOF_DEADLINE`）、`ARITH_NAT_TY`、
  `FACT_INSTANCE_DEPTH`、内联 `TRAILING_ACTIVE`；
- `QUANTIFIER_FRESH: AtomicU32`（改为 `ProofCtx.fresh_quantifiers`）；
- `prove.rs` 的 `NORMALIZE_DEPTH` / `REWRITE_DEPTH`（改为显式 `depth: usize` 参数，
  上限 64 不变，公开签名不变）。

替代方式：

- 约 85 个传递函数改为首参 `ctx: &ProofCtx<'_>`；预算统一经
  `ctx.budget_expired()` / `refill_budget()` / `reset_budget()`（窗口语义与旧
  `proof_budget_expired`/`refill_proof_steps`/`reset_proof_budget_ms` 一致：
  截止时间不随回填延长）。
- `current_strategy()` → `ctx.current_strategy()`（内部可变槽，`with_strategy` 作用域不变）。
- 兼容层：lowering 仍通过 `register_def`/`clear_defs`/`reset_proof_budget`/
  `clear_proof_cache` 及 `config::register_nat_returning` 喂入会话输入；这些入口
  只更新 `Session`（`OnceLock<Mutex<...>>`，Sync），次调用在 `compat_ctx` 一次性快照：
  δ-规则、Nat 返回名（与 `config` 注册表取并集快照）、共享预算窗口、共享 memo。
  - 注意：历史上 `DEFS`/`NAT_RETURNING` 是 `thread_local!`，而 lowering 在专用
    子线程运行、证明在同一子线程执行，故注册与读取同线程；改为进程级 `Mutex`
    快照后跨线程同样可见，行为是超集（旧代码在主线程调用时本就读不到）。
- 验收：`grep -rn 'thread_local|AtomicU32' prove.rs prove2.rs prove2/engines.rs prover/`
  无命中（仅注释提及）；`cargo test -p subl-frontend --lib` 64/64。

### P2：内存缓存（层 1/2）

- 层 1：单次证明内 memo（`ctx.memo`，+ 会话共享 memo 供兼容包装）；
  子句去重保持有序结构（引擎原有 `BTreeSet seen`）。
- 层 2：`Prover.cache: ProofCache`（`RefCell`），键 = `task_key`（见 P3）。
- 只缓存 `Proved`：调度器与 `ProofCache` 均拒绝写入失败（`cache_never_changes_result`
  语义由测试锁定）。
- 新增测试 `tests/prover_purity.rs`（3 例）：
  - `prove_is_repeatable_and_cache_cannot_change_the_result`：同任务两次调用结果一致、
    第二次命中缓存；全新 `Prover`（无缓存）同结果。
  - `failing_goals_are_never_cached`：失败不入缓存、第二次仍为 miss。
  - `cache_key_covers_every_input_dimension`：逐一改变事实/目标/defs/nat_returning/
    nat_ty/策略/类型表，键必变化；同输入键确定。

### P3：持久缓存迁入证明器（层 3）

- 实现迁入 `prover/cache.rs::PersistentCache`：
  - 文件格式 v2：首行 `subl-proof-cache v2`，其后 `<hash:016x> <0|1>`；旧格式行仍可读。
  - 键组合方式与历史 `lower::proof_cache_hash` 完全一致（`DefaultHasher(ns, key)`），
    历史文件条目继续有效；写入总是 v2。
  - 命名空间由调用方提供；`PROOF_CACHE_VERSION` 改为引用
    `prover::cache::PROVER_VERSION`（当前 1），行为变化时递增即失效。
  - 开关兼容：`SUBL_NO_PROOF_CACHE` / `SUBL_PROOF_CACHE_DIR`。
- `lower.rs` 的 `proof_cache_lookup/insert/flush` 改为 3 行转发垫片（签名不变，
  调用点未动）；删除清单见文末。
- 键覆盖：`task_key` 哈希 `PROVER_VERSION`、策略、`nat_ty`、原序事实集、目标、
  `$` 项、δ-规则、Nat 返回名、`types_fingerprint`（完整结构指纹，替代旧指针地址
  `*const TypeTable as usize`）。

### P4：事实索引

- `FactIndex` 按**结论谓词头**分桶（`Atom(name)`、`Rel(op)`、`Custom/Companion(name, arity)`、
  `TypeOf`、以及 `f(...) = True` 的函数头）；无头事实进 fallback 桶恒扫描。
- 接入点：`fact_instance_prove_inner` 的事实扫描——仅当传入的事实切片与任务切片
  同源（指针+长度相等）时用索引候选，否则全量扫描。候选集 = 同头桶 ∪ fallback，
  桶内保持原序；无头目标返回全部位置。结果与全量扫描一致（测试全过）。
- `ENABLE_TRAILING_FORALL` 保持关闭（未满足 §5.2 的硬截止前置条件）。

### P5：克隆/归一化削减

- `select_relevant_facts` 改为 `select_relevant_indices`（返回下标），调度器借用
  切片生成子句，`all_facts` 不再整集克隆（改为借用；选中子集仍克隆一次以持有生命周期）。
- `prove.rs` 归一化/重写保持深度上限语义不变（行为等价改造，无结果变化）。

### P6：遗留开关与文档

- 删除 `SUBL_UNSOUND_INST_FALLBACK` 两处分支：
  - `inst_prove` 中「任选实例即放行目标」的不健全回退整体删除；
  - `match_fact_instantiation_impl` 的 extensionality 守卫改为无条件（健全侧）。
- `SUBL_FACT_APPLY_V2` 直读删除：改由 `ProverConfig::fact_apply_v2`
  （`from_env` 时读取该变量，默认关闭；旧路径行为不变）。
- 更新 `docs/spec/CACHE.md`（三层结构、新键与版本机制、v2 文件格式）、
  `docs/spec/PROVER.md`（架构一节）。本文档即阶段报告。

## 基准对比（release 二进制，`SUBL_NO_PROOF_CACHE=1`）

基线二进制 `/tmp/subl-base.exe` 为重构前同一工作树的构建。`target/mini2` 冷启动
本身极慢（基线进程 1042s CPU 仍未产出），故以小工程 A/B 为准，mini2 只记录
在跑状态，不作门禁：

| 工程 | 基线 exit/错误 | 重构后 exit/错误 |
|---|---|---|
| `tests/soundness/soundness-false-eq/main.subl` | 1 / 4 | 1 / 4 ✅（健全性门禁仍拒绝） |
| `examples/proofs/nat-induction/main.subl` | 0 / 0（~92ms） | 0 / 0（~77ms） |
| `target/reflect2` | 0 / 0 | 0 / 0 |
| `target/real1` | 0 / 0 | 0 / 0 |
| `target/filter10` | 0 / 0 | **0 / 0**（parser 联合声明修复后，见下「遗留问题 1」） |

测试全集（重构后）：

- `cargo test -p subl-frontend --lib`：64/64 通过。
- 集成：`prover_purity` 3/3、`engine_chain` 1/1、`equality_demodulation` 1/1、
  `equality_demodulation_modes` 1/1、`proof_bridge` 14/14、`obligation_cache` 1/1、
  `trailing_lambda` 2/2、`pprint` 2/2、`lexer` 4/4、`parser_recovery` 2/2、
  `type_diagnostic_notes` 1/1 全部通过。
- `p123_features`：22 通过 / 2 失败（残留 2 例与基线逐字一致，见遗留问题 2）。

## 给主代理的 lower.rs 调用点替换清单（会话/缓存）

`proof_cache_*` 的定义与全部使用点（行号以重构后文件为准，主代理迁移时核对）：

- 定义（垫片，可在迁移后删除）：
  - `crates/subl-frontend/src/lower.rs` 顶部 `PROOF_CACHE_VERSION` 常量与
    `proof_cache_lookup / proof_cache_insert / proof_cache_flush` 三个转发函数。
- 使用点（4 处，替换为 `Prover` 门面或 `PersistentCache` 直达调用后即可删垫片）：
  - `check_obligation` 内持久缓存查/写各 1 处（约 `lower.rs:3079/3116`）；
  - 策略语句块内 `proof_cache_lookup(... strategy_cache_key)` 与
    `proof_cache_insert(... strategy_cache_key, true)`（约 `lower.rs:10561/10849`）；
  - `proof_cache_flush()` 的收尾调用 1 处（约 `lower.rs:2742`）；
  - 命名空间构造：`lower.rs:787-796`（`PROOF_CACHE_VERSION.hash + 源文件文本`），
    迁移时改为 `prover::cache::namespace(source_fingerprint)`。
- 会话钩子（lowering 现仍在用，迁移时替换为 `Prover` 构造参数）：
  - `crate::prove2::clear_proof_cache()`（`lower.rs:782` 一带）；
  - `crate::config::clear_nat_returning()` / `register_nat_returning(key)`；
  - `crate::prove2::clear_defs()` / `register_def(...)`；
  - `crate::prove2::reset_proof_budget()`（`verify_goal` 与策略块各 1 处）
    —— 门面化后由每次 `Prover::prove` 自行开预算窗，可删。
- 非目标（证明器内部，未动）：`verify_goal*`、`desugar_angle_custom` 等 lower 逻辑。

## 遗留问题

1. **`target/filter10` 错误数回升：已定位并修复（parser，非证明器）**。
   最小复现：`struct NC(h: Nat, t: N2); type N2 = NN | NC; fun g(c): N2 = NC(c, NN)`。
   根因：单表达式迁移把 `parse_type` 拆成「atom + `|` 合并」，而
   `parse_union` 仍调用 `parse_type()` 读成员——首个 `parse_type()` 已把
   `NN | NC` 整体吞成内联 `TypeKindAst::Union`，声明被误判为别名、
   `types.unions` 为空、字段类型解析回退为 `Prim::Null`（探针证实
   `structs_len=2, unions_len=0, field t = Null`）。修复：
   `parse_union` 改用 `parse_type_atom` 读成员/目标（`parser.rs`），
   `target/filter10` 恢复 exit=0 / 0 错误。决定性 A/B：重构前证明器备份 +
   当前 lower + 旧 parser 同样失败，排除证明器重构。

2. **`lemmas.subl` 的 `#apply` 差异：已修复（258 → 254，与基线一致）**。
   探针确认基线 `#apply` 还做一步蕴含应用与析取引入，而当前分支只做
   alpha 相等。修复：在 `prove2` 新增 `prove_by_explicit_application`，
   依次尝试 ①alpha/shape 相等（角度 `p<a,b>` 与显式 `p(a,b)=True` 互认）、
   ②析取引入（目标为析取且某侧是可见事实）、
   ③modus ponens（剥离 ∀ 后拆分前件，结论与目标合一，前件逐一由可见事实闭合）、
   ④等式替换（用可见 `a = b` 改写另一事实后与目标比较）；
   始终不调用通用搜索证明器。`lower.rs` 的 `#apply` 分支改为调用它。
   `zfc+common+lemmas` 三文件 379 错误（与基线一致）。

3. **`p123_features` 残留 2 例（与基线逐字一致，非本次引入）**：
   `cross_module_axioms_use_the_same_qualified_terms`、
   `theorem_premises_include_nullary_function_types`，在基线二进制上
   诊断完全相同（`E-UNBOUND-NAME` + `E-THEOREM-NOT-FOUND`）。
   其余 22 例通过（修复前 7 例失败，其中 5 例由本次 parser 修复关联消除；
   peano 探针另需 `#induction` 的 ADT 回退：`induct_prove_ctx` 末尾新增
   结构归纳回退，无 `∀@P` schema 时走 `induction_prove`）。

4. **`target/mini2` 冷/热耗时**：全工程冷启动在基线与重构版上同为
   1500s 窗口超时（exit=124，输出为空）；`SUBL_PROOF_BUDGET_MS=2000`
   时双侧 300s 仍超时。进度探针确认卡在 `pairElimMem` 等函数的 `#inst`
   搜索，单步即达 7s 且无总量界——是该工程本身不可完成全量检查，不是回归。
   逐文件：`common/omega/zfc/recur` 两侧 exit/错误数持平（`recur` 双侧
   超时无输出）。热缓存冒烟（`target/filter10`）：冷写 510ms → 热 188ms，
   冷热输出一致。§4.5 的 mini2 数值门禁（冷 ≤9.2s / 热 ≤302ms）因该工程
   当前版本不可完成全量检查而无法复测，留待其搜索问题修复后执行。

5. **golden 全量对比（11 工程 + sprobe）**：`real1/filter8/filter9/filter10/
   inok/inprobe/comp1/opprobe2/ang1/lib2/reflect2` 双侧均为 exit=0 / 0 错误，
   耗时重构版普遍更短（real1 1167→565ms、lib2 953→545ms、filter10 441→309ms）。
   `sprobe` 加长超时后双侧均为 exit=1 / 6 错误（假命题均被拒绝）。
   不存在错误数增加。

4. `ProofCtx::shared` 使用 `unsafe` 借用 `Arc` 快照（生命周期由 `leak_guard`
   持有），仅用于兼容层；纯门面路径（`ProofTask` 借用）不走此路。
5. `Budget` 改为 `Mutex` 内核以满足 `Arc<Budget>` 的 `Sync`；单线程语义不变。
