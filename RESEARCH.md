# Sublimation Omega 项目研究报告

> 研究日期：2026-12-11 · 基于工作区当前状态（HEAD `39c4578` + 约 120 项未提交改动）
> 方法：通读规范/源码/文档 + 实际构建与运行探针验证。下文区分「文档声称」与「实测」。

---

## 1. 一句话定位

一门 **纯（pure）+ 总（total）+ 不可变** 的函数式语言：「把保证写进代码、由编译器检查」。
实现为 Rust 编译器工作区（4 个 crate，约 5.6 万行 Rust）：前端把 `.subl` 源码打包成
二进制 IR（`.sir`），JS 后端把 IR 发射为 ES modules + Node 运行时，附带 LSP 与
Lean 4 核心形式化。仓库还包含一个用该语言本身写的数学基础库（`foundations/`，
约 4400 行 .subl）：ZFC → ω/PA → ℤ → ℚ → ℝ（Dedekind 割）→ √2 无理性 →
「无理数的无理数次方为有理数」目标定理（即 `examples/proofs/irrational-power`
的完整地基）。

在线展示页：<https://inline-function.github.io/SublimationOmega/>

## 2. 规模速览

| 维度 | 数量 |
|---|---|
| Rust 源码（crates/） | 56,200 行（`lower.rs` 14,439 · `prove2.rs` 9,928 · `prove.rs` 5,164 · `parser.rs` 4,378 · 后端 `lib.rs` 2,144 · LSP `analysis.rs` 2,596） |
| 规范/文档（docs/spec） | 19 个文件约 5,600 行；Wiki 中英双语约 5,700 行 |
| stdlib | 12 个文件 719 行（`core.subl` 53 个 `@root` 原语声明） |
| foundations | 14 个文件 4,442 行；顶层 axiom 审计 75 条 |
| formal（Lean 4） | 9 个源文件 1,584 行 |
| conformance 用例 | 378 个（README 声称 341，已过时） |
| 示例程序 | 31 个 .subl 文件 / 18 个示例工程（含 11 文件的 large-interpreter） |

## 3. 架构与管线

```
.subl/.subs ──lex──▶ 无损 CST（保留空白/注释 token）
            ──parse（错误恢复）──▶ AST
            ──project（目录=模块，.settings mount/profile/budget）──▶ 合并 AST
            ──lower（类型检查+契约证明+停机检查+穷尽性）──▶ HIR + TypeTable + Proofs
            ──打包──▶ .sir（11 段二进制容器，postcard + CRC32 + schema 指纹）
            ──backend-js──▶ main.mjs + runtime.mjs ──▶ node（IO thunk 顶层 await 执行）
```

### 3.1 subl-ir（共享语义包，D-018/D-019）

- 容器格式：magic `SUBLIR\0\0` + format u16 + schema u64（构建期生成指纹）+ 目录
  （id/offset/len/crc32）+ 11 个 section payload（Header/Sources/Syntax/Hir/Types/
  Symbols/Proofs/Modules/Scopes/Resolutions/Diagnostics）。序列化确定性 → 两次 emit
  字节一致（有单元测试）。
- 无损 CST：`Syntax.pprint` 只读 token 原文往返；HIR 以 `NodeId` 回指 CST。
- 类型表 interned：`Type::Prim/Named/Tuple/App/Forall/Union/Fun/Io/Param/Contract/Dict`；
  基础类型固定顺序前置（Nat/Int/Rat/Str/Bool/Null/Any/Nothing）。
- 命题 IR：`PropKind`（Atom/Rel/TypeOf/And/Or/Implies/Iff/Not/Companion/Custom/
  Forall/Exists/ForallProp/ExistsProp）+ 结构化 `Term`（App/Field/If/Lambda/Cmp/Match）；
  Farkas 证书（乘子/矛盾常数/integer 标记/case 标签）随 Proofs 保存，JS 后端不读。

### 3.2 subl-frontend（词法/语法/类型/证明）

入口 `main.rs` 七个子命令：`check`（可带 `--budget-ms/--steps/--progress`）、`emit`、
`dump`、`axioms`、`profiles`、`diverges`、`io-contracts`。

- **lexer.rs**（333 行）：全保留 trivia，数字字面量过 `u64`、`∈ ∵ ∴ →` 等 Unicode
  token、块注释未闭合诊断。
- **parser.rs**（4,378 行）：AST 按声明类别分仓（funs/structs/unions/aliases/traits/
  axioms/defs/set_defs）。错误恢复：顶层跳下一声明、块内跳下一语句，CST 留 `Error`
  节点；含恢复错误的函数跳过降级防级联。`.subs` 脚本模式把顶层语句包成 `main`。
- **project.rs**（548 行）：目录即模块、子目录自动成模块、`.settings` 的 `mount`
  递归挂载、`profile kernel` 按目录继承、`.settings` 的 `budget/steps`、受信模块
  （挂载名为 `stdlib` 的子树）判定；多文件并行 lex/parse 后按序确定性合并。
- **lower.rs**（14,439 行，单文件巨型）：类型检查、子类型、泛型推断、trait witness
  构造、契约 obligation 生成与证明调度、自然事实注入、策略语句分发——全编译器语义
  中枢。这是最大的可维护性风险点。
- **config.rs**：预算四级来源（CLI > 环境变量 > .settings > 默认 8s/200k 步）、
  `[progress]` 事件流、Nat 返回函数注册表（供线性算术补 `0 ≤ f(args)`）。
- **obligations.rs**：obligation 图 + 义务级缓存；`invalidate_span` 是给 LSP 细粒度
  失效预留的钩子（未接）。

### 3.3 类型系统

- 格：`Nat <: Int <: Rat`、Any 顶、Nothing 底；名义 struct/union/别名；联合归一化
  （展平、去重、稳定子类型吸收：`Nat | Int = Int`；Any/Nothing 单位元）。
- 变构从字段/成员推导（`Box[Nat] <: Box[Int]`、函数参数逆变返回协变、`IO[T]` 协变）；
  隐式上转覆盖实参/赋值/返回/if-when 分支/`var x <-`；期望类型驱动双向推断在前
  （返回类型先统一、再由实参反推、未约束参数按变构默认 Nothing/Any）。
- 刻意砍掉：显式 `forall`/rank-N/高阶多态（`E-RANK-N-UNSUPPORTED`）、HKT
  `F[_]`（`E-HKT-UNSUPPORTED`）；保留 prenex 泛型、显式单态实例化 `identity[Nat]`、
  rank-1 泛型 lambda `{ [T] (x: T) => x }`。
- 特色语法：Kotlin 式尾随 lambda `xs.filter { $ != 0 }`、包含两端 `1..10`、
  `/` 上下文敏感（默认 Rat `3/2`，Int/Nat 期望上下文整除）、元组类型/解构、
  `is Ctor(a,b)` 智能转换与流敏感收窄、`when` 分支命题与顺序否定、穷尽性。

### 3.4 trait 与 witness（D-009–D-012, D-015）

结构化 + 词法作用域满足：无 `impl`、无全局实例表；可见扩展覆盖全部成员即满足。
trait 值携带 witness 字典（`__dict`），泛型约束在调用点构造字典并转发；子 trait →
父 trait 带字典转发；`Show | Eq` 多 witness 收集、首个匹配原则；无默认实现（默认
行为写成 trait 类型上的全局扩展）。witness 构造检查扩展契约与成员契约兼容性
（`E-WITNESS-CONTRACT`）。支持泛型 trait `Container[T]`、带实参约束 `[T: Container[Nat]]`、
开放约束实参反推 `[U: Container[T]]`、成员级类型参数。

### 3.5 契约、伴生命题与 refinement（核心卖点）

- 前件 = 调用点证明义务，后件 = 定义点义务 + 调用点事实 + 返回类型收窄；
  `$` = 返回值，`$1..$n` = 参数（`$0` → `E-PARAM-REF-INDEX`，越界 → `E-PARAM-REF-ARITY`），
  名字参数等价；函数类型可携带契约 `(Nat)<$1 > 0> => Nat<$ > 0>` 按位置比较。
- 伴生命题 `f<args>`：调用点记录「结果满足 f 的契约」结构化事实，证明器经
  `f<args> → post` 做 MP；Bool 无契约函数脱糖为 `f(args) = True` 并登记谓词桥。
  直接传给容器方法的 lambda 自动命名 `$<method>` 并与容器后件组合
  （`examples/proofs/context-filter` 的设计意图）。
- 自然事实：`var x = e → x = e` 与 `x : T`、单表达式函数 → `∀ 参数. f(参数) = body`、
  结构体约束构造注入、分支条件/否定、stdlib 函数自然等式；证明器按目标符号过滤
  等式实例化防组合爆炸。
- 命题别名 `def p(a: T) = body` 生成 intro/elim 定义事实（不计 axiom，撞名报
  `E-DEF-NAME-CLASH`）；`defset` 集合定义——均属当前未提交的新特性。

### 3.6 停机检查（terminate.rs，868 行）

结构递归 + 互递归：全局调用图 Tarjan SCC 分组，每条递归边须有结构递减实参
（构造子字段 `n.next`、Nat 前驱 `n-1`、分支收窄），失败报 `E-NOT-TERMINATING`
并给出被调者/实参/形参细节。`@diverges` 显式逃生口仅供 IO 层循环
（stdlib 的 `forever`/`whileIO`），纯函数调用 @diverges 函数报
`E-DIVERGES-CALLED-FROM-PURE`（跨函数传播检查已实测通过）。

### 3.7 证明器（prove.rs + prove2.rs + engines.rs，约 16.7k 行）

两层结构：

- **prove.rs**（v1 核心，5,164 行）：项归一化（加法结合交换、常量折叠、Cmp 归约）、
  DNF、Fourier–Motzkin 式线性算术 + Farkas 证书（含整数整除/gcd 矛盾、有界枚举
  证书、析取分情况证书）、ring/simp/linarith、Bool 反射（`!=`/if/`!`/`&&`/`||` →
  命题）、Nat 归纳与 ADT 结构归纳、存在 witness 有界搜索。
- **prove2.rs**（v2/v3，9,928 行 + engines 1,633 行）：`ProofTask` 统一入口；
  三个独立引擎——前向链（unit propagation + hyperresolution）、后向链（SLD 回溯 +
  memo）、归结（set-of-support 二元归结 + factoring）；Auto 顺序为理论快路径 →
  前向 → 后向 → 归结。NNF/Skolem/CNF 子句化、类型化合一、相关性过滤、ground 等式
  demodulation、δ-规则（非 opaque 函数定义）注册、证明缓存、线程局部预算
  （deadline + steps，`SUBL_PROVER` 可单选引擎）。
- **策略语句面**（strategy.rs 注册表，12 个）：`simp rw ring linarith omega decide
  cases induction inst apply auto blast`，分 Primitive/Decision/Search 三层。
  S3 已移除旧名 `#peano/#induct/#forward/#backward/#resolution`。双 profile：
  kernel（foundations 用，禁 `auto`/`blast`，且 `#decide` 引擎级隔离 =
  `simp` || 有界 `inst(96)`，不回退通用证明器）与 default（全量搜索）。
  `subl-frontend profiles` 审计逐模块报告 profile 与违规。
- 已知边界（实测失败、非猜测）：非线性算术（`n*n`）、任意递归函数自动归纳、
  需辅助累加器引理的容器性质、无 proof term（内核可检查证明 v1 不做）——均已固化
  为 conformance 负例（prove-nonlinear-fail 等）。

### 3.8 subl-backend-js（2,144 行）

- `main.mjs` + `runtime.mjs`（约 1,200 行内嵌 JS 字符串）。struct → 带 `__tag` 的
  class；@opaque 类型不生成类、@opaque 函数体为抛错桩；@theorem 整体擦除
  （证明不进产物）；尾调用优化为 `while(true)` 循环；深嵌套发射用 64 MiB 栈线程；
  Nat/Int 用 BigInt，Rat 用归一化对象（整数 Rat 即 BigInt 本身）；trait 字典为
  `__dict` 记录，`is Trait` 运行时查 witness 成员。
- IO 运行时：`IO[T]` = Promise thunk 对象（构造纯、宿主顶层 `await __io.run(main())`
  执行）；`__root` 注册表实现全部 53 个根原语（含文件、stdin、TCP/TLS 流与服务端、
  并行/超时/取消——取消经 `AsyncLocalStorage` 作用域追踪传播，`ioScope` 层级取消）；
  缺实现时构建期 bail「后端缺少 @root 实现」。`--sourcemap` 仅占位未实现。

### 3.9 subl-lsp（stdio JSON-RPC）

`server.rs` 分发约 30 个标准方法（诊断双通道 publish/pull、hover、definition、
references、rename、completion、codeAction、inlayHint、codeLens、callHierarchy、
semanticTokens、folding/selectionRange、formatting…）+ 自定义 `subl/proofState`、
`subl/analysisStats`、命令 `subl.showGoal/showProofStatus/analysisStats`。
proof hover 显示目标/上下文/✓✗ 状态；`do` 块内 IO 函数补全优先；增量模型为
「按内容哈希缓存解析、签名不变复用整单元 IR、只重解析改动文件」（整单元 lowering
仍是限制，obligation 级失效未接）。测试 3 个文件（protocol 1,405 行等）齐全——
**但当前构建失败，见 §6 实测**。

## 4. stdlib 审计（719 行）

- `core.subl`：53 个 `@root`（字符串/数学/JSON/文件/并发/流/TCP/TLS/超时取消），
  仅受信 stdlib 子树可声明 `@root`（钩子：项目 mount 名为 `stdlib`）。
- `list.subl`（306 行）：List 实现齐全（length/append/map/filter/reverse/range/
  fold/get/take/drop/slice/sort/head/last/tail/concat/flatMap/any/all/elem/sum/
  repeat/zip/updateAt）。**但 6 个方法契约共 16 条后件全部是函数体内 `axiom`，
  未被证明**（源码有 UNPROVEN 警告块）；`first/last/get` 有意无契约（缺归纳引理）。
- **治理缺口**：`axioms` 审计命令只数顶层 axiom（stdlib = 2 条：`1+1=2`、`2+2=4`），
  看不到这 16 条体内 axiom——审计数字会误导。
- `theorems.subl`：5 条真实 `@theorem`（ring 可证）。`io.subl`：`repeatIO/forever/
  whileIO`（后两者 @diverges）已验证可编译。
- set/map/optional/result/string/math/traits：容器操作以显式等式函数为主，
  成员关系语义靠 axiom 提供（未解释 `∈` 由 stdlib 显式公理补齐）。

## 5. foundations 与形式化

### 5.1 foundations/（4442 行 .subl，`profile kernel`）

一条自下而上的数理地基链，模块隔离（`fact_visible_to`）防事实集互相污染：

1. **logic**：古典逻辑 `∀@P. P ∨ ¬P`（LEM schema 规则）。
2. **zfc**：`@opaque type Set` 与 `myMem` 等不透明运算；外延/空集/配对/并/幂/子集
   公理；非 schema 公理经 Skolem 化（对 ZFC+Choice 保守）；Separation 全 schema
   `∀@P` + 可用切片 `mySep`；`obtain` 存在消去语句实现 schema 实例化。
3. **typecode**：深嵌入类型码 `Ty/Tm/mySub/myHas`，`e : #T` 按类型码重载，
   无 `Type : Type` 故无 Girard 悖论。
4. **omega**：`myOmega`（归纳集交候选）、归纳 schema、递归子 `myAdd/myMul/myPred`
   定义于 recursor 之上；`omega/laws`（加法/乘法交换结合律等 15+ 定理）、
   `omega/order`（von Neumann 序 `a < b := a ∈ b`、三分律、消去律与无零因子）。
5. **recur.subl**（1,292 行）：迭代/原始递归子存在性已证（图公理）；
   **唯一性仍被证明器限制阻塞**（B2 决策：三条 recursor 行为公理保留为已证存在命题
   的 Skolem 化，代价是诚实记录的限制）。
6. **int**：差对商构造 ℤ（6 条选择公理 + 全部环律定理）；
   **rat**：分数商构造 ℚ（7 条公理 + 有序域律 + 稠密性）；
   **real**：Dedekind 割（序/加法/乘法/逆元/上确界完备性/自然幂/根/有理指数幂/
   实指数幂 `myRealPowGen`）；**parity**：奇偶 → √2 无理（`sqrt2RatSquare` 等）；
   终点定理 `irrationalPowRational` 已证。

### 5.2 formal/（Lean 4，1,584 行）

9 个文件：Syntax/Subtyping/Typing/Semantics/Contract/Companion/ProofSoundness/
TypeSoundness/Examples.Filter。`ProofSoundness` 证明小关系 `Derives` 对语义
有效性 `Valid` 健全；`TypeSoundness` 给类型健全性。**明示声明**：这不覆盖 Rust
实现里的实际证明搜索过程（「A full proof-search implementation is out of scope」）
——即形式化证明的是抽象核心语义契约，与实现之间无提取/反射桥梁。`.lake/build`
产物存在（历史上构建过），本次未重跑 `lake build`。

## 6. 实测结论（2026-12-11，release 二进制）

| 验证项 | 结果 |
|---|---|
| hello 端到端（emit → backend → node） | ✅ 输出 `hello` |
| large-interpreter（11 文件多模块） | ✅ check 通过 |
| calculator/sorting/traits/mutual/inventory/text-io + rich 的 expression-parser/geometry/ledger/stack-vm | ✅ 共 12 工程通过 |
| nat-induction/linear-arithmetic/irrational-power 示例 | ✅ |
| adt-induction 示例 | ❌ `E-CANNOT-PROVE`（∀ listLength-append 目标，line 5） |
| context-filter 示例 | ❌ 1 错误（同根） |
| context-tour 示例（旗舰上下文演示） | ❌ 3 错误：trait 后件 `n ∈ pinned` 报 `E-IN-UNSUPPORTED`（∈ 缺名字解析上下文）、`PinnedBox.pin` 后件不可证、`∴ k ∈ pinned` 不可证 |
| rich/sales-pipeline | ❌ 6 错误：lambda 体内 `$1` 报 `E-PARAM-REF-OUTSIDE-CONTRACT` |
| rich/theorem-kit | ❌ 3 错误 `E-CANNOT-PROVE` |
| rich/turnstile | ❌ 4 错误：`$1/$2` 越界于契约 |
| 健全性门禁 `tests/soundness/soundness-false-eq` | ✅ 正确拒绝假命题（exit 1） |
| `axioms stdlib / foundations` | 2 / 75 |
| `profiles foundations` | 0 违规（6 个 kernel 模块） |
| `diverges stdlib` / `io-contracts stdlib` | 2（forever/whileIO）/ 0 |
| 前端单元测试 | 64 lib 测试全过；集成测试除 obligation_cache 外通过 |
| **`obligation_cache` 测试** | ❌ `duplicate_assertions_hit_the_obligation_cache` 在 line 42 panic |
| **LSP 构建** | ❌ 8 个编译错误（见 §7） |
| `cargo fmt --check` | ❌ 有 diff（config.rs/lexer.rs 等） |
| 完整 conformance 378 例 | 未跑完（历史记录 700–830s 通过，但早于当前工作区状态） |
| clippy / Lean lake build / mini2 性能 | 未验证（clippy 进程被中断；mini2 全量约 19 分钟量级） |

注：18 个示例工程中 13 通过、5 失败（adt-induction、context-filter、context-tour、
sales-pipeline、theorem-kit、turnstile 中除其一不计入同一集合口径——以逐个 check
结果为准：通过 13、失败 5 .另 large-interpreter 通过）。直接 `check stdlib` 报
`E-ROOT-NOT-TRUSTED` 是设计使然（须以 mount 名 `stdlib` 挂载才受信），非缺陷。

## 7. 当前最重要的问题（按优先级）

### P0：LSP 无法编译（接口漂移未同步）
前端新增了 `lower()` 第 8 参数（kernel 模块列表）、`Ast::defs/set_defs`、
`FunAst::is_diverges`、`StmtAst::Strategy::occurrence`、命题 `In/HasCode/ExistsUnique`
后，`subl-lsp/src/analysis.rs` 与 `incremental.rs` 未跟随：8 个错误导致整个
workspace 测试与 CI（fmt/clippy/test）无法通过。修复点明确、机械。

### P0：工作区大面积未提交
HEAD 为 `39c4578`；当前约 120 项变更未提交（32 修改 + 约 90 未跟踪），包含**整个
`foundations/`、`stdlib/io.subl`、`config.rs`、`strategy.rs`、多个新规范文档与
conformance 用例**。这批资产只存在于本机工作区，丢失风险高，且让「已验证」结论
难以复现到干净 checkout。

### P0：示例回归（5/18 失败）
根因集中在近期改动面：`∈` 在 trait 后件位置缺名字解析上下文（新 `PropAst::In`
降级路径不完整）、lambda 内 `$1` 语义与示例预期脱节、ADT 结构归纳对
`∀ xs ys. listLength(append …)` 这类目标失效。旗舰示例 context-tour 与
adt-induction 同时挂掉，直接削弱项目对外演示与文档可信度。

### P1：文档漂移（多处自相矛盾）
- README「341 个 conformance」vs 实际 378；PROVER.md 称 ADT 归纳与容器长度定理
  已无 axiom 证明 vs HANDOFF §5 称 `induct_prove` 只认 `∀@P`、`case_values` 对
  泛型 `List[T]` 返回空——**两者不可同真**，且 adt-induction 示例现失败支持后者。
- STATUS.md 的 mini2「~57× 性能回归、1,151,239 ms」vs SOUNDNESS.md 后段「形状预筛
  后 mini2 恢复 8,053 ms」：同仓两份快照结论相反，未标注先后/取代关系。
- LSP.md 补全片段仍列已删除的 `forward/backward/resolution/peano`。
- PROGRESS.md 多处「完整 conformance 通过」为健全性修复前的时间戳结论，
  SOUNDNESS.md 已声明修复后须重做逐条证明——全仓 grep 到的「通过」需带日期看待。

### P1：证明器性能悬崖未根治
事实匹配仍是逐事实扫描 + 交错 ∀ 重试；尾部 ∀ 匹配器（子集消去）因拖慢约 5× 被
`ENABLE_TRAILING_FORALL = false` 关闭，代价是 `subsetTrans`、集合分配律等定理
无法入库。golden 对比的 after10/after11 两轮因 mini2 超时作废，after9 之后的
证明器路径尚无完整纯增强对比（HANDOFF §2 自述）。建议：事实按谓词头/结论形状
索引、匹配尝试次数纳入预算、尾部 ∀ 在硬截止下重启。

### P1：ADT 归纳是 List 契约 16 条 axiom 的根因
HANDOFF §5 已定位五步：`cases_prove` 按 `UnionDef` 枚举构造子、递归构造子注入
归纳假设、`case_values` 支持泛型 `List[T]`、`∈ Nil` 类型推断回退、泛型函数返回
类型事实。做完这些，`list.subl` 的 16 条体内 axiom 才能换成真证明，
`first/last/get` 契约（依赖 L1–L5）才能补上。

### P2：健全性治理的未竟事项
- 健全性事故（`inst` 旧回退曾可证 `myEmpty() = mySingleton(myEmpty())`）已修复并
  有门禁，但遗留 `SUBL_UNSOUND_INST_FALLBACK=1` 不健全兼容模式——建议隔离或删除，
  并在 CI 中固定健全模式跑门禁与完整 conformance 后再宣称定理库完成。
- `axioms` 审计看不见体内 axiom：应扩展审计到函数体内 `axiom` 语句并对 List 的
  UNPROVEN 块报警/计数，让审计数字可信。
- 无 proof term：证明只以布尔结果 + 部分 Farkas 证书存在，Lean 形式化与 Rust
  证明器之间无桥；长期应考虑证书检查器（尤其算术证书）或反射式验证。

### P2：结构性债务
- `lower.rs` 14.4k 行单文件 + `prove2.rs` 9.9k 行：类型检查、契约、证明调度、
  策略分发全耦合，LSP 漂移正是其代价的缩影。建议按职责拆分（types/traits/
  contracts/strategies 分发）。
- 证明器大量 `thread_local!` 全局状态（DEFS、缓存、预算、NAT_RETURNING）：
  单线程编译路径下可用，但与 LSP 增量、多项目同进程编译相冲，属脆弱设计。
- `obligation_cache` 集成测试失败（缓存命中断言不满足），与 LSP 未接
  `invalidate_span` 同属「义务图已建、消费方未接线」状态。

## 8. 亮点（项目真正硬核之处）

1. **设计先行且自洽**：D-001–D-021 决策日志锁定「纯+总+不可变、IO 承载效果、
   trait=结构化+词法+见证、refinement 只作用稳定类型、证明片段一阶」模型；
   规范、语法 EBNF、Wiki 三层齐全且多处与实现互证。
2. **真端到端**：hello、large-interpreter 及 12 个示例经前端→IR→JS→node 实跑通过；
   IR 确定性字节 + CRC + schema 指纹的工程纪律扎实。
3. **证明器货真价实**：三引擎 + Farkas 证书 + Nat/ADT 归纳 + 存在见证；
   边界诚实（非线性/任意递归归纳明确失败且有负例固化），不画饼。
4. **foundations 的雄心与诚实**：从 ZFC 公理一路证到 ℝ 指数与目标定理，
   kernel profile 隔离，B2/Skolem 化等妥协逐条记录在案而非掩盖。
5. **健全性文化**：发现不健全回退后删除该路径、补门禁、记录 383→378 条待重证，
   SOUNDNESS.md 是全仓质量最高的文档之一。
6. **审计工具意识**：`axioms/profiles/diverges/io-contracts` 四个审计命令 +
   golden 纯增强判据 + 378 例正负 conformance（错误码精确匹配）。

## 9. 建议路线（顺序即优先级）

1. 修 LSP 8 错误 + `cargo fmt`，让 workspace 测试可跑；修 obligation_cache 测试。
2. 提交/整理约 120 项未提交改动（至少 foundations 与新规范先入库）。
3. 修 5 个失败示例：补 `∈` 降级的 lowering 上下文、明确 `$1` 在 lambda 内的
   语义并对齐示例、恢复 adt-induction 的 ∀ 归纳目标。
4. 文档对账：给 STATUS/HANDOFF/PROGRESS/PROVER 对齐时间戳与结论，修正 341→378、
   LSP 片段旧策略名、ADT 归纳声称与实际差距。
5. 跑完整 conformance（健全模式，release）并以其结果替换一切历史性「通过」声称；
   golden 对比补齐 after9 之后路径。
6. 证明器性能：事实索引 + 匹配预算；尾部 ∀ 带硬截止重启，补集合疏疏定理入库。
7. 攻 ADT 归纳五步（HANDOFF §5），把 List 16 条 axiom 逐条换成证明；
   扩展 `axioms` 审计覆盖体内 axiom。
8. 移除/隔离 `SUBL_UNSOUND_INST_FALLBACK`；CI 固定健全门禁。

## 10. 关键文件索引

| 主题 | 路径 |
|---|---|
| 语言总规范 | `docs/spec/README.md`、`docs/spec/grammar.ebnf`、`docs/spec/decisions.md` |
| 进度/交接/健全性 | `docs/spec/PROGRESS.md`、`docs/spec/HANDOFF.md`、`docs/spec/SOUNDNESS.md`、`docs/spec/STATUS.md` |
| 证明器 | `docs/spec/PROVER.md`、`docs/spec/STRATEGIES.md`、`crates/subl-frontend/src/prove.rs`、`prove2.rs`、`prove2/engines.rs`、`strategy.rs` |
| 基础库 | `docs/spec/FOUNDATIONS.md`、`foundations/`（zfc→omega→int→rat→real→parity→目标定理） |
| 管线 | `crates/subl-ir/src/{container,hir,types,proof,syntax}.rs`、`crates/subl-frontend/src/{project,lower,terminate}.rs`、`crates/subl-backend-js/src/lib.rs` |
| LSP | `crates/subl-lsp/src/server.rs`、`docs/spec/LSP.md`（注：当前不可编译） |
| 形式化 | `formal/proofs/Sublimation/{Syntax,Subtyping,Typing,Semantics,Contract,Companion,ProofSoundness,TypeSoundness}.lean` |
| 测试 | `tests/conformance/cases/`（378）、`tests/soundness/`、`crates/*/tests/` |
