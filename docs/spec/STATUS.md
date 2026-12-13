# 定理库现状 / Library status

本轮收尾快照。只列**可复现的验证结果**，未验证的一律标注。

> ⚠ **v1.0 候选，不是 v1.0 正式版。**
> M1 的 6 个方法契约（`filter/map/append/reverse/take/drop`）共 16 条后件
> 目前仍是体内 `axiom`（治理上按未证明处理）；`first/last/get` 有意没有契约。
>
> **2026-12-13 更新**：新增的 `adt_term_induction`（commit `3861a34`，
> 对命题中容器类型变量做结构归纳）加上本轮的归纳假设泛化与 `if` 分支
> 拆分修复，已能在**去掉 axiom 的探针拷贝**上证明 16 条中的 **14 条**
> （`append`/`map` 全部、`filter` 3/4、`take`/`drop` 全部；
> 复现：复制 `stdlib` 后删掉对应 `axiom` 行，`check` 一个挂载该拷贝的项目）。
> stdlib 源码暂不动，因为剩余后件仍需要 axiom。
>
> 剩余需要新机制（均已在探针上定位到失败形态）：
> - `reverse` 的两条成员后件：`listReverse` 走 `listReverseOnto(xs, acc)`
>   accumulator，需要对**二元**辅助函数归纳（归纳假设要带 `acc` 参数）；
> - `filter` 的合取前提后件（`(e ∈ self ∧ e ∈ $) → keep<e>`）：`Nil` 情形已
>   闭合（合取前提 vacuous 检查），`Cons` 情形还需对 `e == h` / `keep(h)`
>   做命题级分支推理（`listMem(e, Cons(h,t))` 与 `listFilter` 内部都是 `if`）；
> - `map` 的 `f(x) ∈ $`：需要同样的等式分情况。
>
> **2026-12-13 追加（第二轮）**：`take`/`drop` 的 `listLength($) <= …` 三条
> 后件已可证（探针 `ok`），16 条中可证 **14/16**。四处机制改动：
> 1. `adt_term_induction` 的归纳假设现在对自由 `Nat` 参数泛化（换用新生成的
>    绑定名），递归把参数减一时的实例化才能成立；
> 2. `definitional_prove_depth` 的无量化假设早退路径改为失败后继续走完整
>    流程（否则 `if` 分支拆分永远不执行）；
> 3. 重排算术尝试：在改写**之前**用实例化后的归纳假设试一次算术，并在此处
>    （而非全局事实集）补充 `Nat` 返回函数应用的非负性 `0 <= f(args)`；
> 4. 受保护项改回只从原始事实计算（实例化的命题会经合一保护目标项、
>    反而挡住 `if` 所需的展开）。
> 回归：`cargo test -p subl-frontend` 全绿、`examples/proofs/context-filter`
> ok、clippy 0 警告。
>
> **2026-12-13 追加（第一轮）**：`prove_theory` 现在为作用域内每个 `Nat` 变量注入
> `v >= 0`（此前只有蕴含前提引入的名字才会注入），容器归纳的 `Nil` 基例
> （如 `listLength(listTake(Nil, count)) <= count`）因此闭合；
> `structural_prove` 的 vacuous-premise 检查扩展到合取前提的每个合取项
> （`(e ∈ Nil ∧ e ∈ $) → keep<e>` 的 `Nil` 情形因此闭合）。
>
> 已知性能回归：`target/mini2` 冷跑约 **1,151,239 ms**（基线约 20 s，~57×），
> errors=0。用户已决定**暂不优化**，留给下一轮编译器重构。
>
> 交接细节（代码地图、未验证清单、复现命令）见 `docs/spec/HANDOFF.md`。
> 可复现验证的流水记录见 `docs/spec/proof-log.md`（`scripts/probe-stdlib.sh`、
> `scripts/run-conformance.sh` 自动写入）。

## 已验证 / Verified

```text
target/real1   （zfc + foundations/set/common.subl）        exit = 0, ~1.0 s
target/mini2   （zfc+omega+lemmas+common+recur 截断）
               set/lemmas = 0 错误, set/common = 0 错误, recur = 0 错误
target/reflect2（Bool 反射：!= / if / ! → 命题）             exit = 0
target/filter10（∈ + filter + lambda + ≠ 端到端）            exit = 0
target/comp1   （同体函数 / def 别名的伴生等价）              exit = 0
target/iotest  （stdlib/io.subl：repeatIO / forever / whileIO） exit = 0
target/div1    （@diverges 允许非结构递归）                   exit = 0
target/div2    （纯函数调用 @diverges 被拒绝）                exit = 1（期望）
target/sprobe  （假命题门禁）                                exit = 1（假命题被拒绝）
```

工具：

```text
subl-frontend diverges <project>      列出 @diverges 函数（std lib: 2）
subl-frontend io-contracts <project>  列出带后件的 IO 函数（当前 0）
check --progress                      进度事件流（见 docs/spec/BUDGET.md）
check --budget-ms / --steps           覆盖证明预算
tools/watch.ps1                       实时视图（TUI v0）
```

回归工具：`tools/golden.ps1`。纯增强判据 = 每个工程的 exit code、错误数、按文件归因
**都不增加**；当前 13 个工程里唯一的差异是 `reflect2` 由 9 个错误变为 0。

内容：

- `foundations/set/common.subl`：**14 条**常用集合定理，全部 `p<a,b>` 角度写法，
  中英双语多行注释。
  `subsetRefl, emptySubset, pairLeftMem, pairRightMem, unionIntroLeft, unionIntroRight,
  subsetUnionLeft, subsetUnionRight, interIntro, emptyMemFalse, pairElimMem,
  singletonSelfMem, selfMemPower, emptyMemPower`
- `foundations/set/lemmas.subl`：13 条既有引理，45 处转为角度写法，加中英双语注释，
  证明未改。
- 公理：75 条，本轮未新增；此前删除过 1 条未使用的 `axiom True`。

## 未验证 / Unverified

```text
stdlib/list.subl 的 6 个方法契约（16 条后件）   全部是体内 axiom，未证明（见 HANDOFF.md §4.1）
M1 引理 L1–L5                                    未证明（target/m1a,m1b,m1c,m1f,m1g,m1i 均失败）
first/last/get 契约                              有意未添加（依赖 L1–L5）
target/mini3（深回归）                           从未产出有效结果
target/recurdev（完整 foundations 镜像）         从未在默认健全证明器下跑完
上层模块 int / rat / real / parity               未在健全模式下完整验证
完整 sound conformance 套件                      未运行
foundations/recur.subl 的角度转换（921 处）      仅存在于 target/，未进入真实树
golden after10/after11                           无效（mini2 超时/进程被终止），不能作为纯增强证据
```

## 证明器实验（已关闭）/ Disabled experiment

`match_fact_instantiation` 里的 **trailing-`∀` 匹配器**用于子集消去
（`a ⊆ b → ∀x. x ∈ a → x ∈ b`）：

- 原理健全（所有前件在实例化后仍需证明，不枚举候选）；
- 但目前会让**已成功的工程变慢约 5×**，且还没有换来任何定理；
- 由 `const ENABLE_TRAILING_FORALL: bool = false;` 关闭（`prove2.rs`），
  代码保留，重新启用前必须先在前提证明循环里加硬截止时间。

受它影响的定理（尚未加入库）：

```text
subsetMem, subsetTrans, subsetInterLeft/Right,
interElimLeft/Right, unionElim,
unionSelf/Comm/Assoc, interSelf/Comm, 分配律
```

## 其它本轮修复 / Other fixes

- `mod::f(x)` 与 `f(x)` 统一为同一个常量名（`resolve_term_name` 归一化 `::`）。
- `↔` 结论的事实（Separation / Power）可以按两个方向做反向匹配。
- 持久化证明缓存（`docs/spec/CACHE.md`）与预算开关 `SUBL_PROOF_BUDGET_MS`。
- `p<a,b>` 语法与全部归一化点（`docs/spec/ANGLE.md`）。

## 复现命令 / Reproduce

```powershell
cargo build -q --release -p subl-frontend
.\target\release\subl-frontend.exe check target\real1
.\target\release\subl-frontend.exe check target\mini2
.\target\release\subl-frontend.exe check target\sprobe   # 期望 exit=1
```