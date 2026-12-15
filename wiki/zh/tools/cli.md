# CLI 工具

[English](../../en/tools/cli.md) · [快速入门](../getting-started.md) · [错误码](../guides/errors.md)

一共三个二进制。前两个用 `cargo run` 调用；第三个（LSP）通常由
编辑器启动。

## `subl-frontend`——源码 → IR

```text
subl-frontend <COMMAND>

Commands:
  check         Type-check source files and report diagnostics
  emit          Compile a source file into a binary IR package
  dump          Print a deterministic text rendering of an existing IR package
  axioms        List axioms declared by a source file or project
  profiles      Audit strategy usage against each module's declared profile
  diverges      List `@diverges` functions (may not terminate) in a project
  io-contracts  Audit postconditions written on `IO[...]`-returning functions
```

### `check [OPTIONS] <PATHS>...`

```sh
cargo run -p subl-frontend -- check myproj
# ok: myproj
```

接文件或项目目录。选项：

| 参数 | 效果 |
|---|---|
| `--budget-ms <N>` | 每条证明义务的墙钟预算（毫秒） |
| `--steps <N>` | 每条义务的步数预算 |
| `--progress` | 在 stderr 输出 `[progress]` 事件（给 TUI/GUI） |
| `--progress-bar` | stderr 实时证明进度条（含 `--progress`） |
| `--fast` | 极小预算（500ms / 2万步）；超时变错误 |
| `--unlimited` | 不限预算——直到证完或证伪（Ctrl-C 中断） |

预算来源优先级从强到弱：CLI 参数 > 环境变量 > 项目 `.settings`
（`budget`/`steps`）> 默认（8 秒 / 20 万步）。

### `emit <ENTRY> -o <OUT> [--dump-ir <FILE>]`

把文件或项目目录编译成 `.sir`。`--dump-ir` 还会写确定性的文本转储。

### `dump <INPUT.sir>`

打印已有 IR 包的文本渲染：

```text
Sublimation Omega IR
format: 2
schema: 0x…
compiler: subl-frontend 0.1.0
…
```

### 四个审计命令

```sh
cargo run -p subl-frontend -- axioms stdlib
# axioms.subl:axiom#1
# axioms.subl:axiom#2
# axioms: 2
```

- `axioms <路径>`——数/列顶层 `axiom` 声明
  （注意：体内 axiom 今天不列；见[限制](../guides/limitations.md)）。
- `profiles <目录>`——打印每个模块的 profile（`kernel`/`default`）
  和越界策略使用。有违规时退出码为 1。
- `diverges <路径>`——列 `@diverges` 函数，例如标准库里：
  `forever`、`whileIO`（共 2 个）。
- `io-contracts <路径>`——列 `IO[...]` 返回函数上的后置条件。

## `subl-backend-js`——IR → JavaScript

```text
subl-backend-js build <INPUT.sir> -o <OUTDIR> [--sourcemap]
```

`--sourcemap` 是预留参数（接受但未实现）。输出目录里有 `main.mjs`
和 `runtime.mjs`；用 Node 24 运行：

```sh
cargo run -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

## `subl-lsp`——语言服务器

stdio JSON-RPC 服务器（没有子命令）：

```sh
cargo run -p subl-lsp
```

把编辑器指向这个二进制。提供的功能包括诊断（publish + pull）、
hover、定义/类型定义、引用、文档/工作区符号、补全、签名帮助、
rename、code action（quick fix）、格式化/范围格式化、code lens、
调用层级、inlay hint、折叠范围、选择范围、语义高亮。自定义扩展：

- `subl/proofState`——当前交互式证明目标/上下文
  （目标 hover 与证明状态提示建在它上面）
- `subl/analysisStats`——分析缓存统计
- `subl/showGoal` 等展示当前目标的命令

## `subl`——构建工具和包管理器

`subl` 负责构建项目和管理依赖（`cargo build -p subl-cli`）。项目就是带
`Subl.toml` 清单的目录。

```text
subl [--project <DIR>] <COMMAND>

Commands:
  init [name]     新建项目
  build           编译并驱动后端（--backend js|llvm、--release、--locked）
  run             先构建再运行（-- 之后的参数传给程序）
  test            运行 tests/ 下的全部测试
  add <spec>      添加依赖（name[@version]、--path）
  check           只做类型检查，不生成后端产物
  clean           删除 target/
  tree            打印解析后的依赖树
```

```sh
subl init demo && cd demo
subl add mylib            # 从 ~/.subl/registry 获取（SUBL_HOME 可覆盖）
subl build --backend js
subl run
subl test
```

依赖解析结果写入 `Subl.lock`，构建时作为模块挂载；`.settings` 仍是按目录的
编译器配置。详见
[`docs/12-builder-and-package-manager.md`](https://github.com/inline-function/SublimationOmega/blob/main/docs/12-builder-and-package-manager.md)。

## 开发命令（仓库）

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

需要 Rust 1.87 与 Node 24。
