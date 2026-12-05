# 语法（简洁核心）

## 1. 类型

```text
T ::= Nat
    | Bool
    | Unit
    | (T, T)
    | T -> T
    | ListNat
    | Any
    | Nothing
```

Lean 定义位于 `Sublimation/Typing.lean` 前的 `Sublimation/Syntax.lean`：

```lean
inductive Ty
  | nat | bool | unit
  | tuple : Ty → Ty → Ty
  | arrow : Ty → Ty → Ty
  | listNat | any | nothing
```

## 2. 表达式

```text
e ::= x
    | n | true | false | ()
    | \x:T. e
    | e e
    | (e, e)
    | nil
    | cons e e
    | matchList e e e
    | if e then e else e
    | let x:T = e in e
```

Lean 内部使用 de Bruijn 索引：

```lean
inductive Expr
  | var : Nat → Expr
  | natLit : Nat → Expr
  | boolLit : Bool → Expr
  | unitLit : Expr
  | lam : Ty → Expr → Expr
  | app : Expr → Expr → Expr
  | tuple : Expr → Expr → Expr
  | nil : Expr
  | cons : Expr → Expr → Expr
  | matchList : Expr → Expr → Expr → Expr
  | ite : Expr → Expr → Expr → Expr
  | letE : Ty → Expr → Expr → Expr
```

约定：

- `var 0` 是最内层绑定。
- `matchList scrut nilBranch consBranch` 中，`consBranch` 的索引 0 是头，索引 1 是尾。
- `letE T e body` 中，`body` 的索引 0 是 let 绑定变量。
- lambda 与 let 都携带显式参数类型；核心不做类型推断。

## 3. 上下文

```text
Γ ::= [] | T :: Γ
```

`Γ` 是类型栈，索引 0 为最内层。上下文查找：

```lean
def Ctx.lookup : Ctx → Nat → Option Ty
```

## 4. 契约与伴生的表面记法

前置条件 / 后置条件用 `< ... >` 书写：

```text
f : (T*)<pre> => U<post>
```

- `$` 是返回值内联引用。
- `$n` 是第 n 个参数内联引用。
- `$filter` 是直接传给容器方法的匿名函数的伴生名。
- 伴生命题写作 `f<args>`。

文档层使用名字与 `$`/`$n`；Lean 核心用 `Contract.Ref` 与 `Contract.inlineEnv` 表示同样的绑定关系。

## 5. 推迟的语法

trait、泛型、union、`IO[T]`、模块、`when`、`var` 语句、模式收窄、完整 `Program` 语法均不在简洁核心中。