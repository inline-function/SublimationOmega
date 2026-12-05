# 动态语义（简洁核心）

## 1. 值

```text
v ::= n
    | true | false
    | ()
    | \x:T. body
    | (v, v)
    | nil
    | cons v v
```

Lean 中 `IsVal : Expr → Prop` 精确刻画这些形式。

## 2. 小步归约

judgment：

```text
e ⟶ e'
```

核心规则：

```text
f ⟶ f'
-------------
f a ⟶ f' a

a ⟶ a'
-----------------
v a ⟶ v a'        (v 是值)

(\x:T. body) v ⟶ body[v/x]     (v 是值)

a ⟶ a'                 b ⟶ b'
------------            -----------------
(a, b) ⟶ (a', b)        (v, b) ⟶ (v, b')

h ⟶ h'                 t ⟶ t'
--------------          -----------------
cons h t ⟶ cons h' t    cons v t ⟶ cons v t'

matchList nil e1 e2 ⟶ e1
matchList (cons h t) e1 e2 ⟶ e2[h, t]

e ⟶ e'
-------------------------------
matchList e e1 e2 ⟶ matchList e' e1 e2

if true then t else e ⟶ t
if false then t else e ⟶ e
c ⟶ c'
--------------------------
if c then t else e ⟶ if c' then t else e

e ⟶ e'
---------------------------
let x:T = e in body ⟶ let x:T = e' in body

let x:T = v in body ⟶ body[v/x]     (v 是值)
```

Lean 文件：`Sublimation/Semantics.lean` 中的 `Step`。

## 3. big-step 求值

judgment：

```text
e ⇓ v
```

规则与上面的小程序对应：

- 字面量与 lambda 求值到自身。
- 应用先求值函数到 lambda，再求值实参，再对替换后的 body 求值。
- 元组、`nil`、`cons` 逐分量求值。
- `matchList` 根据 scrutinee 求值到 `nil` 或 `cons` 选择分支。
- `if` 根据条件选择分支。
- `let` 求值绑定表达式，再对替换后的 body 求值。

Lean 文件：`Sublimation/Semantics.lean` 中的 `Eval`。

`Eval.isVal` 证明 big-step 求值结果一定是值。

## 4. 契约的动态语义

核心只形式化**语义层**，不把前置/后置条件变成运行时错误处理：

- 前置条件在调用前必须成立。
- 后置条件在调用后必须成立。
- `$` 绑定返回值。
- `$n` 绑定第 n 个实参。
- 违反前置/后置条件表示程序不满足其规范，而不是新增运行时异常语义。

具体定义见 `Sublimation/Contract.lean`。

## 5. 受信公理

受信公理没有动态规则；它们只扩展可证关系的前提。动态语义不依赖受信公理。

## 6. 推迟

- trait 分发、字典、扩展函数
- `IO[T]` 与真实 IO/并发/文件系统
- `when` 模式匹配与收窄
- 完整 v1 的模块与顶层声明求值

## 7. 与类型健全性的接口

- `IsVal` 给出值的语法判定。
- `progress`：封闭良类型表达式要么是值，要么能走一步。
- `preservation`：一步归约保持类型。
- `type_soundness`：封闭良类型表达式不会 stuck。

详见 `05-metatheory.md`。