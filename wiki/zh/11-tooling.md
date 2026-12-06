# 工具

[English](../en/11-tooling.md) | 中文

这一页是日常开发会用到的东西：编译命令、测试、LSP 和调试开关。

## 1. 构建

在仓库根目录：

```powershell
cargo build --workspace
```

得到：

```text
target/debug/subl-frontend.exe
target/debug/subl-backend-js.exe
target/debug/subl-lsp.exe
```

只构建某个 crate：

```powershell
cargo build -p subl-frontend
cargo build -p subl-backend-js
cargo build -p subl-lsp
```

## 2. 前端命令

### `check`

```powershell
target/debug/subl-frontend.exe check hello.subl
target/debug/subl-frontend.exe check my-project
```

只做词法、语法、类型、契约和证明检查，不生成 `.sir`。

成功：

```text
ok: hello.subl
ok: my-project
```

失败会输出诊断到 stderr，并返回非零退出码。

### `emit`

```powershell
target/debug/subl-frontend.exe emit hello.subl -o hello.sir
target/debug/subl-frontend.exe emit my-project -o demo.sir
```

生成二进制 IR。

想看可读 IR：

```powershell
target/debug/subl-frontend.exe emit hello.subl -o hello.sir --dump-ir hello.ir.txt
```

### `dump`

```powershell
target/debug/subl-frontend.exe dump hello.sir
```

把已有 `.sir` 渲染成文本。

## 3. 后端

```powershell
target/debug/subl-backend-js.exe build hello.sir -o dist
node dist/main.mjs
```

输出目录里会有 `main.mjs` 和 `runtime.mjs`。运行时需要 Node 24。

## 4. 测试

全部 Rust 测试：

```powershell
cargo test --workspace
```

一致性用例：

```powershell
cargo test -p subl-backend-js --test conformance
```

每个用例在 `tests/conformance/cases/<name>/`：

```text
main.subl
expect/stdout.txt
expect/diagnostics.txt
out/                 # 测试时生成
```

规则：

- 没有错误时，编译、发射并运行，stdout 必须和 `stdout.txt` 一致。
- 有错误时，只比较错误码，不运行。
- 依赖标准库的用例通过自己的 `.settings` 和 `stdlib` 挂载。

端到端示例：

```powershell
.\scripts\run-examples.ps1
```

它会跑 `examples/` 下每个带 `main.subl` 的项目，并和 `expected.txt` 比较。

## 5. 格式和 lint

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

语言本身没有独立的 CLI formatter；LSP 提供有限的格式化（去尾随空白、保证末尾换行）。

## 6. LSP

构建：

```powershell
cargo build -p subl-lsp
```

把编辑器的 LSP 客户端指向：

```text
target/debug/subl-lsp.exe
```

服务器使用 stdio JSON-RPC。stdout 只输出协议帧，日志写 stderr。

支持的功能：

- 诊断：push 和 pull
- hover、跳转定义、类型定义、引用、文档高亮
- 文档符号、工作区符号
- 补全（作用域和类型感知）
- 函数/构造子签名帮助
- rename 和 prepare rename（全局和局部）
- call hierarchy
- quick fix：未知名字、未知字段/方法、模块限定、穷尽性、缺失 `axiom`、策略切换
- 生成函数/struct/契约骨架
- 文档和范围格式化
- 语义 token
- inlay hints：推断类型、参数名、构造子字段、`$n` 契约映射
- proof 状态 code lens
- 折叠范围和选择范围

没有实现：

- type hierarchy
- 完整 pretty-printer
- 跨消息的编译中断（只在消息边界协作取消）

## 7. 增量分析

LSP 会缓存分析结果：

- 整个编译单元的内容签名不变时，直接复用上次的 IR。
- 单个文件变化时，只重新解析这个文件；其他文件的 lexer/parser 结果从缓存深拷贝。
- 打开未保存的 buffer 会覆盖磁盘版本。

设置：

```powershell
$env:SUBL_TIMING=1
```

LSP 会把解析命中、lowering 次数和耗时日志到 stderr。

注意：lowering 目前仍是整个编译单元级别。单文件编辑不会重新解析所有文件，但仍会重新 lower 整个单元。

## 8. 性能排查

前端也认 `SUBL_TIMING`：

```powershell
$env:SUBL_TIMING=1
target/debug/subl-frontend.exe check my-project
```

会打印：

```text
timing load=...
timing parse=...
timing lower=...
timing total=...
```

如果项目很大，先看是 parse 还是 lower 占大头。

## 9. 诊断阅读

诊断格式：

```text
Error[E-CODE]: 消息
  --> path:line:col
  note: ...
```

先看错误码，再看位置，最后看 note。

常见排查顺序：

1. 名字是否存在，模块是否挂载。
2. 类型是否匹配，泛型是否能推断。
3. `when` 是否穷尽。
4. 契约是否能证明。
5. 递归是否递减。

## 10. 开发命令汇总

```powershell
cargo build --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p subl-backend-js --test conformance
.\scripts\run-examples.ps1
```

需要 Rust 1.87、Node 24，以及能运行 PowerShell 的环境来跑仓库脚本。