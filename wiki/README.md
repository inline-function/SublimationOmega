# Sublimation Omega Wiki

[中文文档](zh/README.md) · [English documentation](en/README.md)

Sublimation Omega 是一门小巧的函数式语言：不可变、纯函数默认必须停机，
而且你可以把「保证」直接写进源码，让编译器在运行前替你检查。

Sublimation Omega is a small functional language: immutable, pure functions
must terminate by default, and you can write guarantees directly in the
source so the compiler checks them before your program runs.

## 快速开始 · Quick start

```sh
# 1) 源码 -> 二进制 IR (.sir)
cargo run -p subl-frontend -- emit <project-dir> -o out.sir
# 2) IR -> JavaScript
cargo run -p subl-backend-js -- build out.sir -o out
# 3) 运行
node out/main.mjs
```

第一个程序（`main.subl`）· Your first program:

```subl
fun main(): IO[Null] = print("hello")
```

期望输出 · Expected output:

```text
hello
```

完整入门教程见 · Full getting-started guide:
[中文](zh/getting-started.md) · [English](en/getting-started.md)

## 页面索引 · Page index

| 主题 · Topic | 中文 | English |
|---|---|---|
| 入门 Getting started | [开始](zh/getting-started.md) | [Getting started](en/getting-started.md) |
| 基础 Basics | [基础](zh/language/basics.md) | [Basics](en/language/basics.md) |
| 类型 Types | [类型](zh/language/types.md) | [Types](en/language/types.md) |
| 函数与 lambda Functions & lambdas | [函数](zh/language/functions.md) | [Functions](en/language/functions.md) |
| 模式匹配 Pattern matching | [模式匹配](zh/language/pattern-matching.md) | [Pattern matching](en/language/pattern-matching.md) |
| Trait 与扩展 Traits & extensions | [Trait](zh/language/traits.md) | [Traits](en/language/traits.md) |
| 模块 Modules | [模块](zh/language/modules.md) | [Modules](en/language/modules.md) |
| 效果与 IO Effects & IO | [效果](zh/language/effects.md) | [Effects](en/language/effects.md) |
| 契约 Contracts | [契约](zh/language/contracts.md) | [Contracts](en/language/contracts.md) |
| 证明 Proofs | [证明](zh/language/proofs.md) | [Proofs](en/language/proofs.md) |
| 标准库 Standard library | [标准库](zh/guides/standard-library.md) | [Standard library](en/guides/standard-library.md) |
| 错误码 Error codes | [错误码](zh/guides/errors.md) | [Error codes](en/guides/errors.md) |
| 限制 Limitations | [限制](zh/guides/limitations.md) | [Limitations](en/guides/limitations.md) |
| CLI 工具 CLI tools | [工具](zh/tools/cli.md) | [CLI tools](en/tools/cli.md) |
| 示例导览 Examples tour | [示例](zh/tools/examples.md) | [Examples](en/tools/examples.md) |

## 这套文档怎么读 · How to read this wiki

- 每页都很短，例子都尽量小，并且给出期望输出。
- Every page is short; examples are kept tiny and show expected output.
- 本 Wiki 从零编写。所有代码片段都对照仓库源码（`stdlib/`、`crates/`、
  `tests/conformance/`）核对过，关键输出实际运行（前端 → IR → JS 后端 → Node）验证过。
- This wiki is written from scratch. Snippets were checked against the
  repository sources (`stdlib/`, `crates/`, `tests/conformance/`) and key
  outputs were verified by actually running them (frontend → IR → JS backend → Node).
