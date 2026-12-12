# 一个“什么都不懂”的用户第一次使用 Sublimation Omega

> 实验日期：2026-12-07  
> 执行者：一个被要求只读 `wiki/` 和 `stdlib/` 的 subagent  
> 记录者：维护者  
> 代码位置：`lasatong/cosplayUser/`

## 1. 实验设置

这次不是功能验收，而是一次黑盒用户审计。

Subagent 被要求：

- 只读 `wiki/` 和 `stdlib/`
- 禁止读 `crates/`、`examples/`、`docs/`、`tests/`、`README.md`、`Cargo.toml`、git 历史
- 只把代码写进 `lasatong/cosplayUser/`
- 不修改其他目录，不 commit
- 扮演一个刚发现这门语言的普通用户，而不是 AI/测试工具
- 遇到不会的语法先查 wiki/stdlib；仍不会则停下来问维护者，维护者只做 100–300 字的用户级回答

五个项目由 subagent 自己选择；每个项目完成后汇报下一个方向，避免同质化。

## 2. 五个项目

| 项目 | 领域 | `.subl` 行数 | 结果 |
|---|---|---:|---|
| Omega Numera | 任意精度大数、数论、常数、RSA/DH | 3034 | `check/emit/build/node` 全过；self-check 17/17；约 18.8s |
| Omega Gambit | 国际象棋引擎、perft、alpha-beta | 2552 | perft 1–4 = `20 / 400 / 8902 / 197281`；规则 12/12；自检 6/6 |
| Omega Loom | 乐理、和声、四声部对位、谱面 | 2501 | 规则 19/19；4 个谱例 PASS；自检 6/6 |
| Omega Forge | 版本约束、依赖求解、lockfile、构建图 | 2400 | 测试 24/24；lock 验证 PASS；自检 6/6 |
| Omega Foundations | 分层公理体系、实数/无理数/幂 | 343 | L0/L1 字面 `∃` 通过；L2 证明 MyNat 6 条定律；MyInt/MyRat 被证明器边界卡住 |
| **合计** | | **约 10,830** | |

这不是“五个小游戏”。前四个都实际编译、构建、运行，并且有可复现的数值/测试对照。第五个没有硬凑 5000 行，而是停在真实边界上。

## 3. 第一印象

Subagent 的原话：

> 今天只带了 `wiki/` 和 `stdlib/` 两份地图，走进 Sublimation Omega。Wiki 写得很克制：能跑的特性才写“已支持”，不行的直接进“当前限制”。我喜欢这种态度，至少不会让我对着过时文档怀疑人生。
>
> 第一眼看上去，这门语言像 OCaml / Kotlin / Lean 的混合体：`fun`、结构体、联合类型、`when`、trait、尾随 lambda，以及可以写进源码的 `axiom` / `∴` / `#ring`。但真正动手后，最先咬我的不是类型系统，而是**换行**。

它认为最顺手的是：

- ADT + `when`
- 契约 `fun f(n)<n > 0>: Nat<n + 1 > 0>`
- `axiom` / `∴` / `#ring` / `#linarith` / `#peano`
- 目录即模块、`mount`
- stdlib 的 `List` / `Pair` / `Result` / `Option` / `Set`

最反直觉的是：

- 排版规则严格：`->` 后、`if (cond)` 后不能裸换行
- 跨模块必须写全限定名
- `/` 默认是 `Rat`
- 停机检查只认结构递减
- 没有尾调用优化，深递归会爆栈

## 4. 问题流水（按类别）

完整编号见 `lasatong/cosplayUser/questions.md`（Q1–Q48）。下面是高价值问题。

> 这一节记录的是**审计当时**的行为；其中诊断、`#simp` 展开、`#peano` 自定义 ADT、通用谓词归纳等已在第 7 节修复。

### 4.1 排版与语法

- **`->` 后不能裸换行**：`is Cons(...) ->` 下一行写表达式会 `E-PARSE-EXPECTED-EXPR`。
- **`if (cond)` 后不能裸换行**：必须 `if (cond) {` 或同一行给表达式。
- **`&&` / `||` 不能随便挂行尾**。
- **`-> { ... }` 是零参 lambda，不是语句块**；需要块时用 `:>` 或块函数体。
- **`List<Str>` 不合法**，必须 `List[Str]`。
- **显式 `∃` 见证语法没有文档**：
  ```subl
  ∃ x = mySqrt2(), y = mySqrt2(), z = myR() . ...
  ```
  它是独立语句，不能写成 `∴ ∃ ...`。这个语法最终是维护者提示后才找到的。
- **保留字列表不完整**：`run`、`root`、`package` 等不能当变量/字段/模块名；wiki 没有集中列出。
- **没有逻辑非 `!`**：只能写 `== False` 或自定义 `boolNot`。

### 4.2 类型、契约与 IO

- **`var x = a / 2` 可能推成 `Rat`**；需要显式 `Nat` 注解或整除辅助函数。
- **`Nat` 传给期望 `List[Nat]` 的函数**时，错误位置可能指向 `if`，而不是实参。
- **没有 `else` 的 `if` 不能返回 `IO[Null]`**。
- **块里连续多个 IO 只有最后一个执行**，会触发 `W-UNUSED-IO`；必须用 `do`。
- **谓词不能直接当命题**：`myRational(x)` 解析失败，只能编码成 `myRational(x): Nat` 再写 `= 1`。
- **自定义类型的存在量词不能自动构造见证**；必须用显式 `∃ x = ... . P`。

### 4.3 递归与终止

- **`n / 2` 不算结构递减**：平方求幂、欧几里得、Miller–Rabin 都被停机检查拒绝；只能加 `fuel`。
- **`normalize(xs)` 的结果不算 `xs` 的结构子项**：递归必须直接对输入列表做。
- **经辅助函数形成的互递归不被接受**：`subBorrow → subOneLimb → subBorrow` 会被拒。
- **没有尾调用优化**：约一万层递归会 `RangeError: Maximum call stack size exceeded`。

### 4.4 容器与运行时

- **空构造子不能用 `==` 比较**：`i.quality == Perfect` 编译通过但结果悄悄错；必须用 `when` 模式匹配。这是最危险的问题之一。
- **持久列表复制有成本**：棋类搜索/大数运算会放大。
- **没有 `%`、一元负号、字符下标、字符串插值**；文本解析类项目要刻意避开。

### 4.5 证明器

- **全局 `axiom` 不能直接当 `∵` 的定理形式**：`∵ ∀ m. ... , ... ∴ ...` 会 `E-THEOREM-NOT-FOUND`。普通公理要用 `∵ 前提 ∴ 结论`。
- **`#ring` 不证明不等式**：`#ring[n ≥ 1]` 失败，应该用 `#linarith`。
- **`#simp` 不展开自定义递归函数**：`myAdd(n, Zero)` 不会化成 `n`。
- **`#peano` 只面向内置 `Nat`**，不对自定义 ADT 做结构归纳。
- **`∀@P` 只支持 nullary 命题参数**，不能表达 `P(n)` 的通用 Peano 归纳。
- **具体归纳公式可用**：
  ```subl
  ∵ (base ∧ (∀ n. P(n) → P(Succ(n)))) → ∀ n. P(n),
    base, step
  ∴ ∀ n. P(n)
  ```
  但每条定律都要手写 base/step 和归纳公式。
- **多变量/函数项公理实例化不可靠**：全称幂组合规则只能退化成具体实例公理。

## 5. 第五项：Omega Foundations 的真实边界

这是本次实践最重要的部分。

### 5.1 已完成

- **L0**：高层公理 + 字面 `∃` 见证，`check` 通过。
- **L1**：把 `myPow(r, sqrt2, two)` 从公理替换成幂组合规则实例，`derivePowR` 通过。
- **L2**：定义 `MyNat` / `MyInt` / `MyRat` / `MyReal`；`mySqrt2Cut` 从占位 `False` 改成“平方小于 2”的定义。
- **MyNat 六条定律**用具体归纳公式真实证明：
  - `myAddZero`
  - `myMulZero`
  - `myAddAssoc`
  - `myAddComm`
  - `myMulAddDistrib`
  - `myMulAssoc`
- 删公理测试：
  - 删 L0 的 `myPow(r,sqrt2,two)` → `E-CANNOT-PROVE: 存在见证不满足命题`
  - 删 L1 的规则实例 → `derivePowR` 与分支失败
  - 删 L2 的归纳前提 → `E-THEOREM-NOT-FOUND`

### 5.2 卡点

```text
MyInt:
∴ ∀ a. (a : MyInt) → myIntAdd(a, myIntZero()) = a
E-CANNOT-PROVE

MyRat:
∴ ∀ a. (a : MyRat) → myRatEq(a, a) = True
E-CANNOT-PROVE
```

原因不是数学公理不够，而是证明器：

1. 不展开 `myIntAdd` / `myRatEq` 的定义；
2. 不按 `MyInt` 的 `sign` / `mag` 字段分类；
3. 不会自动把具体归纳公式应用到目标；
4. （审计当时）不能表达通用 `P(n)` 归纳；现在 `∀@P. P(t)` + `#induct` 已支持；
5. 自定义类型的存在量词只能显式给见证，不能自动搜索。

### 5.3 结论

```text
证明可信基：base + L0/L1 高层公理 + 规则实例
定义层：MyNat/MyInt/MyRat/MyReal 已写出
已证明：MyNat 六条基础定律
未证明：MyInt/MyRat 代数定律、sqrt2 cut 性质、sqrt2 无理性、无限下降
```

用 subagent 的原话：

> L0/L1 很爽：第一次看到“r^sqrt2=2”从幂规则实例推出来，而不是直接 axiom。L2 很挫败：#simp 连 `myAdd(n,Z)=n` 都不肯展开，所有关于奇偶性的证明都无从谈起。这个项目的价值可能正在于把“哪里需要公理、哪里能下沉、哪里被证明器卡住”写清楚。

它还说过：

> 这不是“再写几百行就能过”的问题，而是证明器能力边界。继续堆 `MyRat` 运算代码不会让归纳/展开出现。

这与用户最初的判断一致：  
**不是“证明器完全不行”，也不是“公理体系不够”，而是当前证明器缺少定义展开、ADT 归纳/分类和通用谓词归纳。**

## 6. 最常卡住的十件事

> 审计当时的榜单；第 7 节已修复其中第 6、7、9、10 项相关内容。

1. `->` / `if` 后不能裸换行
2. `-> { ... }` 被当成 lambda，需要 `:>` 或块函数体
3. 空构造子不能用 `==` 比较，必须 `when`
4. `n / 2` 不算结构递减，需要 `fuel`
5. 辅助函数互递归被停机检查拒绝
6. 没有尾调用优化，深递归爆栈
7. `var x = a / 2` 推成 `Rat`
8. 谓词不能直接当命题，必须 `= 1` 编码
9. `#simp` 不展开自定义递归函数
10. 通用 `P(n)` 归纳不可表达，只能手写具体归纳公式

## 7. 修复进展（P1 / P2 / P3）

审计之后先落地了诊断、证明器和语言/运行时三类改动：

### P1 诊断

- `->`、`if (条件)`、`&&` / `||` 后换行时，`E-PARSE-EXPECTED-EXPR` 现在附带具体修法。
- 函数实参类型错误现在指向实参本身，而不是外层调用或 `if`。
- `#simp` / `#peano` / `#ring` / `#linarith` / `#cases` / `#auto` 失败时给出下一步建议。
- `∀@P. P(t)` 现在可以直接书写；`P(t)` 会按谓词参数实例化，配合 `#induct` 使用。

### P2 证明器

- `#simp` 现在会展开当前作用域里的函数定义（包括 `when` 分支）。
- `#peano` 对自定义 ADT 做结构归纳：`∀ n. add(n, Zero) = n` 可直接通过。
- `#cases` 对结构体 / ADT 分情况，`Bool` 字段拆成 `True` / `False`，并加入字段投影等式。
- 定义展开支持同余：`S(x) = S(y)` 可由 `x = y` 关闭。
- 自定义类型的存在见证会按构造子搜索：`∃ b. (b : Box) ∧ b.n = 3` 现在可自动找到 `Box(3)`。
- 量化公理可以通过 `∵ F, 前提 ∴ C` 实例化；未证明的 `@theorem` 仍然不能被引用。
- 通用谓词归纳：`∀@P. base → step → ∀ n. P(n)` 可以书写；`#induct[...]` 会把 `P(t)` 实例化成目标谓词，证明 base/step 后接受结论。

### P3 语言 / 运行时

- 新增 `!p` 逻辑非。
- 新增 `a % b` 取模（`Nat` / `Int`）。
- 新增一元负号 `-x`（`Int`，`Rat` 操作数保持 `Rat`）。
- 新增字符串下标 `s[i]`（需要挂载 stdlib，后端提供 `strCharAt`）。
- 后端对自尾递归函数生成 `while (true)` 循环；`sumTail(200000, 0)` 不再爆栈。
- wiki 增补保留字表与运算符表。

回归测试：

```text
crates/subl-frontend/tests/p123_features.rs   (11 tests)
crates/subl-backend-js/tests/e2e.rs           (TCO end-to-end)
```

## 8. 建议优先级

### P0：文档

- ✅ 增加“显式 `∃` 见证语句”语法说明。
- ✅ 集中列出保留字/保留模块名。
- ✅ 用正反例说明 `->`、`if`、`&&` 的换行规则（诊断附注）。
- ✅ 明确 `-> { ... }` 和 `:>` 的区别。
- ✅ 明确 `List[T]` 而不是 `List<T>`。
- ✅ 明确 `/` 默认 `Rat`，以及何时整除。
- ✅ 明确 `do` 的必要性和 `W-UNUSED-IO`。

### P1：诊断与错误信息

- ✅ 解析错误现在指出“这里需要同一行的表达式/块”。
- ✅ 类型错误现在指向真正的实参。
- ✅ `#simp` / `#peano` / `#cases` 失败时给出下一步建议。

### P2：证明器

- ✅ 自定义 ADT 的结构归纳（`#peano`）。
- ✅ 递归函数定义展开/化简（`#simp` 与具体项）。
- ✅ 结构体字段分类（`#cases`）。
- ✅ 通用 `P(n)` 归纳：`∀@P. ... P(t)` 可书写，`#induct` 会按用户声明的归纳公理实例化谓词并证明 base/step。
- ✅ 自定义类型的存在见证搜索（构造子枚举）。
- ✅ 多变量/函数项公理实例化（`∵ F, 前提 ∴ C`）。

### P3：语言/运行时

- ✅ 尾调用优化（JS 后端生成 `while (true)`）。
- ✅ `!` 逻辑非。
- ✅ `%` / 一元负号 / 字符串下标。
- ✅ 更完整的保留字文档。

### P4：标准库

- 把常用容器定律从 `axiom` 占位变成可复用定理。
- 增加 Nat/Int/Rat 基础引理库。
- 为 `List` / `Option` / `Result` / `Set` / `Map` 提供更完整的 laws。

## 9. 复现

```powershell
# 五个项目
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-numera
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-gambit
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-loom
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-forge
cargo run -q -p subl-frontend -- check lasatong/cosplayUser/omega-foundations
```

完整日记、问题、报告：

```text
lasatong/cosplayUser/journal.md
lasatong/cosplayUser/questions.md
lasatong/cosplayUser/report.md
```

第五项分层文档：

```text
lasatong/cosplayUser/omega-foundations/AXIOMS.md
lasatong/cosplayUser/omega-foundations/foundations/l0/layer.md
lasatong/cosplayUser/omega-foundations/foundations/l1/layer.md
lasatong/cosplayUser/omega-foundations/foundations/l2/layer.md
lasatong/cosplayUser/omega-foundations/foundations/l3/layer.md
```

## 10. 一句话总结

> 这门语言已经能写真实规模的程序，也能写契约和具体归纳证明；  
> 但当用户试图把数学基础一路下沉时，证明器会在“自定义 ADT 归纳 + 递归函数展开 + 结构体字段分类”这三堵墙上停住。  
> 这不是靠多写 5000 行公理就能绕过去的，而是下一步最值得补的证明器能力。
## 11. 附：Find the Gold 的证明器修复记录

在 `lasatong/Find the Gold` 的下沉测试中，维护者侧修了以下证明器/语言缺口
（都不是靠项目加公理绕过的）：

1. **构造子类型事实**：`type_prove` 只认字面量类型，`Zero : MyNat`、
   `Succ(Zero) : MyNat` 不可证。现在按 `struct` 声明类型 + union 放宽。
2. **`unify_prop` 结构子句**：`∵ F ∴ A ∨ B` 这类结论是 `∧/∨/→/↔/¬` 时
   实例化永远失败；补上结构性子句。
3. **重写优先级**：具体事实规则先于泛化函数展开；泛化规则只在
   scrutinee 是未知 `Match` 或参数仍是未归约调用/字段投影时等待。
4. **同分支 `if`**：`if c then x else x = x` 直接消去。
5. **自反比较**：`x == x`、`x <= x`、`x >= x` 为真，`x != x`、`x < x`、
   `x > x` 为假。
6. **`true == x`**：`true == x`、`x == true`、`false != x`、`x != false`
   归约为 `x`。
7. **定义上为假的前提**：premise 用定义规则归约后为 `False` 时，蕴含
   直接成立（vacuous），修掉 Bool 合取消去等一类分支。
8. **定义事实保留**：`relevant_facts_for` 不再裁掉函数定义事实。
9. **事实用泛化规则展开**：fact-scan 额外用只含 generic 规则的集合重写
   事实，避免事实自身的规则把它改写成 `True=True`。
10. **蕴含事实后向链**：`fact_instance_prove` 支持 `P → Q` 事实，先把
    `Q` 与目标合一，再递归证明实例化的 `P`。
11. **变量头目标**：`a = b` 这类目标会扫描全部事实；小事实集保留全部
    规则。
12. **自由 Bool 变量分情况**：`#cases[∀a. P(a,b)]` 分支里 `b` 自由时
    继续拆 `b`。
13. **存在见证搜索**：按 `type_prove` 过滤、按事实出现频率排序、跨内层
    量词剪枝已确定的合取项。

仍未解决、需要后续证明器工作的：

- **`#induct` 不消费已证 step 定理**：step 需要手写或增强归纳策略。
- **嵌套归纳**：`even(n) → 2*(n/2)=n` 之类需要在归纳 step 内再分情况。
- **Nat 整除/约分**：`sqrt2` 分母偶数需要 half 与约去 2。
- **Bool→Prop / 任意假前提的 ex falso**：只覆盖定义上为假的前提。
- **cut ↔ opaque `MyReal` 桥**：A1 降级的前提。

当前验证：`main ok`，conformance 0 失败，`p123_features` 24、
`proof_bridge` 14、e2e 3、`subl-frontend` 单元/集成全过。