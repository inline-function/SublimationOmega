# 健全性缺陷记录 / Soundness Defect Record

日期 / Date: 2026-12-11

## 摘要 / Summary

当前证明器在完整 `foundations` 事实集下可以“证明”假命题。已确认的最小反例：

```subl
@theorem
fun bad_inst(): Null<foundations::myEmpty() = foundations::mySingleton(foundations::myEmpty())> {
    #inst[foundations::myEmpty() = foundations::mySingleton(foundations::myEmpty())]
}
```

- `mySingleton(x)` 定义为 `myPair(x, x)`，而 `myEmpty() = myPair(myEmpty(), myEmpty())` 为假。
- 该命题在 `target/sprobe`（仅加载 `foundations/zfc.subl`）中通过 `#inst`、`#apply`、`#decide` 均被判为可证；
- 同一命题用 `#simp` 会正确失败；
- 在只有不透明常量的最小工程（`target/soundprobe`）中 `#inst` 也会正确失败。

结论：缺陷只在加载了 ZFC 公理/定义事实时出现，属于既有证明器路径（`instantiate_prove` / `definitional_prove`）对事实的使用问题，而非新加的 `defset` 代码。

## 已定位的可疑路径 / Suspected Paths

1. `crates/subl-frontend/src/prove2.rs`
   - `instantiate_prove_budgeted` → `inst_prove`（`Forall`、`Eq` 重写、`match_fact_instantiation` 分支）
   - `definitional_prove_depth`（把事实收集为定义性重写规则）
2. `foundations/zfc.subl:29` 的外延性公理：
   `(∀ x. (x : Set) → myMem(x, a) = myMem(x, b)) → a = b`
   证明器可能以不健全的方式把“逐点 Bool 等式”当作已证前提，从而推出任意 `a = b`。

## 影响 / Impact

- 现有“通过”的 conformance 结果不能作为定理库正确性的证据。
- 依赖 `#inst` / `#apply` 的证明（包括新增的 `myRecursorFunctional` / `myRecursorZero` /
  `myRecursorSucc`）需要在修复后重新验证。

## 建议修复 / Recommended Fix

1. 在 `inst_prove` 的 `match_fact_instantiation` 中，对所有非类型前提调用 `inst_prove` 时必须
   使用同一 `types` 与完整事实集；禁止 `strip_type_premises` 删除绑定变量作用域内的前提。
2. `definitional_prove_depth` 只能把 **闭合**（无自由变量）等式当作重写规则；
   `collect_definitional_rules` 目前可能产生带自由变量/元变量的规则。
3. 为证明器增加“反例门禁”测试：对已知假命题断言 `check` 必须失败，例如
   `myEmpty() = mySingleton(myEmpty())`、`myZero() = mySuccSet(myZero())`。
4. 修复后重跑完整 conformance，并逐条修复因此暴露的证明。

## 修复状态 / Fix Status (2026-12-11)

已在 `crates/subl-frontend/src/prove2.rs` 的 `inst_prove` 中删除不健全的
“单绑定变量回退”分支：

```text
旧分支：把事实体在候选项上实例化，证明“该实例”，然后对原目标返回 true。
后果：可证明任意目标（只要该事实的某个实例可证）。
```

同时给 `match_fact_instantiation` 增加了“外延性形状”守卫：
结论是两个不同绑定变量相等的、前提为量词公式的事实，不再作为反向规则使用。

### 回归门禁 / Regression Gate

新增 conformance 用例 `tests/conformance/cases/soundness-false-eq`，断言：

```subl
#inst[myEmpty() = mySingleton(myEmpty())]    // 必须失败
#decide[myEmpty() = mySingleton(myEmpty())]  // 必须失败
```

验证输出：

```text
Error[E-STRATEGY-FAIL]: 策略 `#inst` 未能证明命题
Error[E-CANNOT-PROVE]: 无法证明后件
Error[E-STRATEGY-FAIL]: 策略 `#decide` 未能证明命题
Error[E-CANNOT-PROVE]: 无法证明后件
```

### 代价 / Consequence

旧库里大量证明依赖了被删除的不健全分支。修复后：

```text
target/recurdev check: exit=1, 383 条错误（关闭相关性筛选后仍是 383）
  foundations/recur.subl:70/71      mySingElim
  foundations/recur.subl:109..112   mySuccZeroNeZero
  foundations/recur.subl:124..133   myNatTransStep
  ...
```

因此“完整 conformance 通过”必须在这些证明逐条重做之后才能重新成立；在此之前
不得宣称定理库完成。

### 兼容模式 / Legacy Compatibility Mode

为了验证修复前的证明脚本，保留了一个**显式开启**的旧行为：

```powershell
$env:SUBL_UNSOUND_INST_FALLBACK = "1"
```

- 默认（未设置）：健全模式，拒绝 `myEmpty() = mySingleton(myEmpty())` 这类假命题。
- 设置后：恢复旧的“单绑定变量回退”，已知不健全，仅用于兼容/对照，
  **不得用于宣称定理库正确**。

### 其他修复 / Related Fix

1. `inst_candidates` 之前对 `Any` 域的绑定变量要求 `type_prove(TypeOf(term, Any))`，
   会把 `myPair(n,n)` 这类复合项过滤掉，导致 `#inst` 无法实例化
   `∀ s. (s : Set) → ...` 形式的事实。现在 `Any` 域直接接受候选（并去重、上限 16）。

2. `inst_prove` 的 `∨` 目标分支之前只尝试证明某个析取项，忽略了“某条量化事实的结论
   就是该析取式”的情形（例如配对消去 `x ∈ {a,b} → x = a ∨ x = b`）。
   现在会先尝试析取项，再走 `match_fact_instantiation` / 蕴含事实。`mySingElim`
   因此可在完整事实集下用健全步骤证明。

### 剩余债务（最新） / Remaining Debt (latest)

```text
dev(sound) exit=1, 378 errors
  recur.subl:107/110  mySuccSelfMem 之后
  recur.subl:126..    myNatTrans 等
  ...
```

`mySingElim` 已修复；其余 378 条仍依赖被删除的旧回退，需要继续增强证明器并逐条重写。

### 回归用例位置 / Regression Location

假命题回归用例移到 `tests/soundness/soundness-false-eq`，不参与
`tests/conformance/cases` 的套件；健全模式下应失败。

### 本轮新增（健全） / This Round (sound)

1. **签名导出的类型事实**：lowering 为每个函数签名生成
   `∀ p…. (p:T) → … → (f(p,…):R)` 事实，解决 `(myPair(n,m) : Set)` 这类
   调用前件无法证明的问题（`probe8` 的 `#apply` 通过）。
2. **`False` 目标的矛盾消解**：上下文中同时有 `p=True`/`p=False` 或 `p`/`¬p`
   即证 `False`。
3. **前提-事实绑定**：`match_fact_instantiation` 用前提匹配原子事实来绑定
   剩余变量（如归纳假设中的 `k2 := k`），避免候选枚举耗尽预算。
4. **`∨` 目标使用量化事实结论**；`inst_candidates` 的 `Any` 域候选修复；
   候选优先已带 `TypeOf` 的变量。

### 里程碑 / Milestone

```text
target/mini2（zfc + set/lemmas + 截断 recur）
  foundations/set/lemmas.subl: 0 errors
  （pairLeft、succSelfMem、zeroNeSuccUnfolded、succMember、noTwoCycle、
    selfMemFalse、mySuccInjective 全部在健全步骤下通过）
  recur.subl 仅剩 myNatTransStep；其余为 mini2 截断导致的 omega 名称错误
```

### 剩余 / Remaining

```text
recur.subl: myNatTransStep（when 验证）、myNatTrans、myZeroMemSucc、
            mySuccMemSucc 及 alias/restriction/recursor 相关证明
上层模块（int/rat/real/parity）尚未在健全模式下检查
完整 sound conformance：尚未运行
第二轮（p<a>、补定理、双语注释）：未开始
```

### 里程碑 / Milestone

```text
target/mini2（zfc + set/lemmas + 截断 recur）
  foundations/set/lemmas.subl: 0 errors
  foundations/recur.subl:      0 errors
  （仅剩 7 条 mini2 截断导致的 omega 名称错误）
```

### 关键 `when` 语义 / `when` Semantics

`when[P] { ... }` 的 `proven` 取决于各分支产生的**共同事实**，并不需要单独证明
条件 `P`。因此分支内用 `#apply[目标]` 产生同一目标事实即可；不要在前面额外
`#inst[P]`（那会引入无法从“定理调用→结论蕴含”导出的目标）。

### 新阻塞：`#induction` 的谓词实例化

`target/mini3`（含 `myNatTrans` 与所需定义）显示唯一真实失败是 `myNatTrans`：

```text
[induct] premises=2 conclusion_match=...
[induct] premise proved=... （未出现）
```

即 `induct_prove` 对 `∀n. n∈ω → ∀k,m. …` 这种“嵌套 ∀”目标：
- 能找到 Ω 的 schema 并实例化；
- 但 `conclusion_matches_goal` / 前提证明路径未真正执行或匹配。

已把条件处的比较对象从固定 `full_body` 改为当前候选 `predicate_body`，
但仍未通过。下一步必须修 `induct_prove` 对嵌套量词目标的匹配与前提证明。

### 前段里程碑（复验）

```text
target/mini2:
  set/lemmas.subl = 0 errors
  recur.subl      = 0 errors（至 myNatTransStep）
```

### 新阻塞：`#induction` 的 base/step 证明

已修复 `induct_prove` 的**结论匹配**（嵌套 ∀ 目标现在能识别并尝试前提）：

```text
[induct] premises=2 conclusion_match=true
[induct] try premise=... myMem(k, Zero) → ...
[induct] premise proved=false
[induct] try premise=... ∀k,m. k∈succ n → ...
[induct] premise proved=false
```

即：schema 实例化与结论匹配已打通；但 base（`k∈0 → …` 空洞性）与 step
（需要 `succ n ∈ ω`、IH、`myNatTransStep` 的联合实例化）仍无法证明。
这是 `myNatTrans`/`myZeroMemSucc`/`mySuccMemSucc` 等的最后共同阻塞。

### 本轮新增 / This Round

1. **δ-展开（定义展开）**：lowering 为每个非 opaque `fun` 注册 δ-规则；
   `match_fact_term` 在匹配前对两侧做定义展开。可把
   `k ∈ mySuccSet(n)` 与 `k ∈ myUnion(myPair(n, a))` 对上。
2. **蕴含前提的 ex falso**：`inst_prove` 的 `Implies` 分支在加入假设
   `p = True` 后，若能（小预算）推出 `p = False`，则直接爆炸。这使
   `k ∈ 0 → …` 这类空洞 base 可证。

### 证据 / Evidence

```text
[induct] try premise=… k ∈ Zero → …
[induct] premise proved=true          ← base 现在可证
[induct] try premise=… ∀k,m. k∈succ n → …
[induct] premise proved=false         ← step 仍失败
target/mini2: set/lemmas 0, recur 0（无回归）
target/sprobe: exit=1（假命题仍被拒绝）
```

### 第二轮预研：`p(args) = True` → `p<args>` 不可直接批量替换

实测把 `myMem(a,b) = True` 批量改写为 `myMem<a,b>`（45 处）后，
`target/mini2` 的 `set/lemmas.subl` 从 0 错误变为 29 错误。

原因：当前语法中 `p<...>` 在**类型后置条件**位置由 `parse_angle_prop`
解析为“多个命题的合取”，并不是 `p(args) = True` 的简写；在命题位置也没有
对应的 `Custom{p,args}` 降级规则。因此 `p<a>` 与 `p(a)=True` 在 IR 上
**不是同一个命题**。

要真正实现用户想要的统一写法，需要：
1. 在命题位置把 `p<args>` 解析为 `Rel(App(p,args), True)`（或统一为
   `Custom`），并让所有证明器/匹配把二者视为同一命题；
2. 再批量迁移并重跑全部证明。

在此之前不做批量转换，避免破坏已验证文件。

### 突破：交错量词事实匹配（旧路径优先 + 独立预算）

实现：`match_fact_instantiation` = 历史路径 `impl(false)`，失败后用**独立 128 预算**
重试交错剥离 `impl(true)`；交错路径把 `∀x.(x:T)` 类型前提收集为**证明义务**
（`type_prove` 或 `inst_prove`），避免不健全地丢弃。

验证（两次独立后台运行）：

```text
target/mini2: set/lemmas.subl = 0, recur.subl = 0
target/mini3: errors = 0        ← myNatTrans 归纳 step 通过
```

即 `myNatTrans` 的归纳 step 已打通，`stepCheck`/`myNatTransAt`/`myNatTrans` 全部通过。

### 代价 / Performance

```text
mini2 单次 check ≈ 1,113,160 ms（约 18.5 分钟）
```

交错重试在大量平铺事实上也会被执行（旧路径失败后），造成显著变慢。
下一步需要为事实建立索引/形状预筛，避免对明显非交错事实做重试，
然后再验证 `target/recurdev` 与完整 conformance。

### 形状预筛（性能修复）

只对 `∀x.(x:T)→∀y...` 形态的事实走交错重试；平铺事实走历史路径且不重试。

验证：

```text
target/mini2: set/lemmas.subl = 0, recur.subl = 0, ms = 8053（约 8 秒）
```

相比无预筛的 ~18.5 分钟，恢复两级数量级。

## 当前状态 / Current Status

- `zfc-foundations` 在加入限制截断引理后通过（673905 ms）。
- 三条 `myRecursor` 行为公理已删除，改为两条图成员公理；`axioms: 75`。
- 递归子三律已在 `target/recurdev` 中通过。
- 完整 conformance 套件运行中；在修复上述缺陷前不宣称完成。