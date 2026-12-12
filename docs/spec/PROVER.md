# 证明器能力与边界

> 本页记录用 `examples/proofs/` 与临时探针实际验证过的行为，不是设计愿望。
> 复现命令：`./scripts/run-examples.ps1`。

## 证明器架构（2026-12 重构后）

- 门面：`crates/subl-frontend/src/prover/`
  - `mod.rs`：`Prover::new(ProverConfig)` / `Prover::prove(&self, &ProofTask) -> Outcome`；
  - `context.rs`：`ProofCtx`（不可变输入 + 预算、重写帧、统计、本地 memo）；
  - `config.rs`：`ProverConfig` / `TraceFlags`（纯数据，`from_env` 是唯一环境入口）；
  - `outcome.rs`：`Outcome { status, certificate, engine_traces, stats, failure }`；
  - `cache.rs`：三层缓存与输入指纹；
  - `fact_index.rs`：按谓词头分桶的事实索引。
- 证明器路径（`prove.rs`、`prove2.rs`、`prove2/engines.rs`）不再持有
  `thread_local!` 可变状态或 `AtomicU32`：预算、δ-规则、受保护项、重写上限、
  策略、fresh 计数器、统计与失败信息都由 `ProofCtx` 显式携带。
- 历史公开函数（`prove_with_types`、`instantiate_prove`、`register_def` …）
  保留为薄包装：每次调用快照会话输入并构造 `ProofCtx`，行为与旧实现一致。
- `SUBL_UNSOUND_INST_FALLBACK` 已删除；`SUBL_FACT_APPLY_V2` 改由
  `ProverConfig::fact_apply_v2`（默认关闭）控制；`ENABLE_TRAILING_FORALL` 保持关闭。

## 证明引擎

v2 有三个独立引擎，统一由 `Strategy` 调度：

| 引擎 | 入口 | 适用形态 |
|---|---|---|
| 前向链 | `prove2/engines.rs::forward_engine` | 事实闭包、unit propagation、hyperresolution |
| 后向链 | `prove2/engines.rs::backward_engine` | Horn 规则、目标分解、回溯、存在见证 |
| 归结 | `prove2/engines.rs::resolution_engine` | 非 Horn、一般二元归结与因子分解 |

`Auto` 的顺序是：理论快路径 → 前向链 → 后向链 → 归结。
`SUBL_PROVER=forward|backward|resolution` 可以单独运行任一引擎。
每个引擎都有独立单元测试，断言 `proved`、`inferences` 和 `steps`，
而不只是最终布尔结果。

### v3 加强

v3 保持三个引擎和既有证明能力，同时加强了搜索：

- 局部绑定等式按不动点替换，能穿过函数定义继续化简；
- 定义重写之后继续用 facts 做算术，而不是只看闭项恒等式；
- 自动合成 ground `TypeOf` 单元，前向链和归结不需要显式
  `axiom 0 : Nat` 就能实例化 `∀ x. (x : Nat) → ...`；
- 纯表达式块体也生成定义等式，包括局部 `var` 绑定；
- 前向链可以用派生出的 ground unit 等式做 demodulation；
- 归结/后向链在任务预处理阶段消费 ground equality facts，并做 clause demodulation；
- 前向链不再在每次出现新 unit 时全量重放闭包；
- 后向链直接消费调度器已 clausify 的规则，不再重复 clausify；
- 归结和后向链使用谓词/arity 索引；归结优先选择短子句，并做 unit subsumption
  与 ground clause subsumption；
- 提高显式引擎预算，`Auto` 仍保留快速首轮；
- 源码支持 `#forward` / `#backward` / `#resolution`；
- 提供 `ProofTask`、`FailureInfo`、有界 proof cache，以及 lowering 内的
  obligation graph / obligation-level cache；
- 回归测试覆盖 40 步命题链在 forward / backward / resolution / Auto 下通过，
  以及派生 ground 等式的 demodulation。

## 语言 → 证明器桥

lowering 仍以 `Vec<Prop>` 作为事实流，但已引入 `ProofTask` 和
`ObligationGraph`：每个 `∴` / `∵` / 后件都有 obligation 节点、span、
依赖边和结果；重复 obligation 走 obligation-level cache。
已验证的行为：

| 桥接点 | 状态 | 证据 |
|---|---|---|
| `var x = e` → `x = e`、`x : T` | ✅ | `proof_bridge::local_var_natural_facts_are_visible` |
| 函数参数与局部 var 的 term identity | ✅ | `tests/conformance/cases/local-var-membership` |
| companion 调用 → 后件事实 | ✅ | `proof_bridge::companion_post_flows_to_call_site` |
| `$` / `$n` 在定义点与调用点归一 | ✅ | `proof_bridge::param_ref_is_pre_obligation_and_post_fact` |
| 前置是调用点 obligation，后置是调用后 fact | ✅ | 同上 |
| `if [P]` / `when` 分支事实 | ✅ | `tests/conformance/cases/when-branch-context` |
| 存在见证 `∃ x = t . P` | ✅ | `tests/conformance/cases/existential-witness` |
| `∵` 结论流入函数后件 | ✅ | `proof_bridge::theorem_fact_flows_into_postcondition` |
| 未证明的 `@theorem` 不能被 `∵` 引用 | ✅ | `proof_bridge::unproven_theorem_cannot_be_cited` |

已知边界：

- obligation graph / cache 已存在，但还没有接到 LSP 的细粒度失效；当前提供
  `invalidate_span` 作为接入点；
- 任意表达式的类型事实 `e : T` 不会普遍生成，只生成绑定和参数的类型事实；
- 完整 paramodulation / superposition 仍未做，只有 ground equality demodulation。

## 可以自动证明

| 能力 | 例子 | 结果 |
|---|---|---|
| 蕴含链 | `p`, `p → q`, `q → r` ⊢ `r` | ✅ |
| 合取消去 | `a ∧ b` ⊢ `a` | ✅ |
| 量词实例化 | `∀ n : Nat. n >= 0`, `m : Nat` ⊢ `m >= 0` | ✅ |
| 存在见证 | ⊢ `∃ k : Nat. k + 1 = 2` | ✅（自动找 `k = 1`） |
| 定理复用 | `∵ ∀ n. n > 0 → n + n > 0, n : Int, n > 0 ∴ n + n > 0` | ✅ |
| 线性算术（Int） | `a <= b`, `b <= a` ⊢ `a = b` | ✅ |
| Farkas / 线性组合 | `x + y <= 0`, `0 <= x`, `0 <= y` ⊢ `x = 0` | ✅ |
| 严格不等式 | ⊢ `2 * n + 1 > 2 * n` | ✅ |
| 有理数线性 | `0 < r < 1` ⊢ `r + r < 2` | ✅ |
| Nat 归纳（线性目标） | `∀ n : Nat. 2 * n >= n`、`n < n + 1`、`n + 0 = n` | ✅ |
| ADT 结构归纳 | `∀ xs ys. listLength(append(xs, ys)) = listLength(xs) + listLength(ys)` | ✅ |
| 符号容器定义展开 | `∀ a b c. nlistSum(nlist3(a, b, c)) = a + b + c` | ✅ |
| 策略语句 | `#simp[...]`、`#ring[...]`、`#linarith[...]`、`#auto[...]`、`#peano[...]`、`#cases[...]`、`#induct[...]` | ✅ |
| 量词蕴含实例化 | `∀ x : Real. ¬Rational<x> → Irrational<x>` + `¬Rational<r>` ⊢ `Irrational<r>` | ✅ |
| 非构造性存在证明 | 无理数的无理数次方为有理数（`examples/proofs/irrational-power/`） | ✅ |

对应示例：

### 无理数的无理数次方（`examples/proofs/irrational-power/`）

用未解释关系 `Pow<x, y, z>` 表示 `z = x^y`，把经典证明写成一次 `if [Rational<r>]` 分支：

- `r` 有理：取 `x = y = sqrt2`
- `r` 无理：取 `x = r`、`y = sqrt2`，因为 `Pow<r, sqrt2, two>` 且 `two` 有理

证明器需要从 `∀ x. ¬Rational<x> → Irrational<x>` 和分支事实 `¬Rational<r>` 推出 `Irrational<r>`，再自动搜索 `∃ x y z` 的见证。这一条同时覆盖了量词实例化、蕴含消去、分支事实与存在见证。

- `examples/proofs/linear-arithmetic/`
- `examples/proofs/nat-induction/`
- `examples/proofs/adt-induction/`
- `examples/proofs/irrational-power/`
- `examples/proofs/context-tour/`

Small retired demos moved to `lasatong/`.

## 目前不能自动证明

以下是实际写出并观察到的失败，不是猜测。

### 1. 非线性算术

```subl
fun p()<∀ n : Nat. n <= n * n>: Null { axiom True }
fun main(): IO[Null] { p() }
```

报 `E-CANNOT-PROVE`。证明器只做线性算术/Farkas，不处理 `n * n` 这类非线性目标。

### 2. 任意递归函数的性质

```subl
fun tri(n: Nat): Nat = if (n == 0) 0 else n + tri(n - 1)

fun p()<∀ n : Nat. tri(n) >= 0>: Null { axiom True }
fun main(): IO[Null] { p() }
```

报 `E-CANNOT-PROVE`。即使目标本身是线性的，证明器也不会自动对用户递归函数做“函数归纳”。

### 3. 需要辅助引理的容器性质

```subl
∴ ∀ xs : stdlib::List[Nat].
    stdlib::listLength(stdlib::listReverse(xs)) = stdlib::listLength(xs) ;
```

报 `E-CANNOT-PROVE`。`listReverse` 走的是 `listReverseOnto`，需要先证明关于累加器的引理；当前没有交互式/引理组合机制。

### 4. 定义式展开的量化等式

```subl
fun tri(n: Nat): Nat = if (n == 0) 0 else n + tri(n - 1)
∴ ∀ n : Nat. tri(n + 1) = tri(n) + (n + 1)
```

同样报 `E-CANNOT-PROVE`。定义等式可以用于闭项或具体实例，但不会自动在量词目标下做归纳展开。

## v1 能力补全

在 v1 收口阶段新增并固化了以下能力：

### 函数值伴生

- 局部函数值、函数参数、lambda 都携带伴生命题。
- 直接传给容器方法的 lambda 自动命名 `$<method>`。
- lambda 体与伴生命题之间注册双向蕴含，并登记 `f(args) = body` 等式。
- 函数值别名 `var g = f` 会生成 `g<x> ↔ f<x>`。
- Bool 返回值函数登记 `f<args> ↔ f(args) = True` 的桥接事实。

### 目标驱动的量化结论匹配

- 对 `∀` 事实，先用结论与目标做项匹配，再实例化绑定变量。
- 实例化时保留 `(x : T)` 域前提，避免把 Nat 事实用到非 Nat 项上。
- 支持多前提蕴含链，并在有限轮数内做 modus ponens 闭包。
- 构造子项（如 `Nil`、`Cons(h, t)`）的 `TypeOf` 可由类型表直接证明。
- 失败时保持显式 `E-CANNOT-PROVE`。

### 存在 witness 与 iff

- witness 候选扩展到数值、Bool、Null、目标/事实中的项和构造子项。
- 候选去重，并保持有界搜索。
- `↔` 目标按两个方向分别证明。

### 归纳与容器展开

- ADT 结构归纳支持嵌套 `∀` 和多变量容器性质。
- 等式展开只实例化相关等式事实，避免 stdlib 全量事实导致的展开预算耗尽。
- 支持符号多参数 ADT 定义展开，例如
  `∀ a, b, c. nlistSum(nlist3(a, b, c)) = a + b + c`。
- 目标中出现未归约的 `if` 时按条件真假分情况。
- 线性算术把函数应用/字段/未归约项视为不透明原子，因此可以证明形如
  `1 + len(filter(t)) <= 1 + len(t)` 的目标。
- 已能用无 `axiom` 的 `@theorem` 证明：
  - `filter` 结果长度不超过原长度；
  - `map` 结果长度等于原长度；
  - `append` 结果长度等于两长度之和；
  - `reverseOnto` 的累加器长度引理，以及 `reverse` 长度不变。

## v1 能力矩阵

| 能力 | v1 状态 |
|---|---|
| 命题逻辑 / 蕴含 / 合取 / 析取 | 支持 |
| `↔` 双向证明 | 支持 |
| `∀` 目标、实例化、目标驱动结论匹配 | 支持 |
| `∃` witness 搜索、skolem 化 | 支持（有界） |
| 等式重写 / 定义展开 | 支持 |
| Nat 归纳 / ADT 结构归纳 | 支持 |
| 嵌套 `∀` / 多变量容器性质 | 支持 |
| `if` 条件真假分情况 | 支持 |
| 线性算术 / Farkas | 支持 |
| 函数应用作为线性原子 | 支持 |
| 函数值 / lambda 伴生 | 支持 |
| Bool 谓词桥 | 支持（无后件的 Bool 函数） |
| 非线性算术（`n * n` 非原子恒等式） | 不支持，显式失败 |
| 未解释 `∈` 的成员关系语义 | 由 stdlib 显式 axiom 提供 |
| 任意递归函数自动归纳 | 不支持，显式失败 |
| 内核可检查 proof term | v1 不做 |

## 结论

证明器对 **命题逻辑、目标驱动量词实例化、存在 witness、函数值伴生、线性算术、Nat 归纳、ADT 结构归纳、容器展开** 已经足够强，能支撑契约检查、容器长度引理和定理复用。

它的边界也很清晰：

- 不支持非线性算术；
- 不支持对任意递归函数自动归纳；
- 没有辅助引理/交互式证明，复杂容器性质需要人工拆解（当前语言也还没有“引理声明”语法）。

这三条是下一步如果要继续增强证明器时最明确的缺口。

容器成员关系 `∈` 目前仍是未解释命题；`filter`/`map`/`append` 的成员关系后件
在 stdlib 中仍可作为显式 `axiom` 使用。长度类后件已经可以走真实证明。

以上三个边界也已固化为 conformance 负例：

```text
prove-nonlinear-fail
prove-recursive-function-fail
prove-reverse-length-fail
```