# Sublimation Omega 语言 Wiki

[English](../en/README.md) | 中文

Sublimation Omega 是一门很小的静态类型函数式语言。它把三件事放在语言本身：

- **纯函数**：函数没有隐藏副作用，输入决定输出。
- **必须停机**：递归必须能让某个参数在结构上变小；编译器会检查。
- **契约在源码里**：前置条件、后置条件、结构体约束和 `@theorem` 都由内置证明器检查。

副作用统一放在 `IO[T]` 里。`var` 只绑定一次，没有赋值，也没有 `for`/`while`。

## 读完这套 Wiki 你能做什么

- 安装工具链，编译并运行第一个程序。
- 看懂并写出 `struct`、联合、泛型、`trait`、lambda 和模式匹配。
- 用前置/后置条件描述函数，并知道证明器什么时候能自动证明。
- 组织多模块项目，使用标准库，处理文件、并发和流。
- 遇到报错时知道先看哪里。

## 阅读顺序

1. [入门](01-getting-started.md) —— 工具链、第一个程序、项目目录
2. [语法](02-syntax.md) —— 字面量、表达式、语句、模式、优先级
3. [类型](03-types.md) —— `Nat`/`Int`/`Rat`、子类型、联合、泛型
4. [函数与 trait](04-functions.md) —— 函数、lambda、递归、扩展、trait
5. [数据与模式](05-data-and-patterns.md) —— `struct`、联合、`when`、穷尽性
6. [契约](06-contracts.md) —— 前置条件、后置条件、`$`、`$n`
7. [证明](07-proofs.md) —— 命题、策略、归纳、定理
8. [模块与项目](08-modules.md) —— 目录模块、`.settings`、`.subs`
9. [IO](09-io.md) —— `IO[T]`、`do`、`<-`、文件、并发、流
10. [标准库](10-stdlib.md) —— List、Option、Result、Set、Map、Math、String
11. [工具](11-tooling.md) —— CLI、测试、LSP、增量分析
12. [示例导览](12-examples.md) —— 仓库里每个示例在演示什么
13. [错误与限制](13-errors-and-limits.md) —— 常见报错、排查清单、边界

## 两个约定

- 代码里的 `stdlib::` 表示标准库。用到它时，项目目录需要挂载 `stdlib`，下一章会讲。
- 代码里的 `print` 和 `toStr` 是编译器内建函数，不需要挂载标准库。

## 一段完整代码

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
    print(toStr(stdlib::listSum(1..5)))
}
```

输出：

```text
8
15
```

如果现在还有看不懂的符号，不用担心。后面每一章都会从最小例子开始解释。