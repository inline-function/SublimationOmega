# 命令行工具

[返回中文 Wiki](../README.md) | [English](../../en/tools/cli.md)

> 以下命令均实际执行过；帮助文本来自 `--help` 输出。

## `subl-frontend`

### `check`

```powershell
cargo run -q -p subl-frontend -- check <路径>...
```

- 路径可以是单个 `.subl` / `.subs` 文件，也可以是项目目录。
- 目录包含 `.settings` 时，会按项目读取 `mount`。
- 成功时每个路径打印 `ok: <path>`；有错误时打印诊断并返回非 0。

```powershell
cargo run -q -p subl-frontend -- check examples/hello.subl
cargo run -q -p subl-frontend -- check examples/calculator
```

### `emit`

```powershell
cargo run -q -p subl-frontend -- emit <入口> -o <输出.sir> [--dump-ir <文本>]
```

- `<入口>` 可以是文件或目录。
- `-o` 写二进制 IR。
- `--dump-ir` 额外写一份可读的 IR 文本，便于调试。

```powershell
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt
```

### `dump`

```powershell
cargo run -q -p subl-frontend -- dump <输入.sir>
```

打印 `.sir` 的文本表示，开头类似：

```text
Sublimation Omega IR
format: 1
schema: ...
compiler: subl-frontend 0.1.0
...
entry: main
```

### 顶层帮助

```text
Usage: subl-frontend.exe <COMMAND>

Commands:
  check  Type-check source files and report diagnostics
  emit   Compile a source file into a binary IR package
  dump   Print a deterministic text rendering of an existing IR package
```

## `subl-backend-js`

### `build`

```powershell
cargo run -q -p subl-backend-js -- build <输入.sir> -o <输出目录> [--sourcemap]
```

- 生成 `main.mjs` 和 `runtime.mjs` 等文件。
- `--sourcemap` 目前是保留参数（帮助中写作 “Reserved for source map emission”），本 wiki 不依赖它。
- 最后用 Node 运行 `main.mjs`。

```powershell
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

### 顶层帮助

```text
Usage: subl-backend-js.exe <COMMAND>

Commands:
  build  Lower an IR package into runnable ES modules
```

## 完整流程

```powershell
cargo run -q -p subl-frontend -- check examples/hello.subl
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

```text
ok: examples/hello.subl
hello.sir
dist
hello
```

## 退出码

- `0`：成功。
- `1`：前端报告了至少一个 `Error`，或 `emit` 因错误拒绝写 IR。
- `2`：CLI 自身错误（例如文件读取失败、参数错误）。

## 说明

- `cargo run -q` 会先编译 Rust 工具；第一次会慢一些。
- `--` 后面的参数才是传给 `subl-frontend` / `subl-backend-js` 的。
- 本 Wiki 不覆盖 LSP；相关代码在 `crates/subl-lsp/`。

## 已验证

- `check`、`emit`、`dump`、`build`、`node` 均已运行。
- 帮助文本来自实际 `--help`。
- 探针：`target/wiki-verify/hello/`、`target/wiki-verify/out/hello2.ir.txt`。
