# Sublimation Omega

[中文](#中文) | [English](#english)

---

## 中文

一门“把保证写进代码、由编译器检查”的语言。当前编译器用 Rust 实现：前端把
源码打包成二进制 IR（`.sir`），后端读取 IR 生成目标产物（目前是 JavaScript）。

在线展示页：<https://inline-function.github.io/SublimationOmega/>

### 快速开始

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

### 目录

```text
crates/subl-ir/          # 前后端共享：IR 数据模型、容器、dump
crates/subl-frontend/    # 词法、语法、类型检查、证明器、.sir 打包
crates/subl-backend-js/  # .sir -> ES modules + Node runtime
crates/subl-lsp/         # 语言服务器（stdio JSON-RPC）
docs/spec/               # 规范与决策记录
wiki/                    # 中英双语语言 Wiki
examples/                # 示例源码
stdlib/                  # 标准库
tests/conformance/       # conformance 用例
formal/proofs/           # Lean 4 核心形式化
```

### 当前状态

- 前端 / IR / JS 后端 / Node 运行时管道完整
- 完整 stdlib v1：`List` / `Option` / `Result` / `Set` / `Map` / `Math` / `String` / traits
- 泛型、联合、trait 与 witness、扩展函数、模块 mount、`.subs` 脚本
- 前置/后置条件、`$` / `$n`、伴生命题、别名、谓词桥
- 证明器 v2：前向链、后向链、归结三个独立引擎 + Auto 调度器（NNF / Skolem / CNF、类型化 unification、unit propagation、hyperresolution、SLD 回溯与 memo、二元归结、相关性过滤、trace），并内置算术/Farkas、类型、定义展开、量词、Nat/ADT 归纳与 companion 规则
- 结构递归与互递归停机检查（含详细错误信息）
- 包含两端的 Nat range：`1..10`
- Kotlin 式尾随 lambda：`xs.filter { $ != 0 }`、`f(x) { ... }`
- `/` 默认返回 `Rat`（`3 / 2` 为 `3/2`）；在 `Int` / `Nat` 期望上下文中保持整除
- LSP：诊断、补全、hover、跳转、rename、quick fix、inlay hints、code lens、call hierarchy、增量分析；v2 增加交互式 proof state（`subl/proofState`）、目标 hover、证明状态 inlay hints、证明上下文诊断、证明策略 snippet 与 `subl/showGoal` 命令
- 大型多模块示例 `examples/large-interpreter`
- 341 个 conformance 用例，18 个端到端 examples

### 文档

- [语言规范](docs/spec/README.md)
- [决策记录](docs/spec/decisions.md)
- [证明器能力](docs/spec/PROVER.md)
- [语言 Wiki（中文）](wiki/zh/README.md)
- [Language Wiki (English)](wiki/en/README.md)

### 开发

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

需要 Rust 1.87 与 Node 24（conformance 与 examples 会调用 `node`）。

---

## English

A language where guarantees live in the source and are checked by the compiler.
The current compiler is written in Rust: the frontend packs source into a binary
IR (`.sir`), and the backend turns that IR into a target artifact (currently
JavaScript).

Live site: <https://inline-function.github.io/SublimationOmega/>

### Quick start

```powershell
# 1. source -> binary IR
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt

# 2. IR -> JavaScript
cargo run -p subl-backend-js -- build hello.sir -o dist

# 3. run
node dist/main.mjs
```

Expected output:

```text
hello
```

### Layout

```text
crates/subl-ir/          # shared IR model, container, dump
crates/subl-frontend/    # lexer, parser, type checker, prover, .sir packing
crates/subl-backend-js/  # .sir -> ES modules + Node runtime
crates/subl-lsp/         # language server (stdio JSON-RPC)
docs/spec/               # normative specs and decisions
wiki/                    # bilingual language wiki
examples/                # example programs
stdlib/                  # standard library
tests/conformance/       # conformance cases
formal/proofs/           # Lean 4 core formalization
```

### Status

- Frontend / IR / JS backend / Node runtime pipeline is complete
- Full stdlib v1: `List` / `Option` / `Result` / `Set` / `Map` / `Math` / `String` / traits
- Generics, unions, traits with witnesses, extensions, module mounts, `.subs` scripts
- Pre/postconditions, `$` / `$n`, companion propositions, aliases, predicate bridge
- Prover v2: three independent engines — forward chaining, backward chaining and resolution — plus an Auto scheduler (NNF / Skolem / CNF, typed unification, unit propagation, hyperresolution, SLD backtracking and memo, binary resolution, relevance filtering, trace), with native arithmetic/Farkas, type, definitional, quantifier, Nat/ADT induction, and companion rules
- Structural and mutual-recursion termination checking with detailed diagnostics
- Inclusive Nat range syntax: `1..10`
- Kotlin-style trailing lambdas: `xs.filter { $ != 0 }`, `f(x) { ... }`
- `/` defaults to `Rat` (`3 / 2` is `3/2`); `Int`/`Nat` expected contexts keep integer division
- LSP: diagnostics, completion, hover, definition, rename, quick fixes, inlay hints, code lens, call hierarchy, incremental analysis; v2 adds interactive proof state (`subl/proofState`), goal hover, proof-status inlay hints, proof-context diagnostics, proof-strategy snippets and `subl/showGoal`
- Large multi-module example: `examples/large-interpreter`
- 341 conformance cases and 18 end-to-end examples

### Documentation

- [Language spec](docs/spec/README.md)
- [Decision log](docs/spec/decisions.md)
- [Prover capabilities](docs/spec/PROVER.md)
- [语言 Wiki（中文）](wiki/zh/README.md)
- [Language Wiki (English)](wiki/en/README.md)

### Development

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Requires Rust 1.87 and Node 24 (conformance and examples invoke `node`).