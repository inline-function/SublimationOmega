# 形式化范围：简洁核心

本目录形式化 Sublimation Omega 的**类型系统核心**与**上下文系统核心**，而不是完整 v1 语言。目标是让核心定义、核心定理与代表性例子在 Lean 4 中可编译、可检查。

## 包含

### 类型

- 基础类型：`Nat`、`Bool`、`Unit`
- 元组：`(A, B)`
- 函数：`A -> B`
- 列表：`ListNat`
- 顶/底：`Any`、`Nothing`

### 表达式

- 变量、自然数/布尔/单位字面量
- lambda、应用
- 元组
- `nil` / `cons`
- `matchList`
- `if`
- `let`

### 静态语义

- 作用域与上下文查找
- typing judgment `Γ ⊢ e : T`
- 最小子类型片段：自反、传递、`T <: Any`、`Nothing <: T`、元组协变、函数逆变/协变
- 子类型收窄（subsumption）

### 动态语义

- 值
- 小步归约
- big-step 求值
- 应用、`if`、`let`、列表匹配

### 类型健全性

- canonical forms
- progress
- preservation
- 多步保持
- 封闭良类型表达式不会 stuck

### 上下文系统

- 前置条件 / 后置条件
- 内联引用 `$`（返回值）与 `$n`（第 n 个参数）
- 伴生命题
- 匿名函数伴生名 `$filter`
- 谓词桥
- 别名
- lambda 定义等式
- 调用点前置/后置规则
- 可证关系的最小片段
- 证明系统健全性

### 代表例子

- `ListNat` 的 `filter`：成员关系、长度不增、`$filter` 伴生事实、别名伴生等价。

## 明确不做

以下内容**不在本次简洁核心中**，全部显式推迟：

- trait、字典、扩展函数、trait 分发
- 泛型、`Forall`、类型参数、variance 推导
- union 类型与 union 子类型规则
- `IO[T]`、真实 IO/网络/文件系统/并发运行时
- 模块、顶层声明系统、完整 v1 语法
- 完整子类型格（只保留最小片段）
- 完整 `Derives` 证明搜索算法及其完备性
- 算术 oracle / 线性算术判定器
- 后端代码生成、ZFC、内核外 proof term

## 术语

| 代码/英文 | 文档术语 |
|---|---|
| pre / post | 前置条件 / 后置条件 |
| `$`, `$n` | 内联引用 |
| companion | 伴生命题 |
| `$filter` | 匿名函数伴生名 |
| predicate bridge | 谓词桥 |
| alias | 别名 |
| lambda definitional equality | lambda 定义等式 |
| `Derives Ax Γ φ` | 可证关系 |
| trusted axiom | 受信公理 |
| proof soundness | 证明系统健全性 |
| type soundness | 类型健全性 |

## 实现说明

Lean 内部使用 de Bruijn 索引表示局部变量，以避免命名捕获；表面语言仍使用名字。文档中的 `Γ` 是类型栈，索引 0 为最内层绑定。该编码选择不影响类型系统与上下文系统的语义结论。