[English](../en/tooling.md) | 中文

# 工具链

<a id="tooling"></a>

仓库包含四个 crate：

| crate | 职责 |
|---|---|
| `subl-ir` | 共享 IR 数据模型、二进制容器、确定性转储 |
| `subl-frontend` | 词法分析器、语法分析器、降级、类型/证明检查、`.sir` 写出器 |
| `subl-backend-js` | `.sir` → 可运行的 ES 模块 |
| `subl-lsp` | Stdio Language Server Protocol 实现 |

## 命令行工作流

<a id="command-line-workflow"></a>

### 检查

<a id="check"></a>

```powershell
cargo run -p subl-frontend -- check examples/hello.subl
cargo run -p subl-frontend -- check examples/calculator
```

路径可以是文件或目录。目录会作为项目编译。成功时前端打印 `ok: <path>`。诊断信息输出到 stderr。

退出码：

- `0` — 成功；
- `1` — 有错误的诊断；
- `2` — I/O 或 IR 错误。

### 生成

<a id="emit"></a>

```powershell
cargo run -p subl-frontend -- emit examples/calculator -o calculator.sir
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt
```

`emit` 写出二进制 `.sir` 包。`--dump-ir` 还会写出确定性的文本呈现。IR 是内容丰富的语义包：CST、HIR、类型、符号、证明、模块、作用域、解析结果和诊断。二进制容器带有 magic/format/schema 头和 CRC；schema 不匹配会被拒绝，而不是被静默误读。

### 转储

<a id="dump"></a>

```powershell
cargo run -p subl-frontend -- dump calculator.sir
```

`dump` 打印现有 IR 包的文本呈现。它适合用来查看前端推断出了什么，也适合黄金测试。

### 构建

<a id="build"></a>

```powershell
cargo run -p subl-backend-js -- build calculator.sir -o dist
node dist/main.mjs
```

`build` 写出 `dist/main.mjs` 和 `dist/runtime.mjs`。`--sourcemap` 标志目前是保留项，没有效果。

## 诊断

<a id="diagnostics"></a>

诊断信息的形式如下：

```text
Error[E-NOT-TERMINATING]: ...
  --> path:line:col
  note: ...
```

消息通常是中文；错误码和标识符是英文（D-020）。错误码是稳定的；消息文本可能变化。警告包括 `W-UNUSED-IO`、`W-ARROW-BLOCK` 和 `W-NO-COMMON-PROP`。

一致性测试框架只比较 `Severity::Error` 级别的错误码，并按产生顺序比较。警告本身从不会让一致性用例失败。

## 语言服务器

<a id="language-server"></a>

构建：

```powershell
cargo build -p subl-lsp
# point your editor's LSP client at target/debug/subl-lsp.exe
```

服务器通过 stdio 使用 JSON-RPC，绝不向 stdout 写入非协议数据；日志和帧错误输出到 stderr。参见 [`crates/subl-lsp/README.md`](../../crates/subl-lsp/README.md)。

### 协议接口

<a id="protocol-surface"></a>

- 生命周期：`initialize`、`initialized`、`shutdown`、`exit`、工作区文件夹和配置通知。在 `initialized` 时，它会为 `**/.settings`、`**/*.subl` 和 `**/*.subs` 注册监视器。
- 文档：打开/修改/关闭/保存，全量与增量同步，版本跟踪，UTF-16 位置映射。
- 诊断：推送（`textDocument/publishDiagnostics`）与拉取（`textDocument/diagnostic`、`workspace/diagnostic`），支持结果 ID、相关文档和未变化报告。保留编译器的严重级别、错误码、span 和版本。
- 导航：悬停、定义、类型定义、引用、文档高亮、文档符号、工作区符号。
- 语言特性：作用域与类型感知的补全，函数与 struct 构造子的签名帮助，重命名 + 准备重命名（全局名与作用域感知的局部名），调用层级。
- 编辑：由诊断驱动的快速修复（未知名称/字段/方法、模块限定名、穷尽性、缺失的 `axiom`、证明策略切换），生成函数/struct/契约骨架，文档与范围格式化（行尾空白 / 末尾换行），通过 `workspace/applyEdit` 可选的保存时格式化。
- 编辑器功能：语义标记（完整）、内联提示（推断类型、参数名、构造子字段、`$n` 契约映射）、证明状态 code lens、折叠范围、选择范围。
- 增量分析：编译单元带有内容签名（文件哈希、`.settings`/挂载元数据、受信模块）。签名未变化时复用之前的 IR。按文件缓存的词法/语法分析产物以 `(file id, content hash)` 为键，并在复用时深拷贝，因此单文件编辑只会重新解析该文件。计数器（`parses`、`parse_hits`、`lowerings`、`signature_reuses`、耗时）通过 `AnalysisHost::stats()` 暴露，并在 `SUBL_TIMING=1` 时记录日志。

### 已知 LSP 缺口

<a id="known-lsp-gaps"></a>

- 降级以整个编译单元为单位：即使只改了一个文件，编辑也会重新降级其编译单元。目前还没有按文件降级的 API。
- 除非宿主 `@root` 内建出现在 IR 符号表中，否则悬停不会解析它们。
- 格式化只规范行尾空白和末尾换行；它不是完整的 pretty-printer。
- 取消只在消息之间协作式生效（服务器是单线程的），不会在编译中途取消。
- 类型层级尚未实现；调用层级已实现。

## 测试

<a id="tests"></a>

### 单元/集成测试

<a id="unitintegration-tests"></a>

```powershell
cargo test --workspace
```

### 一致性测试套件

<a id="conformance-suite"></a>

每个用例是一个目录：

```text
tests/conformance/cases/<name>/
├─ main.subl
├─ expect/stdout.txt        # exact stdout, including final newline
├─ expect/diagnostics.txt   # error codes, one per line
└─ out/                     # generated, ignored
```

`diagnostics.txt` 只比较 `Severity::Error` 级别的错误，并按产生顺序比较。如果产生了任何错误，就不会运行后端，只比较诊断。`diagnostics.txt` 为空的用例必须能编译并运行。

运行：

```powershell
cargo test -p subl-backend-js --test conformance
```

测试框架以有界并行度（最多 8 个工作线程）编译、生成、构建并运行用例。独立用例可以并发运行。

### 示例运行器

<a id="example-runner"></a>

```powershell
./scripts/run-examples.ps1
```

运行器会查找所有 `examples/**/main.subl`，编译它（若存在 `.settings` 则作为项目，否则作为文件），构建它，运行 `node dist/main.mjs`，并把 stdout 与 `expected.txt` 比较。它为每个示例打印 `PASS`/`FAIL`。

## 计时与性能

<a id="timing-and-performance"></a>

用以下方式启用阶段计时：

```powershell
$env:SUBL_TIMING = "1"
cargo run -p subl-frontend -- check examples/large-interpreter
```

前端会记录项目加载、解析、降级和总耗时，以及超过阈值的单个函数/扩展耗时。设置该变量后，LSP 也会记录增量分析计数器。参见 [`docs/spec/PERF.md`](../../docs/spec/PERF.md)。

## 格式化与 lint

<a id="formatting-and-linting"></a>

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

语言自带的格式化器刻意保持最小化（只处理行尾空白和末尾换行）。Rust 代码请使用仓库的 Rust 工具链。

## 实用工作流

<a id="practical-workflow"></a>

1. 用 `check` 检查项目是否存在解析/类型/证明错误。
2. 如果改动了语义，添加一个聚焦的一致性用例。
3. 需要检查类型、符号或证明事实时，使用 `emit --dump-ir`。
4. `build` 并运行 `node dist/main.mjs` 观察行为。
5. 提交前运行完整的一致性测试套件和 `scripts/run-examples.ps1`。

本 wiki 不会执行 `git commit`；仓库状态留给维护者审查。