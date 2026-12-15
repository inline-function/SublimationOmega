# 快速入门

[English version](../en/getting-started.md) · [Wiki 首页](README.md)

## 需要什么

- Rust 1.87 或更新（`cargo --version`）
- Node.js 24（`node --version`）——用来*运行*生成的 JavaScript
- 一个终端。下面命令在 PowerShell、bash、zsh 里都一样。

不需要额外装包：编译器就是仓库里的三个 crate，用 `cargo run` 直接构建。

## 第 1 步：建一个小项目

建一个目录，比如 `hello/`，里面放一个文件 `main.subl`：

```subl
fun main(): IO[Null] = print("hello")
```

整个程序就这么多。逐块拆开看：

- `fun main()` 声明了入口函数 `main`。
- `: IO[Null]` 表示「结果是一个 IO 动作，产出 `Null`（没有有用返回值）」。
- `print("hello")` 只是*构造*出这个动作——还没打印。打印发生在运行时
  执行 `main` 返回值的时候。

## 第 2 步：编译（源码 → IR → JavaScript）

在仓库根目录执行：

```sh
# 1. 前端：.subl -> 二进制 IR (.sir)
cargo run -p subl-frontend -- emit hello -o hello.sir

# 2. JS 后端：.sir -> 文件夹里的 ES 模块
cargo run -p subl-backend-js -- build hello.sir -o dist
```

注意：

- `emit` 既可以接**目录**（一个项目），也可以接单个文件。只要你的程序
  有多个文件、挂载标准库、或用到模块，就用目录形式——单个文件不认识
  `.settings`，`stdlib::...` 这类名字解析不了（见[模块](language/modules.md)）。
- 第一次 `cargo run` 会构建编译器；之后就很快了。
- 可选：`emit ... --dump-ir hello.ir.txt` 还会写一份可读的 IR 文本；
  以后用 `dump hello.sir` 可以随时打印出来。

## 第 3 步：运行

```sh
node dist/main.mjs
```

期望输出：

```text
hello
```

`dist/` 里有 `main.mjs`（你的程序）和 `runtime.mjs`（执行 IO 动作的小运行时）。

## 只检查不生成代码

```sh
cargo run -p subl-frontend -- check hello
```

看到 `ok: hello` 就说明没问题。`check` 会报类型错误、证不出的契约、
停机问题，但不生成任何文件。写代码时用它快速反馈，真正要跑时再 `emit`。

## 立刻试试函数

```subl
fun fib(n: Nat): Nat = if (n < 2) n else fib(n - 1) + fib(n - 2)

fun main(): IO[Null] = print(toStr(fib(10)))
```

输出：

```text
55
```

- `toStr` 是内置函数，把任何值转成 `Str`。
- `print` 只接受 `Str`，它返回的也是一个 IO 动作。

整个循环就这些。下一步看[基础](language/basics.md)。

## 脚本模式（`.subs`）——快速试片段

`.subs` 文件不需要写 `main`：顶层语句按顺序执行。

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

```text
5
10
```

编译方式和 `.subl` 文件一样。试片段时很顺手，成了再搬进正式程序。

## 第一天常踩的坑

| 现象 | 多半的原因 |
|---|---|
| `未知函数 stdlib.xxx` / `E-NAME-UNKNOWN` | 你 emit 的是单个文件而不是项目目录，或者标准库没挂载。见[模块](language/modules.md)。 |
| `node` 报找不到模块 | 后端那步没跑，或 `node` 的工作目录不对。用 `dist/` 所在目录运行 `node dist/main.mjs`。 |
| 没有 `else` 的 `if` 报类型错误 | 没有 `else` 的 `if` 分支必须是 `Null`，它是语句式的。要把 `if` 当表达式用，两边都要给值。 |
