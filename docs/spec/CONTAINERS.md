# 容器命题进度 / Container propositions

> **状态：M1 未完成（UNPROVEN）。**
> 6 个方法契约（`filter/map/append/reverse/take/drop`）共 16 条后件目前仍是
> `stdlib/list.subl` 里的体内 `axiom`，没有证明；`first/last/get` 有意没有契约。
> 梗阻点：证明器没有 ADT（`List = Nil | Cons`）归纳/分类，
> `∀` + 蕴含目标无法闭合。交接与代码地图见 `docs/spec/HANDOFF.md`。

## 已落地（M1 第一部分）

`stdlib/list.subl` 新增：

```subl
fun listNonEmpty[T](xs: List[T]): Bool          // Nil -> False, Cons -> True
fun List[T].first[T](): Result[T, Str]          // = listHead(self)
fun List[T].last[T](): Result[T, Str]           // = listLast(self)
fun List[T].get[T](index: Nat): Result[T, Str]  // = listGet(self, index)

@theorem consNotEmpty(a, t): listNonEmpty(Cons(a, t)) = True
@theorem nilNotEmpty(x):     listNonEmpty(Nil) = False
```

两条引理用 `#simp` 证（定义展开），实测 `target/m1ship` exit=0。
契约（`first` 的后件等）**尚未添加**——它们依赖下面被卡住的归纳引理。

## 已验证可用的归纳形式

```subl
// 单变量归纳，其他变量作为自由变量（推荐）
@theorem
fun lenAppend(xs: List[Nat], ys: List[Nat])
    <…>:
    Null<(listLength(listAppend(xs, ys)) = listLength(xs) + listLength(ys))>
{
    #induction[∀ xs. (xs : List[Nat]) → listLength(listAppend(xs, ys)) = …]
    ∴ (…)
}
```

实测：`target/ind3`（appendNil）、`target/ind4`（ys 自由）都是 exit=0。

## 被卡住的引理（附探针）

```text
L1  listLength(xs) = 0 ↔ listIsEmpty(xs) = True          target/m1a  失败
L2  listNonEmpty(xs) = True ↔ listLength(xs) > 0         target/m1a  失败
L3  listHead(xs) = Ok(h) → h ∈ xs                        target/m1c  失败
    基例 h ∈ Nil 还报 E-CANNOT-INFER（Nil 的类型参数无法推断）
L1' listLength(xs) = 0 → listIsEmpty(xs) = True          target/m1b  失败
```

### 已修好的那一层：Nat 非负性

`linarith_prove` 现在会把 `(x : Nat)` 事实展开为 `0 ≤ x` 约束
（`prove.rs`，只对 `nat_ty` 生效，Int/Rat 不受影响）。
效果：

```text
target/lin1  <(n : Nat) ∧ (1 + n = 0)>: Null<False>   #omega / #decide 都通过
```

这在之前是**不可证**的（求解器把 Nat 当 ℤ，`n = -1` 满足 `1 + n = 0`）。

### 仍然卡住的那一层：应用的非负性

步骤实例 `listLength(Cons(a, t)) = 0 → …` 需要：

```text
1 + listLength(t) = 0   ⇒  矛盾，但需要  0 ≤ listLength(t)
listLength(t) : Nat     ⇒  需要类型事实
```

而**类型事实生成器跳过了泛型函数**（`lower.rs`：`if !sig.type_params.is_empty() { continue; }`），
所以 `listLength`（`[T]` 泛型）没有 `(listLength(x) : Nat)` 事实。

最小复现：

```text
target/ty1  <(t : List[Nat])>: Null<(listLength(t) : Nat)>       失败
target/ty1  <(t : List[Nat])>: Null<(0 <= listLength(t))>        失败
target/lin2 显式 1 + listLength(t) = 0 → False                   失败
```

### 本轮新进展：应用的非负性 + `False = True` 反证

1. `linarith_prove` 现在除了 `(x : Nat)`，还会为**注册过的 Nat 返回函数**的应用补
   `0 ≤ f(args)`（注册表在 `config`，由降级按声明返回类型填充，泛型函数也算）。
   效果（`target/ty1` 由 4 错降到 2 错）：

   ```text
   (0 <= listLength(t))                    #omega  通过
   (listLength(t) : Nat)                   #inst   仍失败（见下）
   ```

2. `inst_prove` 增加反证规则：事实 `e = True` 且 `e` 归约为 `false` ⇒ 矛盾。
   效果（`target/m1h`）：

   ```text
   步骤实例 listIsEmpty(Cons(a,t)) = True → listLength(Cons(a,t)) = 0
     #simp  通过        ← 之前失败
     #inst  仍失败
   ```

### 仍然卡住：没有 ADT 归纳/分类

```text
target/m1i  #simp on ∀ xs. isEmpty(xs)=True → len(xs)=0            失败
target/m1g  #induction 同一目标                                    失败
target/m1e  #cases 同一目标                                        失败
target/ind3/ind4  ∀ 等式目标                                        通过（但走的是回退路径）
```

关键发现：`SUBL_INDUCT_TRACE` 在**通过的** `ind3` 上也没有任何 `[induct]` 输出，
说明 `induct_prove` 只认 `∀@P` schema 事实（库里只有 LEM），**ADT 归纳其实从未真正启用**；
`ind3/ind4` 是 `verify_goal` 回退证出来的 ∀ 等式，而 ∀ 蕴含目标回退证不出来。

下一步（真正的功能缺口）：
让 `induct_prove`/`cases_prove` 直接从 `TypeTable` 的 `union_def` 枚举构造子做分类
（`List[T]` 的 `Nil`/`Cons`），补上归纳假设；`case_values` 目前对泛型 `List` 返回空/失败。

### 下一步（修这一层）

给泛型函数生成可用的返回类型事实。两个选项：

1. 返回类型**不提及类型参数**时（如 `listLength` 返回 `Nat`），生成本身就成立的事实
   `∀x. (x : …) → (f(x) : Nat)`，参数类型里的 `T` 需要处理；
2. 或者让 `type_prove` 支持“按调用签名推导返回类型”（签名表里有 `ret`），
   这对泛型同样有效。

选项 2 更通用，但需要把 `sigs` 传进证明层（目前只有 `types`）。

共同点：**归纳 + 蕴含/双向目标 + 定义展开**组合时失败。
而纯等式归纳（appendNil、append 长度同态）是通的。

另外发现：`examples/proofs/adt-induction` 在**所有**现有二进制上失败
（`main.subl:5`），它用的是 `∀ xs. … ∀ ys. …` 两个绑定变量的归纳形式；
`target/ind2` 同样失败。这说明该示例已过时（文档声称的“ADT 归纳 ✅”
只在“单变量 + 自由参数”形式下成立）。

## 下一步（补完 M1）

1. 修 `induct_prove` 对“蕴含结论”的步骤：把步骤目标
   `P(Cons(a,t))` 分解成“前提 → 结论”，让 `#simp`/`#inst` 在前提假设下工作。
2. 修 `∈` 在 `Nil` 字面量上的类型推断（回退到期望类型 `List[T]`）。
3. 然后补 L1–L5，再给 `first/last/get` 加契约：
   - `∀ h. (h : T) → $ = Ok(h) → h ∈ self`
   - `∀ h. (h : T) → $ = Ok(h) → listNonEmpty(self)`
4. 更新 `examples/proofs/adt-induction` 为单变量形式，恢复“示例即文档”的可信度。