# 入门

[English](../en/01-getting-started.md) | 中文

这一章只做一件事：让你把代码跑起来，并知道每个命令在干什么。

## 1. 环境

- Rust 1.87
- Node.js 24

检查版本：

```powershell
rustc --version
node --version
```

在仓库根目录构建一次：

```powershell
cargo build --workspace
```

构建后会得到：

```text
target/debug/subl-frontend.exe
target/debug/subl-backend-js.exe
target/debug/subl-lsp.exe
```

后面用 `target/debug/...` 直接运行，比每次 `cargo run` 快。

## 2. 最小程序

新建 `hello.subl`：

```subl
fun main(): IO[Null] = print("hello")
```

三个要点：

- 程序入口叫 `main`。
- `main` 的类型必须是 `IO[Null]`。
- `print` 本身返回 `IO[Null]`，所以 `=` 右边直接写它，不再需要 `do`。

## 3. 编译和运行

Sublimation Omega 分成前端和后端两段：

```text
.subl 源码
   │  subl-frontend emit
   ▼
.sir 二进制 IR
   │  subl-backend-js build
   ▼
JavaScript + Node 运行时
```

命令：

```powershell
# 1. 源码 -> 二进制 IR
target/debug/subl-frontend.exe emit hello.subl -o hello.sir

# 2. IR -> JavaScript
target/debug/subl-backend-js.exe build hello.sir -o dist

# 3. 运行
node dist/main.mjs
```

输出：

```text
hello
```

`.sir` 不是文本文件。想看内部结构可以加 `--dump-ir`：

```powershell
target/debug/subl-frontend.exe emit hello.subl -o hello.sir --dump-ir hello.ir.txt
```

也可以直接检查已有 `.sir`：

```powershell
target/debug/subl-frontend.exe dump hello.sir
```

## 4. 只做类型检查

```powershell
target/debug/subl-frontend.exe check hello.subl
```

成功输出：

```text
ok: hello.subl
```

失败时会给出错误码、文件、行列和说明：

```text
Error[E-NAME-UNKNOWN]: 未知函数 `prnt`
  --> hello.subl:1:29
```

`check` 不会生成 `.sir`，适合改代码时快速验证。

## 5. 使用标准库的项目

一旦代码里出现 `stdlib::` 或 `1..10`，项目就需要挂载标准库。

目录：

```text
my-project/
  .settings
  main.subl
```

`.settings`：

```text
mount stdlib ../../stdlib
```

路径是相对于 `my-project/` 的。项目放得越深，`..` 越多。

`main.subl`：

```subl
struct Item(name: Str, price: Nat)

fun total(items: stdlib::List[Item]): Nat =
    stdlib::listSum(stdlib::listMap(items, { item => item.price }))

fun main(): IO[Null] = do {
    var items = stdlib::Cons(
        Item("apple", 3),
        stdlib::Cons(Item("pear", 5), stdlib::Nil),
    )
    print(toStr(total(items)))
}
```

编译项目时要传**目录**，不能只传 `main.subl`，否则 `.settings` 不会被读取：

```powershell
target/debug/subl-frontend.exe check my-project
target/debug/subl-frontend.exe emit my-project -o demo.sir
target/debug/subl-backend-js.exe build demo.sir -o dist
node dist/main.mjs
```

输出：

```text
8
```

## 6. 挂载规则的一句话版本

- 单文件、不用模块、不用标准库：`check file.subl` 就够了。
- 用 `stdlib::`、用目录模块、用 `.settings`：`check 项目目录`。

在项目模式下，编译器会递归收集目录里的 `.subl` 文件。子目录会自动成为模块，例如 `tool/math.subl` 里的函数用 `tool::...` 调用。这个过程不需要 `import`。

## 7. 跑仓库里的示例

```powershell
.\scripts\run-examples.ps1
```

脚本会编译、发射并运行 `examples/` 下的每个项目，再和 `expected.txt` 对比。最后一行是：

```text
all examples passed
```

## 8. 下一步

- 想先学语法：[语法](02-syntax.md)
- 想理解数值和类型：[类型](03-types.md)
- 想直接写一个完整程序：[数据与模式](05-data-and-patterns.md)
- 想写契约：[契约](06-contracts.md)