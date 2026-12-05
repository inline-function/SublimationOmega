# 上下文系统（简洁核心）

## 1. 前置条件与后置条件

契约：

```text
f : (T*)<pre> => U<post>
```

- `pre`：调用前必须成立。
- `post`：调用后必须成立。
- `$` 是返回值内联引用。
- `$n` 是第 n 个参数内联引用。

Lean 中：

```lean
structure Contract where
  pre : List Expr → Prop
  post : List Expr → Expr → Prop
```

`Contract.Satisfies f c` 表示函数 `f` 满足契约 `c`：

```text
∀ args. c.pre args → c.post args (f args)
```

调用点前置/后置规则：

```text
Satisfies f c    c.pre args
----------------------------
c.post args (f args)
```

Lean 定理：`Contract.call_site_pre_post`。

## 2. 内联引用

```lean
inductive Ref | ret | param : Nat → Ref

def inlineEnv (args : List Expr) (result : Expr) : Ref → Expr
  | .ret => result
  | .param n => args.getD n .unitLit
```

- `$` 对应 `Ref.ret`。
- `$n` 对应 `Ref.param n`。
- `Contract.instantiate P args result` 把 schema 中的 `$`/`$n` 绑定到调用点。
- `Contract.inline_ret` 与 `Contract.inline_param` 是定义等式。

## 3. 伴生命题

伴生命题是参数列表与结果的谓词：

```lean
structure Companion where
  holds : List Expr → Expr → Prop
```

对函数值 `f` 与其契约 `c`：

```lean
def funCompanion (f : List Expr → Expr) (c : Contract) : Companion :=
  { holds := fun args r => r = f args ∧ c.post args r }
```

关键引理：

```text
(funCompanion f c).holds args r → c.post args r
(funCompanion f c).holds args r → r = f args
```

Lean 定理：`Companion.function_companion_post`、`Companion.function_companion_result`。

## 4. 匿名函数伴生名 `$filter`

直接传给容器方法的 lambda 生成 `$<method>` 伴生名。核心表示：

```lean
def lambdaCompanion (body : Expr → Prop) : Companion :=
  { holds := fun args _ =>
      match args with
      | [x] => body x
      | _ => False }

def filterCompanion := lambdaCompanion
```

事实：

```text
$filter<x> ↔ body(x)
```

Lean 定理：`Companion.filter_companion_iff`、`Companion.lambda_companion_iff`。

## 5. 谓词桥

对于 Bool 返回值函数值：

```text
f<args> ↔ (f(args) = True)
```

核心定义：

```lean
def boolCompanion (f : Expr → Expr) : Companion :=
  { holds := fun args _ =>
      match args with
      | [x] => f x = .boolLit true
      | _ => False }
```

Lean 定理：`Companion.predicate_bridge`。

## 6. 别名

```text
var g = f
```

伴生等价：

```text
g<x> ↔ f<x>
```

Lean 中：

```lean
def Alias (g f : Expr → Expr) : Prop := ∀ x, g x = f x

theorem alias_companion_iff ...
```

Lean 定理：`Companion.alias_companion_iff`。

## 7. lambda 定义等式

匿名函数伴生名与 lambda body 的定义等式：

```text
$filter(e) = body(e)
```

Lean 中：

```lean
def lambdaBody (body : Expr → Expr) (x : Expr) : Expr := body x

theorem lambda_def_eq (body : Expr → Expr) (x : Expr) :
    lambdaBody body x = body x
```

用于 beta/等式替换。

## 8. 可证关系（最小片段）

```text
Derives Ax Γ φ
```

Lean 的 `ProofSystem.Derives` 包含：

- 假设 `hyp`
- 受信公理 `ax`
- 蕴含消去 `mp`
- 合取引入/消去
- `↔` 双向消去

完整的证明搜索（Nat 归纳、ADT 归纳、线性算术、`∀`/`∃` 规则等）**推迟**。

## 9. 受信公理

```text
axiom φ
```

把 `φ` 加入 `Ax : Prop → Prop`。可证关系中的公理规则：

```text
Ax φ
--------------
Derives Ax Γ φ
```

受信公理集合是显式参数，不在核心中假设为空。

## 10. 证明系统健全性

```text
Sound Ax -> Derives Ax Γ φ -> Valid Ax Γ φ
```

Lean 定义：

```lean
def Valid (Ax : Prop → Prop) (Γ : List Prop) (φ : Prop) : Prop :=
  (∀ ψ, ψ ∈ Γ → ψ) → (∀ ψ, Ax ψ → ψ) → φ
```

定理：

```lean
theorem derives_sound (h : Derives Ax Γ φ) : Valid Ax Γ φ
```

即 `ProofSystem.derives_sound` / `ProofSystem.proof_soundness`。

## 11. 容器后件

代表例子 `ListNat` filter 给出：

- 成员关系：`n ∈ filter p xs ↔ n ∈ xs ∧ p n = true`
- 长度不增：`(filter p xs).length ≤ xs.length`
- `$filter` 伴生等价
- 别名伴生等价

Lean 文件：`Sublimation/Examples/Filter.lean`。

`map`、`append`、`reverse`、`take`、`drop` 的容器后件**推迟**到完整 v1。