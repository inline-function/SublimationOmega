# Sublimation Omega 中文 Wiki

[English version](../en/README.md) · [Wiki 首页](../README.md) · [快速入门](getting-started.md)

欢迎！这套文档用很白话的方式、从零教你 Sublimation Omega，
例子都很小，而且都能直接跑。

一句话理解这门语言：它是一门小小的函数式语言——值创建后不改变，
普通函数必须能停机，所有 IO 效果（打印、读写文件、联网）都被包进一个
明确的 `IO[T]`「说明书」里，只在程序最外层真正执行。在此之上，你还可以
给函数贴上小的逻辑保证（契约），让编译器运行前帮你检查。

## 从哪看起

- 第一次来？先看[快速入门](getting-started.md)。
- 准备学语言本身：
  - [基础](language/basics.md)——值、注释、`main`、`print`/`toStr`
  - [类型](language/types.md)——`Nat`/`Int`/`Rat`、结构体、联合、泛型
  - [函数与 lambda](language/functions.md)
  - [模式匹配](language/pattern-matching.md)——`when`、`is`、穷尽性
  - [Trait 与扩展](language/traits.md)
  - [模块](language/modules.md)——目录即模块、`.settings`、`mount`
  - [效果与 IO](language/effects.md)——`do`、`<-`、文件、并行
- 这门语言最特别的部分：[契约](language/contracts.md)与[证明](language/proofs.md)
  ——写得很温和，不需要数学学位。
- 参考与导览：
  [标准库](guides/standard-library.md)、
  [错误码](guides/errors.md)、
  [限制](guides/limitations.md)、
  [CLI 工具](tools/cli.md)、
  [示例导览](tools/examples.md)。

## 一个程序长什么样

程序是一个装着 `.subl` 文件的目录。编译是一条流水线：

```text
.subl 源码 --(subl-frontend)--> 二进制 IR (.sir) --(subl-backend-js)--> JavaScript --(node)--> 运行
```

第一天就要记住的约定：入口是一个叫 `main` 的函数，它返回一个 IO 动作：

```subl
fun main(): IO[Null] = print("hello")
```

```text
hello
```

这里的 `print` 是内置函数，它返回的 `IO[Null]` 值只是一张「等会儿要打印」
的说明书；只有因为它是 `main` 的返回值，运行时才真正执行它。
「说明书 vs 真正执行」这个小想法是整门语言的心脏，见[效果与 IO](language/effects.md)。

## 先说清楚的态度

本文档写的是编译器今天真实的行为。语言有棱角的地方（编译不过、
证明器暂时证不出的情况）我们会直说，主要集中在[限制](guides/limitations.md)
和[错误码](guides/errors.md)两页。
