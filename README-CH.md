# Sublimation Omega

[中文](README-CH.md) | [English](README-EN.md)

一门“把保证写进代码、由编译器检查”的语言。当前编译器用 Rust 实现：前端把
源码编译打包成二进制 IR（`.sir`），后端读取 IR 生成目标产物（目前是 JavaScript）。

在线展示页：<https://inline-function.github.io/SublimationOmega/>

## 快速开始

```powershell
# 1. 编译源码 -> 二进制 IR
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt

# 2. IR -> JavaScript
cargo run -p subl-backend-js -- build hello.sir -o dist

# 3. 运行
node dist/main.mjs
```

期望输出：

```text
hello
```

## 目录

```text
crates/subl-ir/          # 前后端共享：IR 数据模型、容器、dump
crates/subl-frontend/    # 词法、语法、类型检查、证明器、.sir 打包
crates/subl-backend-js/  # .sir -> ES modules + Node runtime
crates/subl-lsp/         # 语言服务器（stdio JSON-RPC）
docs/                    # 英文维护者文档（详尽参考）
wiki/                    # 中英双语语言 Wiki（面向用户）
examples/                # 示例程序
stdlib/                  # 标准库
tests/conformance/       # conformance 用例
foundations/             # 基础库：ZFC / ω / 整数 / 有理数 / 实数 / 奇偶性
formal/proofs/           # Lean 4 核心形式化
scripts/                 # conformance 与站点构建脚本
site/                    # 在线展示页
```

## 命令行：`subl`

`subl` 是构建工具和包管理器（`cargo build -p subl-cli`）。

```sh
subl init demo            # 新建项目（Subl.toml、main.subl、tests/）
cd demo
subl add mylib            # 从本地注册表添加依赖
subl build --backend js   # 编译并生成 target/js/main.mjs
subl run                  # 先构建再运行
subl test                 # 运行 tests/ 下的全部测试
subl tree                 # 打印解析后的依赖图
```

依赖来自本地注册表 `~/.subl/registry/<name>/<version>/`（可用 `SUBL_HOME`
覆盖），记录在 `Subl.lock` 中，构建时作为模块挂载。完整参考：
[`docs/12-builder-and-package-manager.md`](docs/12-builder-and-package-manager.md)。

## 当前状态

- 前端 / IR / JS 后端 / Node 运行时管道完整
- 完整 stdlib v1：`List` / `Option` / `Result` / `Set` / `Map` / `Math` / `String` / traits
- 泛型、联合、trait 与 witness、扩展函数、模块 mount、`.subs` 脚本
- 前置/后置条件、`$` / `$n`、伴生命题、别名、谓词桥
- 证明器 v2：前向链、后向链、归结三个独立引擎 + Auto 调度器（NNF / Skolem / CNF、
  类型化 unification、unit propagation、hyperresolution、SLD 回溯与 memo、二元归结、
  相关性过滤、trace），并内置算术/Farkas、类型、定义展开、量词、Nat/ADT 归纳与 companion 规则
- 结构递归与互递归停机检查（含详细错误信息）
- 包含两端的 Nat range：`1..10`
- Kotlin 式尾随 lambda：`xs.filter { $ != 0 }`、`f(x) { ... }`
- `/` 默认返回 `Rat`（`3 / 2` 为 `3/2`）；在 `Int` / `Nat` 期望上下文中保持整除
- LSP：诊断、补全、hover、跳转定义、rename、quick fix、inlay hints、code lens、
  call hierarchy、增量分析；交互式 proof state（`subl/proofState`）、目标 hover、
  证明状态 inlay hints、证明上下文诊断、证明策略 snippet 与 `subl/showGoal` 命令，
  且 proof 绑定（`axiom` / `@theorem` / 策略 / 量词）已接入 hover / 跳转 / 引用
- `foundations/` 基础库：ZFC 类、类型码、ω 上的 PA、ℤ/ℚ/ℝ（Dedekind 割）、
  √2 无理性与“无理数的无理数次方为有理数”目标定理
- 341 个 conformance 用例与端到端示例

## 文档

- [维护者文档（英文，详尽参考）](docs/README.md)
- [语言 Wiki（中文）](wiki/zh/README.md)
- [Language Wiki (English)](wiki/en/README.md)
- [示例程序](examples/README.md)

## 开发

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

需要 Rust 1.87 与 Node 24（`conformance` 与 `examples` 会调用 `node`）。
