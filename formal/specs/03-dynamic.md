# 动态语义

## 1. 值

```text
v ::=
    n | i | r | s | true | false | null
  | (v, v)
  | C(v*)
  | closure Γ (x : T) => e
  | dict witness
  | ()
```

## 2. 环境

```text
ρ ::= ∅ | ρ, x ↦ v
```

## 3. big-step 求值

 judgment：

```text
ρ ⊢ e ⇓ v
```

### 变量/字面量

```text
ρ(x) = v
------------
ρ ⊢ x ⇓ v

ρ ⊢ n ⇓ n
ρ ⊢ s ⇓ s
ρ ⊢ true ⇓ true
ρ ⊢ false ⇓ false
ρ ⊢ null ⇓ null
```

### 元组/构造子

```text
ρ ⊢ ei ⇓ vi
--------------------
ρ ⊢ (e*) ⇓ (v*)

ρ ⊢ ei ⇓ vi
--------------------
ρ ⊢ C(e*) ⇓ C(v*)
```

### 函数/调用

```text
ρ ⊢ e ⇓ closure ρ' (x : T) => body
ρ ⊢ arg ⇓ v
ρ', x ↦ v ⊢ body ⇓ result
------------------------------------
ρ ⊢ e(arg) ⇓ result
```

### if

```text
ρ ⊢ c ⇓ true    ρ ⊢ e1 ⇓ v
----------------------------
ρ ⊢ if c e1 e2 ⇓ v

ρ ⊢ c ⇓ false   ρ ⊢ e2 ⇓ v
----------------------------
ρ ⊢ if c e1 e2 ⇓ v
```

### when / 模式

```text
ρ ⊢ s ⇓ C(v*)
ρ, pattern(C(v*)) ⊢ branch ⇓ v
--------------------------------
ρ ⊢ when s { ... } ⇓ v
```

模式匹配生成绑定：

```text
match(C(v*), is C(x*)) = [x_i ↦ v_i]
```

### var / let

```text
ρ ⊢ e ⇓ v
ρ, x ↦ v ⊢ body ⇓ result
--------------------------
ρ ⊢ (var x = e; body) ⇓ result
```

### trait 分发

```text
ρ ⊢ receiver ⇓ v
ρ ⊢ dict ⇓ d
d.member(v) ⇓ result
--------------------------
ρ ⊢ receiver.member(args) ⇓ result
```

## 4. 契约的动态语义

- 前置条件在调用前检查。
- 后置条件在调用后检查。
- `$` 绑定返回值。
- `$n` 绑定第 n 个实参。

契约不是运行时错误处理机制；在形式化中，违反前置/后置条件表示程序不满足其规范。

## 5. 受信公理

受信公理没有动态规则；它们只扩展可证关系的前提。

## 6. IO

`IO[T]` 在 v1 形式化中作为抽象 effect：

```text
ρ ⊢ action ⇓ io-result
```

不形式化真实文件系统、网络、并发运行时。

## 7. 与类型健全性的接口

- 值有类型 `v : T`。
- 求值保持类型：`Γ ⊢ e : T` 且 `ρ ⊨ Γ` 且 `ρ ⊢ e ⇓ v`，则 `v : T`。
- 进度：良类型封闭表达式要么是值，要么能继续求值。