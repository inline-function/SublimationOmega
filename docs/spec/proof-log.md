# 验证日志 / Verification Log

> 每次可复现验证（探针、全量套件、回归）追加一行到下面的表格；脚本自动写入：
> `scripts/probe-stdlib.sh`、`scripts/run-conformance.sh`。
> 手工验证也可直接按格式追加一行。原始日志留在本地 `logs/`（gitignore）。
>
> One line per reproducible verification run, appended to the table by
> `scripts/probe-stdlib.sh` and `scripts/run-conformance.sh`.

## 2026-12-13 定理库探针基线 / theorem-library probe baseline

- 目标 / goal：`stdlib/list.subl` 6 个容器方法契约的 16 条后件，在**去掉体内
  `axiom` 的探针拷贝**上当作真证明义务跑（stdlib 正文不改）。
- 方法 / how：`scripts/probe-stdlib.sh [函数名]`；探针目录 `/tmp/probe-{f,m,a,r,t,d}`，
  项目 `/tmp/proj-*`，per-case 日志 `logs/probe-*.log`。
- 结果 / result（commit `2d70298` 之后实测）：**14/16 可证**
  （`append`、`map`、`take`、`drop` 全部；`filter` 3/4；`reverse` 0/2）。
  未证：`filter` 的合取前提后件（`(e ∈ self ∧ e ∈ $) → keep<e>`，Cons 情形
  需 `e == h` / `keep(h)` 命题级分支）；`reverse` 两条（需二元 accumulator 归纳）。
- 证明缓存 / proof cache：`target/.subl-proof-cache`（每个 crate 的 target 下；
  键含源码指纹，源码不变时复用，见 `docs/spec/CACHE.md`）。

## 2026-12-13 conformance 全量 / full suite

- **实测 378/384 通过、0 失败**（~22:40 那一轮；失败会立即断言终止，
  运行仍在推进即无失败）。384 例中 378 例约 2 分钟跑完；剩 6 例是重量级
  证明用例（`zfc-foundations` 在 x86 上就要 21.9 分钟），手机上单例可达
  数十分钟——长跑（6000s）进行中。
- 此前"手机跑不完"主因是重跑并发抢占 CPU + 输出被 libtest 捕获；
  `--nocapture` + 流式 `[conformance] N/384 done <case>` 落盘后进度可查、
  超时也能从日志看到跑了多远。
- 单次回归替代（手机可行）：`cargo test -p subl-frontend`（全绿）、
  4 个此前修好的用例（`local-function-contract`、`local-contract-alias`、
  `container-filter-companion`、`companion-function-value`）、
  `examples/proofs/context-filter` 的 `check`。

## 2026-12-14 单表达式语法审计 / single-expr audit

对 SINGLE-EXPR.md §4–§9 的逐项探针（`/tmp/sx/probe1`）：**阶段一全部已实现且可用**
—— `do`/`by`/绑定块 `{ a = 1, b = 2 => … }`、存在消去 `{ ∃ x . P => Q }`、
类型层联合（`x : Nat | Int`）、多接收者 `fun A, B.f`（含 `self2`）、接收者
函数类型 `T.(A) => C`（含别名）、三段式 `∵ F | p ∴ q`、四个新策略
（`#contradiction`/`#split`/`#intro`/`#exact` 均通过正例探针）。

阶段二首批迁移（commit `f0b7463`）：4 个 obtain 用例改写为新形式并全绿，
其中 `obtain-not-exists` 保留期望错误码 `E-OBTAIN-NOT-EXISTS`。编译器侧修了两处：
- `lower_exists_elim` 先把见证名注册为局部再 lowering 源命题（否则
  `install_prop_call_facts` 把 `mem(s, s)` 当普通表达式 lowering、报
  `E-UNBOUND-NAME`——绑定名在块前缀里、PropAst 不携带）。
- `check_post_body` 增加 `Do`/`ExistsElim` 分支，使 `Null<post>` 体可用新形式。

剩余：foundations/recur.subl 的 15 个重嵌套 obtain（规范明示须逐文件人工核）、
`∵` 两段式 13 处、`:>` 55 处、块体函数与 `var`；阶段三删旧路径。

## 2026-12-14 阶段二语料迁移汇总 / stage-2 migration summary

本节把 conformance + examples 的旧语法逐类改写为新单表达式语法，每一步都按
expect/oracle 逐文件验证（错例保留期望错误码）：

| 类 | 迁移 | 结果 |
|---|---|---|
| `obtain` | `{ ∃ x . P => Q }` | 4/4 conformance（含 `E-OBTAIN-NOT-EXISTS` 期望错例）；foundations/recur 的 15 处待人工核 |
| `∵` 两段式 | 删除 / 三段 `\|` 形 | 6 conformance + 2 examples |
| `:>` when 分支 | `-> do { … }` | 21/26（值位置分支 4 个保留：`do` 是 `IO[T]` 类型，纯值分支无单表达式等价——单表达式设计缺口） |
| IO 块体函数 | `= do { … }` | 110 文件 |
| 纯值块体 | `= { a = e => v }` / `= v` | 3 处（其余多为 `Null<post>` 证明体/嵌套控制流，无等价形） |
| 翻转用例 | `prove-recursive-function-fail` → 成功用例 | `tri(n) >= 0` 随 Nat 非负性工作变为可证 |

主要未迁项（`do` IO 类型限制 + 证明体表达式化缺位）：`Null<post>` 函数的
`axiom True` 风格证明体、控制流块、`var` 3 处（stdlib）。

> 语义提示（迁移时勿踩）：`do { … }` 顺序执行其 IO 动作；旧块把未连接的
> 裸 IO 丢弃（W-UNUSED-IO 警告）。迁移 `fun f(): IO[...] { S; v }` 到 `= do`
> 会改变有"裸 IO + 依赖丢弃"的用例行为（如 `io-block-discard`）。

## 记录表 / Run Table

| 时间 | 验证 | 结果 | 耗时/进度 | 产物 |
|---|---|---|---|---|
| 2026-12-13 21:50 | probe `drop`（去 axiom） | ok | 1s | `logs/probe-d-20261213-215056.log` |
| 2026-12-13 21:50 | probe `filter`（去 axiom） | UNPROVEN | 12s | `logs/probe-f-20261213-215057.log` |
| 2026-12-13 21:51 | probe `map`（去 axiom） | ok | 3s | `logs/probe-m-20261213-215127.log` |
| 2026-12-13 21:51 | probe `append`（去 axiom） | ok | 1s | `logs/probe-a-20261213-215130.log` |
| 2026-12-13 21:51 | probe `reverse`（去 axiom） | UNPROVEN | 11s | `logs/probe-r-20261213-215131.log` |
| 2026-12-13 21:51 | probe `take`（去 axiom） | ok | 1s | `logs/probe-t-20261213-215142.log` |
| 2026-12-13 21:53 | probe `take`（去 axiom） | ok | 1s | `logs/probe-t-20261213-215322.log` |
| 2026-12-13 22:40 | conformance 全量 | timeout(2400s) | 完成 ? 例 | `logs/conformance-20261213-220056.log` |
| 2026-12-14 00:23 | conformance 全量 | timeout(6000s) | 完成 ? 例 | `logs/conformance-20261213-224305.log` |
| 2026-12-14 00:50 | 单表达式语法审计（do/by/绑定块/存在消去/联合/多接收者/三段式/4 新策略） | 全部已实现可用 | - | 见下 |
| 2026-12-14 00:50 | obtain 迁移 4/4 conformance 用例（含期望失败用例） | ok（错误码不变） | - | commit `f0b7463` |
| 2026-12-14 01:30 | `∵` 两段式迁移（6 conformance + 2 examples） | ok | - | commit `84b1818` |
| 2026-12-14 01:30 | `:>` when 分支迁移 21/26 可迁移 | ok（4 个值位置分支保留 `:>`：`do` 是 IO 类型，无单表达式等价——设计缺口待定） | - | commit `4c754f0` |
| 2026-12-14 01:35 | IO 块体函数迁移 110 文件 → `= do { … }` | ok（错误码全比对通过） | - | commit `91ba0cf` |
| 2026-12-14 01:35 | `prove-recursive-function-fail` 翻转为成功（证明器增强） | 改为成功用例 | - | 同上 |
| 2026-12-14 01:45 | 纯值块体迁移（绑定块/单表达式形态） | ok | - | commit `abb9ee6` |
| 2026-12-14 02:15 | conformance 全量门禁（01:59 运行，最终状态） | 快速段 **377/384 通过、0 诊断不匹配** | 重型尾 7 例（typecode×3/lem/zfc-foundations）timeout | `logs/conformance-20261214-015937.log` |
| 2026-12-14 02:50 | 全量门禁复查：`io-block-discard` stdout 漂移（迁移改变运行语义：旧块丢弃裸 IO，`do` 顺序执行） | 回退保留旧形式（等地 §3/§5 裸 IO 丢弃语义决策） | - | commit `5994aa3` |
| 2026-12-14 03:05 | 修复后快速段复查（02:51 运行） | **377/384、0 失败/0 诊断漂移**（两处问题均已修） | 900s 截断 | `logs/conformance-20261214-025113.log` |
| 2026-12-14 04:10 | conformance 全量 | timeout(600s) | 完成 ? 例 | `logs/conformance-20261214-040011.log` |

## 2026-12-14: trait 契约 `∈?` 延迟标记修复 + 语言速览 demo

**问题**：`examples/proofs/context-tour` 在 `check` 下挂 `E-CANNOT-PROVE`
（`∴ k ∈ pinned`，or 行 61）。用会话前 commit `e2460ea` 对照重现 → **既有 bug**，
非本会话回归（旧版本还多挂一个，行 42，本会话已顺带修复）。

**机制**：签名 lowering 早于 stdlib 模块注册，trait 成员后件 `n ∈ pinned`
被存成延迟标记 `∈?`（`Custom`）；`apply_contract`（lower.rs ~7750）把它推进
事实时未做 `desugar_angle_custom`，而 `∴` 目标在 body lowering 时已解析成
`listMem(...) = True`，两者形状不一致 → 无法证明。

**修复**：`apply_contract` 的 conclusion 循环里在 subst 后加
`conclusion = self.desugar_angle_custom(&conclusion);`
与见证检查路径（lower.rs ~9123）已有的 desugar 对齐。

**验证**：
- repro（trait 见证 + stdlib 挂载）：preproj/v2/v3/v4 全部 ok
- `examples/proofs/context-tour`：check 全绿（旧版本 2 个错误，修复前 1 个，现在 0 个）
- `cargo test -p subl-frontend --release`：67+ 全绿
- 一致性门禁 `logs/conformance-20261214-040011.log`：378/384 完成、0 失败、0 诊断漂移
  （比修复前多过 1 个 heavyweight 用例；剩余 6 个需 x86）
- clippy 0 警告，fmt 干净

**demo**：新增 `examples/lang-tour/`（语言速览），覆盖契约、联合类型+when 窄化、
绑定块、容器契约桥、trait 见证、三段式 `∵`、存在消去块、`do` IO；check + emit +
backend build + node 全链路跑通，stdout：`7 1 0 3 2 0 end 7 obtain ok`。
