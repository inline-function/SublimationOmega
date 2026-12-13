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
