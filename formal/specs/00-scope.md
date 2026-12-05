# 形式化范围

本目录形式化 Sublimation Omega 的证明器 v1 语义与规则。

## 五部分

1. **语法**：AST、类型语法、模式、命题、契约。
2. **静态语义**：作用域/绑定/良构性、typing、子类型、泛型、trait、模式收窄。
3. **动态语义**：值、环境、big-step 求值、模式匹配、函数调用、trait 分发。
4. **上下文系统**：前置/后置条件、内联引用、伴生命题、谓词桥、别名、定义等式、可证关系、受信公理。
5. **元理论与例子**：类型健全性、证明系统健全性、代表性证明。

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
| `Derives Γ φ` | 可证关系 |
| trusted axiom | 受信公理 |
| proof soundness | 证明系统健全性 |
| type soundness | 类型健全性 |
| context system | 上下文系统 |

## 包含

- 基础类型、元组、ADT、union、函数类型、契约函数类型
- `Any` / `Nothing`
- 泛型与 `Forall`
- trait、字典、扩展函数
- 子类型与 variance
- `if` / `when` / `var` / lambda / 调用
- 前置/后置条件与调用点检查
- 伴生命题与证明关系
- Nat 归纳、ADT 归纳、线性算术原子
- 受信公理

## 不包含

- Lean 内核之外的 proof term
- 证明器搜索算法的完备性
- 真实 IO/网络/文件系统运行时
- 后端代码生成
- ZFC

## 健全性目标

- 核心语言的类型健全性
- 证明系统健全性：

```text
Sound Ax -> Derives Ax Γ φ -> Valid Ax Γ φ
```

其中 `Ax` 是显式受信公理集合。算术求值/线性算术作为带健全性假设的 oracle。