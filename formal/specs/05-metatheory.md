# 元理论与例子（简洁核心）

## 1. 类型健全性

### Canonical forms

核心证明以下 canonical forms：

- 值具有箭头类型 ⇒ 该值是 lambda。
- 值具有 `Bool` 类型 ⇒ 该值是 `true` 或 `false`。
- 值具有 `ListNat` 类型 ⇒ 该值是 `nil` 或 `cons`。
- 值不可能具有 `Nothing` 类型。

Lean 定理：

```text
canonical_arrow
canonical_bool
canonical_list
value_not_nothing
```

### 进度

```text
Γ = []  ∧  Γ ⊢ e : T  ⇒  IsVal e ∨ ∃ e'. e ⟶ e'
```

Lean 定理：`progress`（由 `progress_aux` 得到）。

### 保持

```text
Γ ⊢ e : T  ∧  e ⟶ e'  ⇒  Γ ⊢ e' : T
```

Lean 定理：`preservation`。

关键辅助引理：

```text
lam_arrow_inv
cons_typing_inv_aux
substTop_typing
substTwo_typing
```

### 多步与健全性

```text
Γ ⊢ e : T  ∧  e ⟶* e'  ⇒  Γ ⊢ e' : T
```

Lean 定理：`preservation_steps`。

封闭良类型表达式不会 stuck：

```text
Γ = []  ∧  Γ ⊢ e : T  ⇒  ¬ Stuck e
```

Lean 定理：`type_soundness`。

以上均在 `Sublimation/TypeSoundness.lean` 中，**无 `sorry`**。

## 2. 证明系统健全性

```text
Sound Ax -> Derives Ax Γ φ -> Valid Ax Γ φ
```

Lean 中 `Sound Ax` 具体化为：

```text
∀ ψ, Ax ψ → ψ
```

`Valid Ax Γ φ` 定义为：

```text
(∀ ψ, ψ ∈ Γ → ψ) → (∀ ψ, Ax ψ → ψ) → φ
```

定理：

```text
ProofSystem.derives_sound
ProofSystem.proof_soundness
```

均在 `Sublimation/ProofSoundness.lean` 中，**无 `sorry`**。

`Derives` 是最小片段；完整证明搜索算法、算术 oracle 与归纳规则**推迟**。

## 3. 上下文系统健全性

核心不证明完整 `Derives` 的完备性，而是证明各语义组件的关键等式/蕴含：

- 函数伴生 ⇒ 后置条件：`Companion.function_companion_post`
- `$filter<x> ↔ body(x)`：`Companion.filter_companion_iff`
- 谓词桥：`Companion.predicate_bridge`
- 别名伴生等价：`Companion.alias_companion_iff`
- lambda 定义等式：`Companion.lambda_def_eq`
- 调用点前置/后置：`Contract.call_site_pre_post`、`Contract.call_site_schema_rule`

这些定理均无 `sorry`。

## 4. 代表例子

`Sublimation/Examples/Filter.lean`：

- `filterNat`：`ListNat` 上的可执行 filter。
- `mem_filterNat`：成员关系。
- `length_filterNat_le`：长度不增。
- `filterNonZero`：非零元素 filter。
- `mem_filterNonZero`、`length_filterNonZero_le`。
- `filterPost` 与 `filter_satisfies_post`：契约式后置条件。
- `filter_companion_nonzero`：`$filter` 伴生事实。
- `filter_lambda_def_eq`：lambda 定义等式。
- `alias_predicate_companion`：别名伴生等价。

## 5. 明确不做

- 证明器搜索算法的完备性
- 内核级 proof term
- 真实 IO/并发运行时
- trait/泛型/union/IO 的完整类型健全性
- 算术 oracle 与线性算术判定
- ZFC

## 6. 验收

- `lake build` 成功
- 核心类型健全性无 `sorry`
- 证明系统健全性无 `sorry`
- 上下文系统关键语义引理无 `sorry`
- 代表例子通过

## 7. 受信公理

核心中唯一的“受信”输入是证明系统的 `Ax : Prop → Prop` 参数；它不参与 typing，也不影响类型健全性。`Sound Ax` 是证明系统健全性定理的显式前提。

本简洁核心**没有**在 Lean 中使用 `axiom` 声明来隐藏证明；所有 `axiom`/`sorry` 均未出现于核心模块。