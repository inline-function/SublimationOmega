# 静态语义（简洁核心）

## 1. 上下文

```text
Γ ::= [] | T :: Γ
```

`Γ` 是类型栈；索引 0 为最内层绑定。Lean 中 `Ctx := List Ty`，查找为 `Ctx.lookup`，并带有以下引理：

- `lookup_zero`
- `lookup_succ`
- `lookup_append_lt`
- `lookup_append_ge`
- `lookup_append_remove`
- `lookup_append_remove_two`

这些引理服务于移位（shifting）与替换（substitution）。

## 2. 子类型

judgment：

```text
Γ ⊢ T <: U
```

核心片段中 `Γ` 不影响子类型，因此 Lean 写作 `Sub T U`。

规则：

```text
T <: T

T <: U    U <: V
----------------
T <: V

T <: Any

Nothing <: T

A <: A'    B <: B'
--------------------
(A, B) <: (A', B')

A' <: A    B <: B'
--------------------
(A -> B) <: (A' -> B')
```

最后一条即函数参数逆变、返回值协变。

**不做**：trait 子类型、union 子类型、泛型 variance、`Nat <: Int <: Rat` 等完整数值塔。

Lean 文件：`Sublimation/Subtyping.lean`。其中还提供：

- `Sub.base_inv`：基础类型的超类型只能是自身或 `Nothing`
- `Sub.nothing_inv`：`T <: Nothing` 推出 `T = Nothing`
- `Sub.arrow_inv`：箭头类型的超类型反演
- `Sub.arrow_arrow_inv`：函数子类型反演

## 3. typing

judgment：

```text
Γ ⊢ e : T
```

### 变量与字面量

```text
Γ[n] = T
-----------
Γ ⊢ var n : T

Γ ⊢ n : Nat
Γ ⊢ true : Bool
Γ ⊢ false : Bool
Γ ⊢ () : Unit
```

### 函数

```text
Γ, T ⊢ body : U
-------------------------
Γ ⊢ (\x:T. body) : T -> U

Γ ⊢ f : T -> U    Γ ⊢ a : T
-----------------------------
Γ ⊢ f a : U
```

### 元组、列表、匹配

```text
Γ ⊢ a : A    Γ ⊢ b : B
-------------------------
Γ ⊢ (a, b) : (A, B)

Γ ⊢ nil : ListNat

Γ ⊢ h : Nat    Γ ⊢ t : ListNat
--------------------------------
Γ ⊢ cons h t : ListNat

Γ ⊢ e : ListNat
Γ ⊢ e1 : T
Γ, Nat, ListNat ⊢ e2 : T
--------------------------------
Γ ⊢ matchList e e1 e2 : T
```

`cons` 分支中索引 0 为头（`Nat`），索引 1 为尾（`ListNat`）。

### if / let

```text
Γ ⊢ c : Bool    Γ ⊢ t : T    Γ ⊢ e : T
--------------------------------------
Γ ⊢ if c then t else e : T

Γ ⊢ e : T    Γ, T ⊢ body : U
-----------------------------
Γ ⊢ let x:T = e in body : U
```

### 子类型收窄

```text
Γ ⊢ e : T    T <: U
--------------------
Γ ⊢ e : U
```

Lean 文件：`Sublimation/Typing.lean`。

## 4. 作用域与良构性

核心的良构性要求：

- 所有变量索引在上下文中可解析。
- lambda 与 let 的参数类型是 `Ty`。
- `matchList` 的 cons 分支只使用头（`Nat`）与尾（`ListNat`）两个绑定。
- 子类型只连接 `Ty`，不涉及 trait 约束或泛型 arity。

更完整的声明良构性（struct 字段、union 成员、trait 约束、模式穷尽）**推迟**。

## 5. 移位与替换

为保证应用与列表匹配的动态语义，核心实现了：

- `shiftAux` / `shiftN`：自由变量移位
- `substAux` / `substTop`：单变量替换
- `subst2Aux` / `substTwo`：双变量同时替换（用于 `matchList` 的 cons 分支）

关键 typing 引理：

```text
HasType Γ e T → HasType (Δ ++ Γ) (shiftN |Δ| e) T

HasType Γ s T →
HasType (Δ ++ T :: Γ) body U →
HasType (Δ ++ Γ) (substAux |Δ| s body) U

HasType Γ s0 T0 → HasType Γ s1 T1 →
HasType (T0 :: T1 :: Γ) body U →
HasType Γ (substTwo s0 s1 body) U
```

这些引理是 preservation 的核心前置条件，均未使用 `sorry`。

## 6. 与上下文系统的接口

- typing 只决定表达式的类型，不检查前置/后置条件。
- 契约与伴生命题是独立的语义层，见 `04-context.md`。
- 受信公理不参与 typing，只参与可证关系。