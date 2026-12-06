# Sublimation Omega 语言 Wiki（中文）

[English](../en/README.md) | **中文**

Sublimation Omega 是一门“把保证写进代码、由编译器检查”的语言。它既能编译成 JavaScript 真正运行，也能把前提、结论和约束写成命题，让编译器检查推理是否成立。

> 本页及整个中文 Wiki 依据 **2026-12-07** 的仓库当前编译器实测编写。旧 `docs/` 可能过时；如果两者冲突，以本 Wiki 记录的实测行为为准。

## 先读哪几页

1. [快速开始](getting-started.md)：装好 Rust / Node，跑通第一个程序。
2. [基本语法](language/basics.md)：值、`var`、`do`、运算。
3. [函数](language/functions.md)：函数体、泛型、lambda、尾随 lambda。
4. [类型](language/types.md)：基础类型、结构体、联合、泛型。
5. [模式匹配](language/pattern-matching.md)：`when`、`is`、守卫、穷尽性。
6. [契约](language/contracts.md) 与 [证明](language/proofs.md)：前置/后置条件、`∵ ∴`、策略。
7. [模块](language/modules.md) 与 [IO](language/effects.md)：目录模块、`mount`、`do` / `<-`。
8. [标准库](guides/standard-library.md)、[常见错误](guides/errors.md)、[当前限制](guides/limitations.md)。

## 页面

| 页面 | 内容 |
|---|---|
| [快速开始](getting-started.md) | 安装、`check` / `emit` / `build`、运行 |
| [基本语法](language/basics.md) | 注释、值、变量、字符串、运算、`do` |
| [函数](language/functions.md) | 函数声明、泛型、lambda、接收者函数 |
| [类型](language/types.md) | `Nat` / `Int` / `Rat`、结构体、联合、元组 |
| [模式匹配](language/pattern-matching.md) | `when`、`is`、守卫、类型分支、穷尽性 |
| [trait 与扩展函数](language/traits.md) | trait、witness、泛型约束、trait 继承 |
| [契约](language/contracts.md) | 前后条件、`$` / `$n`、结构体约束 |
| [证明语句](language/proofs.md) | `axiom`、`∵ ∴`、策略、`@theorem` |
| [模块](language/modules.md) | 目录模块、`.settings`、`.subs` |
| [IO 与 do](language/effects.md) | `IO[T]`、`do`、`<-`、文件/标准输入 |
| [标准库](guides/standard-library.md) | `List` / `Option` / `Result` / `Set` / `Map` / `Math` / `String` |
| [常见错误与诊断](guides/errors.md) | 实测错误码、消息与修复方向 |
| [当前限制](guides/limitations.md) | 实测不支持的写法与替代方案 |
| [命令行工具](tools/cli.md) | `subl-frontend` / `subl-backend-js` |
| [示例](tools/examples.md) | `examples/` 导览与运行方式 |

## 一个最小程序

```subl
fun main(): IO[Null] = print("hello")
```

```powershell
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

预期输出：

```text
hello
```

## 这个 Wiki 怎么保证可信

- 每个语言特性都至少有一个实际跑通的例子。
- 示例不是只读源码推断出来的；用前端检查、后端生成、`node` 运行三步验证。
- 失败或不确定的特性不写成“已支持”，而是放进[当前限制](guides/limitations.md)。
- 每页末尾给出探针目录和验证命令。探针位于 `target/wiki-verify/`（git 已忽略）。

参考入口：

- 仓库 [README](../../README.md)
- [examples/](../../examples/)
- [tests/conformance/](../../tests/conformance/)
