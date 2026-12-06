# Sublimation Omega — 语言 Wiki

[English](../en/README.md) | 中文

Sublimation Omega 是一门小巧、静态类型、纯且总的函数式语言。程序由 Rust
前端检查，打包为二进制 `.sir` 文件，再由 JavaScript 后端通过 Node.js 执行。
这门语言围绕四个理念设计：

- **纯且总** —— 函数没有隐藏的副作用，并且必须通过结构递归停机。
- **不可变** —— `var` 只绑定一次；没有赋值。
- **效果即值** —— 所有效果都位于 `IO[T]` 之内。
- **源码中的证明** —— 前置条件、后置条件、精化以及 `@theorem` 都由内置证明器检查。

本 Wiki 是一份实用、以示例驱动的指南，介绍本仓库中实际存在的这门语言。规范材料位于
[`docs/spec/`](../../docs/spec/README.md)；当本 Wiki 与规范不一致时，以规范为准，并且这种差异值得报告。

> **状态说明。** 仓库正在积极开发中。各页面尽可能描述当前工作树，并指明仍在
> 落地的特性。包含端点的范围运算符 `..` 已实现，并由 `range-basic` 一致性用例
> 覆盖；参见[语法](syntax.md#ranges)。其余缺口汇总在[局限](limitations.md)中。

## 阅读顺序

如果你是这门语言的新手：

1. [入门](getting-started.md) —— 安装、编译、运行与编辑。
2. [语法](syntax.md) —— 程序、表达式与模式的外形。
3. [类型](types.md) —— `Nat`/`Int`/`Rat`、联合、结构体、元组、trait。
4. [函数](functions.md) —— 定义、泛型、lambda、递归。
5. [契约](contracts.md) —— `<$...>` 与 `<$ = ...>` 规格。

然后按需继续阅读：

6. [证明器](prover.md) —— 命题、事实、策略、定理与局限。
7. [模块](modules.md) —— 目录、`.settings`、`::`、脚本。
8. [IO](io.md) —— `do`、`<-`、根原语、流与并发。
9. [标准库](stdlib.md) —— v1 API 表面。
10. [工具](tooling.md) —— CLI、LSP、测试与诊断。
11. [示例](examples.md) —— 对 `examples/` 的导览。
12. [局限与排错](limitations.md) —— 还缺什么，以及如何修复常见错误。

## 一页看懂这门语言

```subl
// A recursive ADT.
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]

fun length[T](xs: List[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(_, t) -> 1 + length(t)
}

// A precondition and a postcondition.
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun main(): IO[Null] = do {
    var xs: List[Nat] = Cons(1, Cons(2, Cons(3, Nil)))
    print(toStr(length(xs)))
    print(toStr(safeDiv(10, 2)))
}
```

这段代码说明了几个要点：

- `struct` 引入一个名义构造子；`type ... = A | B` 引入一个联合。
- `when` 用 `is Ctor(...)` 匹配构造子；`_` 和 `else` 是通配符。
- `<$...>` 是前置条件；返回类型之后的 `<$ ...>` 是后置条件。契约中的 `$` 表示返回值。
- `IO[Null]` 是入口点类型。`do { ... }` 对 IO 动作进行排序。
- `print` 和 `toStr` 是内置函数。挂载 `stdlib` 模块后，库函数位于 `stdlib::` 之下。

## 各页面内容

| 页面 | 范围 |
|---|---|
| [getting-started.md](getting-started.md) | 工具链、第一个程序、项目布局、编译/运行循环 |
| [syntax.md](syntax.md) | 词法规则、表达式、`if`/`when`、模式、lambda、块、范围 |
| [types.md](types.md) | 原始类型与名义类型、子类型、数值语义、`is` |
| [functions.md](functions.md) | 函数、泛型、扩展、局部递归与互递归、函数值 |
| [contracts.md](contracts.md) | 前置/后置条件、`$`/`$n`、契约传播、结构体与 trait 契约 |
| [prover.md](prover.md) | 命题、事实、证明语句、策略、`@theorem`、能力矩阵 |
| [modules.md](modules.md) | 目录模块、`.settings` 挂载、限定名、`.subs` 脚本 |
| [io.md](io.md) | `IO[T]`、`do`、`<-`、根原语、错误、流、TCP/TLS、结构化并发 |
| [stdlib.md](stdlib.md) | `core`、`list`、`optional`、`result`、`set`、`map`、`math`、`string`、`traits`、`theorems`、`axioms` |
| [tooling.md](tooling.md) | `subl-frontend`、`subl-backend-js`、LSP、一致性、计时 |
| [examples.md](examples.md) | 对 `examples/` 中可运行程序的讲解 |
| [limitations.md](limitations.md) | 已移除的特性、证明器缺口、LSP 缺口、常见错误 |

## 权威与源材料

本 Wiki 基于：

- [`docs/spec/README.md`](../../docs/spec/README.md) —— 整体语言模型。
- [`docs/spec/grammar.ebnf`](../../docs/spec/grammar.ebnf) —— 语法草稿。
- [`docs/spec/decisions.md`](../../docs/spec/decisions.md) —— 已锁定的决策。
- [`docs/spec/PROVER.md`](../../docs/spec/PROVER.md) —— 实测的证明器能力。
- [`docs/spec/CONTEXT.md`](../../docs/spec/CONTEXT.md) —— 伴生命题。
- [`docs/spec/THEOREMS.md`](../../docs/spec/THEOREMS.md) —— 定理库与策略。
- [`docs/spec/PROGRESS.md`](../../docs/spec/PROGRESS.md) —— 实现状态。
- [`stdlib/`](../../stdlib/) —— 实际的 v1 标准库。
- [`examples/`](../../examples/README.md) —— 可运行、已检查的程序。
- [`tests/conformance/cases/`](../../tests/conformance/README.md) —— 行为
  回归用例。

## 本 Wiki 的约定

- 标记为 `subl` 的代码块是 Sublimation Omega 源码。
- 代码片段刻意保持简短，并镜像现有示例或一致性用例。有些片段为简洁省略了
  `main`；可运行的程序需要 `main(): IO[Null]` 入口点（或 `.subs` 脚本，它会自动获得入口点）。
- 诊断以代码形式引用，例如 `E-NOT-TERMINATING`。消息通常为中文；代码与标识符为英文。
- “当前工作树”指你正在阅读的检出内容，包括未提交的更改。“规范”指 `docs/spec/`。

## 相关文档

- [仓库 README](../../README.md)
- [语言规范概览](../../docs/spec/README.md)
- [示例索引](../../examples/README.md)
- [LSP README](../../crates/subl-lsp/README.md)
- [一致性测试框架](../../tests/conformance/README.md)