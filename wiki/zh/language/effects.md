# 效果与 IO

[English](../../en/language/effects.md) · [基础](basics.md)

## 核心想法：说明书，不是动作本身

纯函数只是计算值。有副作用的事（打印、读文件、等网络）被包进
`IO[T]`：一个*动作说明书*，执行时产出 `T`。构造 `IO[T]` 不产生效果；
运行它才产生。

```subl
fun greetE(): IO[Str] = stdlib::readLine()
```

在有东西运行这个动作之前，什么都还没发生。只有两样东西会帮你运行：

1. `main` 把 `IO[Null]` 作为程序结果返回；
2. `do` 块里的 `<-` 绑定（下一节）。

## `do` 块与 `<-`

在 `do { ... }` 里，`var 名字 <- 动作` 会立即运行 `动作`，并把结果
绑到 `名字`。光秃秃的 `print(...)` 行也会按顺序运行：

```subl
fun main(): IO[Null] = do {
    print("name?")
    var name <- stdlib::readLine()
    print(stdlib::strConcat("hi ", name))
}
```

标准输入为 `Ada` 时：

```text
name?
hi Ada
```

`do { 表达式 }` 还能把纯表达式抬进 IO 上下文：
`var n <- do { 40 + 2 }` 绑到 `42`。

`do` 块里连续的 `print` 行自上而下执行。

## 基于 Result 的 IO

宿主层面的失败（文件不存在、网络出错）以值的形式返回，不抛异常：
`Result[T, Str]`——`Ok(值)` 或 `Err(消息)`。

```subl
fun main(): IO[Null] = do {
    var w <- stdlib::writeFileResult("note.txt", "saved")
    when(w) {
        is stdlib::Ok(_) -> print("wrote")
        is stdlib::Err(e) -> print(e)
    }
    var r <- stdlib::readFileResult("note.txt")
    when(r) {
        is stdlib::Ok(t) -> print(t)
        is stdlib::Err(e) -> print(e)
    }
    var p <- stdlib::ioPure(40 + 2)
    print(toStr(p))
}
```

```text
wrote
saved
42
```

## 标准库里的 IO 组合子

`stdlib/core.subl` 的 `@root` 原语（挂载后写作 `stdlib::`）包括：

- 纯值嵌入：`ioPure`、`ioOk`、`ioFail`、`ioResultFail`
- 文件与文本：`readLine`、`readFile`、`writeFile`、
  `readFileResult`、`writeFileResult`
- 并行：`par2`、`par2Plain`、`par2Result`、`parAll`、`parMap`
  （并发运行动作；结果仍以 `Result` 返回）
- 时间与控制：`ioDelay(ms, 值)`、`ioTimeout`、`ioCancelAfter`、
  `race2`、`raceAll`、`ioScope`、`ioFinally`
- 时钟/随机：`now(): IO[Int]`、`rand(): IO[Rat]`
- 流与服务端：`openRead`、`openWrite`、`openStdin`、
  `openTcp`/`openTls`、`listenTcp`/`listenTls`、`acceptTcp`、
  `readChunk`、`writeChunk`、`closeStream`、`withStream`

并行读两个文件的例子：

```subl
var both <- stdlib::par2Result(
    stdlib::readFileResult("a.txt"),
    stdlib::readFileResult("b.txt")
)
when(both) {
    is stdlib::Ok(pair) -> print(pair.first)
    is stdlib::Err(e) -> print(e)
}
```

## 循环：`repeatIO`、`forever`、`whileIO`

纯函数必须停机，所以无界循环活在 IO 里，并带 `@diverges` 标记
（来自 `stdlib/io.subl`）：

- `repeatIO(n, step)`——恰好运行 `step` 共 `n` 次（会停机）。
- `forever(step)`——无限运行。标了 `@diverges`。
- `whileIO(init, cond, step)`——IO 状态上的 while 循环。标了 `@diverges`。

```subl
stdlib::forever(stdlib::writeFile("log.txt", "tick"))
```

纯函数调用 `@diverges` 函数是错误（`E-DIVERGES-CALLED-FROM-PURE`）
——不停机永远混不进纯代码。

## 易踩的坑

- **忘了 `<-`**：`var x = stdlib::readLine()` 绑到的是*动作*本身，
  不是那行文本。你会得到 `IO[Str]` 而不是 `Str`——类型错误会提示你修。
- **只构造不运行**的动作什么也不做。只有 `do` 里的 `<-` 和 `main`
  的返回值会执行。
- **IO 契约**：`IO[...]` 返回函数上的后件可用 `subl-frontend io-contracts`
  审计——见[CLI 工具](../tools/cli.md)。
- 错误是值：用模式匹配 `Result`，别等着抛异常。
