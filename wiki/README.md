# Sublimation Omega Wiki / 语言 Wiki

[中文](zh/README.md) | [English](en/README.md)

---

## 中文

Sublimation Omega 是一门“把保证写进代码、由编译器检查”的小型纯函数语言：
纯、总、不可变，副作用放在 `IO[T]` 中，前后件与 `@theorem` 由内置证明器检查。

完整语言 Wiki：

- [中文 Wiki](zh/README.md)
- 适合按顺序阅读：入门 → 语法 → 类型 → 函数 → 契约 → 证明器 → 模块 → IO → stdlib → 工具 → 示例 → 限制

规范性文档在 [`docs/spec/`](../docs/spec/README.md)。当 Wiki 与规范冲突时，以规范为准。

主要页面：

| 页面 | 内容 |
|---|---|
| [入门](zh/getting-started.md) | 安装、编译、运行、第一个契约 |
| [语法](zh/syntax.md) | 字面量、运算符、`if`/`when`、模式、`1..10` |
| [类型](zh/types.md) | `Nat`/`Int`/`Rat`、子类型、联合、泛型、trait |
| [函数](zh/functions.md) | 函数、lambda、扩展、递归与停机 |
| [契约](zh/contracts.md) | 前后件、`$`/`$n`、伴生命题 |
| [证明器](zh/prover.md) | 命题、策略、归纳、能力边界 |
| [模块](zh/modules.md) | 目录模块、`.settings`、限定名 |
| [IO](zh/io.md) | `IO[T]`、`do`、`<-`、并发与流 |
| [标准库](zh/stdlib.md) | List/Map/Set/Option/Result 等 API |
| [工具](zh/tooling.md) | CLI、LSP、增量分析、conformance |
| [示例](zh/examples.md) | 现有 examples 导读 |
| [限制](zh/limitations.md) | 已知边界与常见错误 |

---

## English

Sublimation Omega is a small, pure, total, immutable language where guarantees
live in the source and are checked by the compiler. Effects live in `IO[T]`,
and pre/postconditions and `@theorem`s are checked by a built-in prover.

Full wiki:

- [English Wiki](en/README.md)
- Suggested reading order: getting started → syntax → types → functions → contracts → prover → modules → IO → stdlib → tooling → examples → limitations

The normative material is in [`docs/spec/`](../docs/spec/README.md). If the wiki
and the spec disagree, the spec wins.

Pages:

| Page | Contents |
|---|---|
| [Getting started](en/getting-started.md) | Install, compile, run, first contract |
| [Syntax](en/syntax.md) | Literals, operators, `if`/`when`, patterns, `1..10` |
| [Types](en/types.md) | `Nat`/`Int`/`Rat`, subtyping, unions, generics, traits |
| [Functions](en/functions.md) | Functions, lambdas, extensions, recursion/termination |
| [Contracts](en/contracts.md) | Pre/postconditions, `$`/`$n`, companions |
| [Prover](en/prover.md) | Propositions, tactics, induction, limits |
| [Modules](en/modules.md) | Directory modules, `.settings`, qualified names |
| [IO](en/io.md) | `IO[T]`, `do`, `<-`, concurrency and streams |
| [Stdlib](en/stdlib.md) | List/Map/Set/Option/Result API surface |
| [Tooling](en/tooling.md) | CLI, LSP, incremental analysis, conformance |
| [Examples](en/examples.md) | Guided tour of `examples/` |
| [Limitations](en/limitations.md) | Known gaps and common errors |