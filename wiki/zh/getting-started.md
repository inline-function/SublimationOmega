# 入门

[English](../en/getting-started.md) | 中文

本页带你从一份检出走到一个可运行的程序，然后展示类型、契约与证明的最小有用示例。

## 1. 前置要求

- **Rust 1.87**（见 [`rust-toolchain.toml`](../../rust-toolchain.toml)）。
- **Node.js 24**，用于运行 JavaScript 输出与一致性测试套件。

在仓库根目录：

```powershell
cargo build --workspace
node --version
```

## 2. 最小的程序

[`examples/hello.subl`](../../examples/hello.subl) 的内容是：

```subl
// M0 sample: the smallest program that exercises the whole pipeline.
fun main(): IO[Null] = print("hello")
```

程序需要类型为 `IO[Null]` 的入口点。`print` 是签名为 `(Str) => IO[Null]` 的内置函数；
`toStr` 是另一个通用内置函数，类型为 `(Any) => Str`。

编译并运行：

```powershell
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -p subl-backend-js -- build hello.sir -o dist
node dist/main.mjs
```

预期输出：

```text
hello
```

中间文件是二进制 IR 包。后端还会生成 `dist/runtime.mjs`；`dist/main.mjs` 是你运行的文件。
这些命令记录在[工具](tooling.md)中。

## 3. 只检查而不生成

开发期间，先做类型检查：

```powershell
cargo run -p subl-frontend -- check examples/hello.subl
```

成功时的输出：

```text
ok: examples/hello.subl
```

`check` 接受一个或多个文件或目录。目录按项目编译；文件按单个编译单元编译。要查看 IR：

```powershell
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt
cargo run -p subl-frontend -- dump hello.sir
```

## 4. 使用标准库

大多数有用的程序都需要 `stdlib`。单个文件不会自动看到它；需要在项目中挂载。创建一个目录
（例如位于仓库根目录），并放入 `.settings` 文件。挂载路径相对于包含 `.settings` 的目录，
因此直接位于仓库根目录下的项目使用 `../stdlib`；`examples/<name>/` 下的示例使用
`../../stdlib`。

```text
my-project/
├─ .settings
└─ main.subl
```

`.settings`：

```text
mount stdlib ../stdlib
```

`main.subl`：

```subl
fun main(): IO[Null] = do {
    print(stdlib::strConcat("sum=", toStr(stdlib::sumTo(4))))
    print(toStr(stdlib::listSum(stdlib::range(1, 5))))
}
```

编译**目录**，而不是文件，这样挂载才会被看到：

```powershell
cargo run -p subl-frontend -- check my-project
cargo run -p subl-frontend -- emit my-project -o demo.sir
cargo run -p subl-backend-js -- build demo.sir -o dist
node dist/main.mjs
```

预期输出：

```text
sum=10
15
```

模块规则在[模块](modules.md)中说明。完整的 v1 API 在[标准库](stdlib.md)中。

## 5. 第一个数据类型与匹配

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]

fun length[T](xs: List[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(_, tail) -> 1 + length(tail)
}

fun main(): IO[Null] = do {
    var xs: List[Nat] = Cons(1, Cons(2, Cons(3, Nil)))
    print(toStr(length(xs)))
}
```

`is Cons(_, tail)` 测试构造子并绑定其字段。`_` 模式丢弃一个字段。`when` 必须穷尽；
`Nil` 加上 `Cons` 覆盖了这个联合。参见[语法](syntax.md#when-and-patterns)与[类型](types.md#unions)。

## 6. 第一个契约

```subl
fun safeDiv(a: Int, b: Int)<$2 != 0>: Int = a / b

fun main(): IO[Null] = do {
    print(toStr(safeDiv(10, 2)))
}
```

`<$2 != 0>` 是关于第二个参数的前置条件。调用 `safeDiv(10, 2)` 被接受，因为证明器
能建立 `2 != 0`。除数未知时，调用会以 `E-CANNOT-PROVE` 失败，除非调用方提供事实：

```subl
fun demo(b: Int)<b != 0>: Int = safeDiv(10, b)
```

关于 `$`、`$n`、后置条件与契约传播，参见[契约](contracts.md)。

## 7. 第一个证明

证明是块中的普通语句：

```subl
fun main(): IO[Null] {
    axiom p
    axiom p → q
    ∵ p ∴ q
    print("ok")
}
```

`∵ p ∴ q` 的意思是“由 `p` 推出 `q`”。自动证明器处理蕴含、合取、线性算术、量词实例化等。
参见[证明器](prover.md)。

## 8. 脚本模式

`.subs` 文件可以包含顶层语句。它们会被自动包裹进 `main`：

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

这就是 [`script-mode`](../../tests/conformance/cases/script-mode/main.subs) 一致性用例；
其输出先是 `5`，然后是 `10`。脚本仍需要项目目录才能看到已挂载的模块。

## 9. 开发循环

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./scripts/run-examples.ps1
```

`run-examples.ps1` 会编译并运行每个示例，并将输出与其 `expected.txt` 比较。一致性套件
是独立的：

```powershell
cargo test -p subl-backend-js --test conformance
```

如需编辑器支持，构建语言服务器：

```powershell
cargo build -p subl-lsp
# point your LSP client at target/debug/subl-lsp.exe
```

完整特性列表参见[工具](tooling.md)。

## 10. 接下来去哪

- 学习语法：[语法](syntax.md)。
- 理解数值行为：[类型](types.md#numbers)。
- 编写库：[函数](functions.md)与[模块](modules.md)。
- 编写规格并证明：[契约](contracts.md)与[证明器](prover.md)。
- 修复错误：[局限与排错](limitations.md#troubleshooting)。