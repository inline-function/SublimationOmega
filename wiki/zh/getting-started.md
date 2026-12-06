# 快速开始

[返回中文 Wiki](README.md) | [English](../en/getting-started.md)

## 你需要什么

- Rust **1.87**（`rustc --version` 实测为 1.87.0）
- Cargo（随 Rust 安装）
- Node.js **24**（实测为 v24.21.0）

本仓库当前有三段式流程：

```text
.subl 源码 ──subl-frontend──▶ .sir 二进制 IR ──subl-backend-js──▶ ES modules ──node──▶ 运行
```

## 第一个程序

`examples/hello.subl` 的内容只有一行：

```subl
fun main(): IO[Null] = print("hello")
```

在仓库根目录执行：

```powershell
cargo run -q -p subl-frontend -- check examples/hello.subl
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

预期输出：

```text
ok: examples/hello.subl
hello.sir
dist
hello
```

> `check` 只做类型检查，不生成文件；`emit` 生成 `.sir`；`build` 把 `.sir` 变成 `dist/main.mjs` 等文件；最后由 Node 运行。

## 项目目录

带 `.settings` 的目录按“项目”编译，可以挂载标准库或子模块：

```text
examples/calculator/
├─ .settings        # mount stdlib ../../stdlib
└─ main.subl
```

检查并运行整个项目：

```powershell
cargo run -q -p subl-frontend -- check examples/calculator
cargo run -q -p subl-frontend -- emit examples/calculator -o calc.sir
cargo run -q -p subl-backend-js -- build calc.sir -o calc-dist
node calc-dist/main.mjs
```

预期输出（与 `examples/calculator/expected.txt` 一致）：

```text
13
error
5
```

`.settings` 中的路径相对于该目录本身。例如 `examples/calculator/.settings` 写：

```text
mount stdlib ../../stdlib
```

## 选一个入口

- 学语法：[基本语法](language/basics.md)
- 学函数：[函数](language/functions.md)
- 用标准库：[标准库](guides/standard-library.md)
- 看报错：[常见错误](guides/errors.md)

## 已验证

- 探针：`target/wiki-verify/hello/`、`target/wiki-verify/basics/`
- 命令：上方四条命令已实际执行，输出与文中一致。
- 环境：`rustc 1.87.0`、`node v24.21.0`。
