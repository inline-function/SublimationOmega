# 静态语义

静态语义包含：作用域、绑定、声明良构性、typing、子类型、泛型、trait、模式收窄。

## 1. 上下文

```text
Γ ::= ∅ | Γ, x : T | Γ, T <: U | Γ, C
```

- `x : T`：变量绑定。
- `T <: U`：子类型假设。
- `C`：trait 约束/字典。

## 2. 类型

```text
T ::= Nat | Int | Rat | Str | Bool | Null | Any | Nothing
    | (T, U)
    | Named D[T*]
    | Union[T*]
    | (T*) => T
    | (T*)<pre> => T<post>
    | Forall a*. T
    | a
    | Trait D[T*]
    | IO[T]
```

## 3. 子类型

 judgment：

```text
Γ ⊢ T <: U
```

规则：

```text
Γ ⊢ T <: T

Γ ⊢ Nat <: Int      Γ ⊢ Int <: Rat

Γ ⊢ T <: Any
Γ ⊢ Nothing <: T

Γ ⊢ T1 <: U1   Γ ⊢ T2 <: U2
--------------------------------
Γ ⊢ (T1, T2) <: (U1, U2)

Γ ⊢ Ti <: U
--------------------------
Γ ⊢ Union[T1, ..., Tn] <: U

Γ ⊢ T <: Ui
--------------------------
Γ ⊢ T <: Union[U1, ..., Un]

Γ ⊢ U1 <: T1   Γ ⊢ T2 <: U2
--------------------------------
Γ ⊢ (T1) => T2 <: (U1) => U2

Γ ⊢ T <: U
--------------------------
Γ ⊢ IO[T] <: IO[U]

Γ ⊢ Trait D[T*] <: Trait E[U*]      (父 trait)
```

泛型 variance：

- 协变：`T <: U => F[T] <: F[U]`
- 逆变：`U <: T => F[T] <: F[U]`
- 不变：`T <: U` 且 `U <: T`

variance 由字段/成员位置推导。

## 4. typing

 judgment：

```text
Γ ⊢ e : T
```

### 基础

```text
Γ(x) = T
--------------
Γ ⊢ x : T

Γ ⊢ n : Nat
Γ ⊢ s : Str
Γ ⊢ True : Bool
Γ ⊢ False : Bool
Γ ⊢ null : Null
```

### 构造子

```text
Γ ⊢ ei : Ti
----------------------------
Γ ⊢ C(e*) : Named C[T*]
```

### 函数与调用

```text
Γ, x : T ⊢ e : U
----------------------------
Γ ⊢ (x : T) => e : (T) => U

Γ ⊢ f : (T*) => U
Γ ⊢ ei : Ti
----------------------------
Γ ⊢ f(e*) : U
```

契约函数类型在调用时：

- 检查前置条件。
- 注入后置条件。

### if / when

```text
Γ ⊢ c : Bool
Γ ⊢ e1 : T
Γ ⊢ e2 : T
--------------------
Γ ⊢ if c e1 e2 : T

Γ ⊢ s : T
Γ, pattern : T ⊢ e_i : U
...
--------------------
Γ ⊢ when s { arms } : U
```

### 泛型

```text
Γ, a ⊢ e : T
----------------------
Γ ⊢ e : Forall a. T

Γ ⊢ f : Forall a. T
--------------------------
Γ ⊢ f[U] : T[a := U]
```

### trait

```text
Γ ⊢ T : Trait D
Γ ⊢ T <: Trait D
```

trait 约束：

```text
Γ, T : Trait D ⊢ e : U
----------------------------
Γ ⊢ e : U
```

字典/见证：

```text
Γ ⊢ witness(T, D) : Dict D
```

### 模式收窄

```text
Γ, x : C ⊢ e : T
------------------------
Γ ⊢ when (x) { is C -> e } : T
```

### 子类型收窄

```text
Γ ⊢ e : T      Γ ⊢ T <: U
--------------------------
Γ ⊢ e : U
```

## 5. 良构性

- 所有类型名在作用域内可解析。
- 泛型 arity 正确。
- trait 约束的 trait 存在。
- 契约中的变量在内联引用范围内。
- 模式绑定不重复。
- `when` 分支穷尽。
- `is` 结构体解构不写组件类型；tuple 解构可写。

## 6. 声明良构性

- `struct` 字段类型良构。
- `type` 联合成员是可运行时判别的类型。
- 别名无循环。
- `fun` 的参数/返回/契约类型良构。
- `@theorem` 的后置条件是命题。
- `axiom` 命题良构。

## 7. 静态语义与证明器的接口

- typing 决定表达式的类型。
- 契约的 `T` 是命题中的类型判断对象。
- 伴生命题只依赖函数类型和契约，不依赖求值。
- 受信公理集合 `Ax` 不参与 typing，只参与可证关系。