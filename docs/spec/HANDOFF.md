# 交接说明 / Handoff (v1.0-candidate snapshot)

> 面向下一位接手重构编译器的模型/工程师。
> 本文件只写**可复现的事实**；凡是没跑完或没跑过的，明确写“未验证”。

日期：2026-12-11
状态：**能力层可交接，定理库未完成，证明器有已知 70× 性能回归（按用户要求暂不优化）。**

---

## 1. 构建与当前二进制

```powershell
cargo build -q --release -p subl-frontend
# 本轮验收用的二进制（与 target/release 同源，单独目录便于对比）：
#   target\build6\release\subl-frontend.exe
```

- 证明缓存版本：`PROOF_CACHE_VERSION = 13`（`crates/subl-frontend/src/lower.rs`）。
  改动证明器后必须递增，否则会读到旧缓存。
- 预算：默认 8000 ms / 200000 步；可用
  `--budget-ms/--steps`、`SUBL_PROOF_BUDGET_MS/SUBL_PROOF_STEPS`、
  `.settings` 的 `budget/steps` 覆盖。

---

## 2. 本轮已完成且有证据的能力

| 能力 | 验收探针 | 结果 |
|---|---|---|
| Bool 反射（`!=`/`if`/`!`/`&&`/`\|\|` → 命题） | `target/reflect2` | exit=0，9 错 → 0 错 |
| `@diverges` 显式非终止 | `target/div1` / `target/div2` | 通过 / 正确报 `E-DIVERGES-CALLED-FROM-PURE` |
| `stdlib/io.subl`（`repeatIO`/`forever`/`whileIO`） | `target/iotest` | exit=0，`diverges` 审计 2 |
| IO 契约审计（只审计、不强制） | `subl-frontend io-contracts` | 当前 0 条 |
| 高阶伴生替换 + λ β（P5） | `target/p5probe` | exit=0 |
| 预算开关 / 进度流 | `check --progress`、`tools/watch.ps1` | 可用 |
| `Nat` 非负性进入线性算术（变量） | `target/lin1` | `#omega`/`#decide` 均通过 |
| `Nat` 返回函数应用的非负性 | `target/ty1` 第一项 | `(0 <= listLength(t))` 通过 |
| `e = True` 且 `e` 归约为 `false` ⇒ 矛盾 | `target/m1h` | `#simp` 通过 |

纯增强判据：`tools/golden.ps1` 的 13 个工程，比较 exit code、错误数、按文件归因。

- **最近一次完整跑完的对比**：`target/golden_after9.txt`（build5 早期版本）。
  唯一差异：`target/reflect2` 由 9 个错误变为 0；其余 12 个工程完全一致。
- `target/golden_after10.txt`：**无效**。`mini2` 跑到 3,643,999 ms 后被终止
  （exit=-1），不能作为纯增强证据。
- `target/golden_after11.txt`：**无效**（进程被终止，无结果文件）。

> 结论：after9 之后新增的证明器路径（`facts_linear_absurd`、`prove_typeof_with_facts`、
> Nat 应用非负性、`False = True` 反证、TypeOf 门禁）**尚未完成一次完整的 golden 对比**。
> 已知 `mini2`/`sprobe` 语义仍为 0 错误，但耗时不可接受（见第 3 节）。

---

## 3. 已知性能回归（按要求保留）

| 工程 | 基线 | 当前 build6（冷缓存） | 倍数 |
|---|---|---|---|
| `target/mini2` | ~20 s | **1,151,239 ms**（约 19.2 分钟，errors=0） | ~57× |
| `target/sprobe` | ~60–190 s | ~181–206 s | ~1–3× |

用户决定：**暂不优化，保留该回归**，交给下一位重构者。

热点（按影响排序）：

1. `prove2.rs` 的 `prove_typeof_with_facts`：初版对**每个** `(x : T)` 前提都扫描全部
   `∀` 事实。已加门禁：只对 `TypeOf { term: App{..} }` 目标做签名实例化。
2. `prove2.rs` 的 `facts_linear_absurd`：初版在**每次** `inst_prove` 上运行
   `linarith` + 类型匹配。已加 `goal_is_false_like(goal)` 门禁（仅 `False` 或
   `true = false` 目标才尝试）。
3. `prove.rs::linarith_prove`：现在会收集事实/目标中的子项并为 Nat 返回函数补
   `0 ≤ f(args)`；有界（≤64 事实、≤96 项），但仍是主要常数开销。
4. 反射规则在目标与事实两侧都会尝试，`mini2` 规模下放大了匹配次数。

实测热点（`check target/mini2 --progress`，150 s 采样，`fn-done` 事件）：

```text
7522ms  foundations.set.subsetRefl      ← 单函数最慢
3813ms  foundations.set.emptySubset
 785ms  foundations.myOPairSndEq
 370ms  foundations.myOPairFstEq
 248ms  foundations.mySuccSelfMem
 224ms  foundations.mySuccSet
 167ms  foundations.set.unionIntroRight
150 s 内只完成 26 个函数（基线整包约 20 s）
```

说明：`subset*`/`emptySubset` 走的是子集消去 + 全称事实匹配路径；
`ENABLE_TRAILING_FORALL = false` 已关闭该实验，但基础匹配仍是主要成本。

进一步优化建议（未做）：给事实匹配加索引（按谓词头/结论形状），把
`match_fact_instantiation` 的尝试次数纳入预算，或对 `TypeOf` 事实做预编译表。

---

## 4. 未验证 / 未完成（**不要当作已证明**）

### 4.1 方法契约：16 条体内 `axiom`（全部未证明）

文件：`stdlib/list.subl`

| 方法 | 行（本快照） | 后件数 |
|---|---|---|
| `List[T].filter` | 198 | 4 |
| `List[T].map` | 211 | 2 |
| `List[T].append` | 220 | 3 |
| `List[T].reverse` | 231 | 2 |
| `List[T].take` | 240 | 3 |
| `List[T].drop` | 251 | 2 |

对应 `axiom` 行：204–207、215–216、225–227、235–236、245–247、255–256。
行号会随注释改动漂移，检索时请用方法名或 `UNPROVEN` 关键字。

已在源码处加 `⚠ 未验证 / UNPROVEN` 注释块。注意：
`subl-frontend axioms stdlib` **只报 2 条**（`stdlib/axioms.subl`），
这 16 条体内 `axiom` 不在审计内（已知治理缺口）。

### 4.2 计划中的 M1 引理 L1–L5（源码中不存在，只有探针）

```text
L1  listLength(xs) = 0 ↔ listIsEmpty(xs) = True        target/m1a  失败
L2  listNonEmpty(xs) = True ↔ listLength(xs) > 0       target/m1a  失败
L3  listHead(xs) = Ok(h) → h ∈ xs                      target/m1c  失败
L1' listLength(xs) = 0 → listIsEmpty(xs) = True        target/m1b  失败
```

`target/m1f`（`len=0 → isEmpty=True` 的归纳）失败；基例通过，步骤失败。
`target/m1g`（`#induction`）、`target/m1i`（`#simp` on `∀`）均失败。

### 4.3 `first` / `last` / `get` 契约

**有意未添加**（`stdlib/list.subl` 中的 `List[T].first` / `last` / `get` 只有实现）。
依赖 L1–L5；在 L1–L5 未证明前添加契约只能靠 `axiom`，因此没有加。

### 4.4 其它

```text
target/mini3        深回归从未产出有效结果（多次 40–98 分钟未完成）
target/recurdev     完整 foundations 镜像，未在健全证明器下跑完
完整 conformance    未运行
M2（成员代数）      未开始；仍是 12 条成员 axiom
M3（长度）          未开始
M4（sort）          未开始
```

> `stdlib/axioms.subl` 的 2 条、`foundations` 的 75 条属于**基础公理**，
> 不在“未通过定理”范围内；它们可解释，且 `axiom False` 已被门禁禁止。

---

## 5. 根因：ADT 归纳/分类未实现

证据：

- 在**通过的** `target/ind3`/`ind4`（`∀` 等式目标）上打开 `SUBL_INDUCT_TRACE`，
  **没有任何 `[induct]` 输出** ⇒ 真正生效的是 `verify_goal` 回退路径。
- `induct_prove` 只认 `∀@P` schema 事实（库里只有 LEM），不会按构造子分类。
- `case_values` 对泛型 `List[T]` 返回空/失败。
- 因此 `∀ xs. (xs : List[Nat]) → (前提 → 结论)` 这类目标全部失败，
  而纯 `∀` 等式目标可由回退路径通过。

下一步（真正的功能缺口）：

1. 从 `TypeTable::union_def` 枚举构造子（`Nil`、`Cons`），
   在 `cases_prove` 中做分类；
2. 在 `induct_prove` 中为递归构造子（`Cons(h, t)`）加入归纳假设；
3. `case_values` 支持泛型 `List[T]`（按期望类型实例化 `T`）；
4. 补 `∈ Nil` 的类型推断回退（`Nil` 的类型参数目前不可推断，
   `target/m1c` 报 `E-CANNOT-INFER`）；
5. 泛型函数的**返回类型事实**（`(listLength(x) : Nat)`）仍缺；
   目前只有“Nat 返回函数应用 ⇒ `0 ≤ f(args)`”的特例。

---

## 6. 代码地图（本轮改动集中处）

```text
crates/subl-frontend/src/prove2.rs
  prove_typeof_with_facts   ~L79     TypeOf 门禁（只对 App 目标做签名实例化）
  goal_is_false_like        ~L98     仅 False/true=false 目标才走算术反证
  facts_linear_absurd       ~L250+   算术矛盾（0=1），带 Nat 非负性补全
  induct_prove 前提证明     ~L4991   增加 simp_prove_with_facts
  inst_prove 算术反证入口   ~L7766   goal_is_false_like 门禁
  inst_prove 反证/反射      ~L7790+  False=True、¬p 与 p
  clear_proof_cache / 预算
crates/subl-frontend/src/prove.rs
  linarith_prove            给 (x:Nat) 与应用补 0 ≤ …
  reflect_bool_term / reflect_bool_equality
crates/subl-frontend/src/config.rs
  NAT_RETURNING 注册表（register/clear/is_nat_returning）；预算/进度
crates/subl-frontend/src/lower.rs
  L1788 注册 Nat 返回函数；PROOF_CACHE_VERSION = 13
stdlib/list.subl
  16 条 UNPROVEN axiom + first/last/get 无契约（均已加注释）
```

---

## 7. 复现与验收命令

```powershell
# 构建
cargo build -q --release -p subl-frontend

# 关键探针
.\target\build6\release\subl-frontend.exe check target\reflect2   # 0
.\target\build6\release\subl-frontend.exe check target\filter10   # 0
.\target\build6\release\subl-frontend.exe check target\real1      # 0
.\target\build6\release\subl-frontend.exe check target\iotest     # 0
.\target\build6\release\subl-frontend.exe check target\div1       # 0
.\target\build6\release\subl-frontend.exe check target\div2       # 期望 1

# 未通过的 M1 探针（期望仍失败，见第 4 节）
.\target\build6\release\subl-frontend.exe check target\m1a target\m1b target\m1c target\m1f target\m1g target\m1i

# 完整 golden（注意 mini2 约 19 分钟；建议先设预算并单独跑）
$env:SUBL_PROOF_BUDGET_MS='20000'
powershell -ExecutionPolicy Bypass -File tools\golden.ps1 -Exe 'target\build6\release\subl-frontend.exe' -Out target\golden_afterN.txt
```

纯增强判据：与 `target/golden_before.txt` 逐工程比较
（exit code / errors / 文件归因），**只允许改善，不允许新增错误**。
