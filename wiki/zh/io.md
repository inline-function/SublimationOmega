[English](../en/io.md) | 中文

# IO 与效果

<a id="io-and-effects"></a>

Sublimation Omega 是纯的：函数返回值，效果由 `IO[T]` 值描述。`IO[T]` 是一个动作：运行时它产生一个 `T` 或失败。宿主运行 `main` 返回的动作。

## `IO` 类型

<a id="the-io-type"></a>

```subl
IO[Null]
IO[Str]
IO[Result[Str, Str]]
```

`IO[T]` 是协变的。宿主运行时把 IO 动作表示为一个异步 thunk（`{ run: async () => value }`）。语言本身没有 `async` 关键字；异步性只是运行时的执行细节。

入口点是：

```subl
fun main(): IO[Null] = print("hello")
```

宿主会等待 `main` 的动作。既没有 `main` 也没有脚本包装的程序没有入口点。

## `print` 与 `toStr`

<a id="print-and-tostr"></a>

它们是编译器内建，不是 `stdlib` 函数：

```subl
print: (Str) => IO[Null]
toStr: (Any) => Str
```

`print` 向 stdout 写入一行。`toStr` 把任意值转换为字符串；对于 `Rat`，非整数值打印为 `3/2` 这样的形式，整数值打印为 `2`。

```subl
print(toStr(1 + 2))
```

## `do` 与串行

<a id="do-and-sequencing"></a>

`do { ... }` 是显式的 IO 串行作用域。末尾表达式之前的裸 IO 表达式会按顺序执行：

```subl
fun main(): IO[Null] = do {
    print("first")
    print("second")
}
```

没有 `do` 时，普通块**不会**执行末尾表达式之前的裸 IO 语句。它们会被丢弃，检查器会发出 `W-UNUSED-IO`：

```subl
fun main(): IO[Null] {
    print("not run")   // W-UNUSED-IO
    print("run")       // block value, executed by the host
}
```

规则：

- `do` 块的值是它的末尾表达式，该表达式必须是 `IO`。
- `do` 内的嵌套块继承其串行行为，包括 `if`/`when` 分支。
- `do` 之外的普通块返回其末尾表达式；更早的裸 IO 表达式不会执行。
- 只要期望类型是 IO 动作，`do` 可以出现在任何期望表达式的位置。

## 用 `<-` 绑定

<a id="binding-with-"></a>

`var x <- action` 运行一个 IO 动作，并以内联方式绑定其结果：

```subl
fun main(): IO[Null] = do {
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

- 右侧表达式的类型必须是 `IO[T]`；否则报 `E-IO-EXPECTED`。
- `x` 的类型是 `T`。
- 该绑定会把动作排在块中其余部分之前执行。
- `<-` 中不支持解构；会报 `E-DESTRUCTURE-BIND`。

标准的文件示例是 [`examples/text-io/main.subl`](../../examples/text-io/main.subl)：

```subl
fun main(): IO[Null] = do {
    stdlib::writeFile("note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

## 纯动作与空动作

<a id="pure-and-empty-actions"></a>

零参数 lambda 可以通过纯包装用作 `IO[A]`：

```subl
fun main(): IO[Null] = {}

fun answer(): IO[Nat] = { 42 }
```

`{}` 的类型是 `Null`；检查器会插入 `IO.pure`。当期望 `IO[A]` 时，`() => A` 也适用。

显式构造子以根原语形式提供：

```subl
stdlib::ioPure(42)        // IO[Nat]
stdlib::ioOk(42)          // IO[Result[Nat, Str]]
stdlib::ioFail("boom")    // IO[Null]
stdlib::ioResultFail("x") // IO[Result[Null, Str]]
```

## 根原语

<a id="roots"></a>

宿主原语在 `stdlib/core.subl` 中用 `@root` 声明，并由 JavaScript 后端实现。它们是受信的：用户代码不能声明 `@root`（`E-ROOT-NOT-TRUSTED`）。

基本根原语：

| 根原语 | 类型 |
|---|---|
| `strConcat` | `(Str, Str) => Str` |
| `strLength` | `(Str) => Nat` |
| `strUpper` | `(Str) => Str` |
| `readLine` | `() => IO[Str]` |
| `readFile` | `(Str) => IO[Str]` |
| `writeFile` | `(Str, Str) => IO[Null]` |
| `readFileResult` | `(Str) => IO[Result[Str, Str]]` |
| `writeFileResult` | `(Str, Str) => IO[Result[Null, Str]]` |
| `now` | `() => IO[Int]` |
| `rand` | `() => IO[Rat]` |
| `absInt` | `(Int) => Nat` |
| `powNat`, `minNat`, `maxNat` | `(Nat, Nat) => Nat` |
| `hostDouble` | `(Nat) => Nat` |
| `jsonGet`, `jsonAt`, `jsonToStr` | 字符串/JSON 辅助函数 |

根原语可以用裸名或限定名调用：

```subl
fun main(): IO[Null] = do {
    var line <- readLine()
    var line2 <- stdlib::readLine()
    print(line)
    print(line2)
}
```

根原语可以作为函数值使用。泛型根原语是多态的，可以显式实例化：

```subl
var pureNat = stdlib::ioPure[Nat]
```

`@root` 声明可以携带 trait 约束；调用点会检查该约束，不满足时报 `E-TRAIT-NOT-SATISFIED`。原生原语不需要字典实参。

传给 `readFile`/`writeFile` 的路径是宿主路径，相对于进程工作目录解析。

## 错误即值

<a id="errors-as-values"></a>

没有 `panic`。可恢复的失败使用 `Result[T, E]`：

```subl
fun main(): IO[Null] = do {
    var r <- stdlib::readFileResult("missing.txt")
    print(when(r) {
        is stdlib::Ok(text) -> text
        is stdlib::Err(message) -> message
    })
}
```

对于标准根原语，错误通道是 `Str`。`Result` 是普通的库类型；参见 [stdlib](stdlib.md#result)。

## 并发

<a id="concurrency"></a>

运行时为 IO 动作提供组合子：

| 根原语 | 行为 |
|---|---|
| `par2Plain[A, B](IO[A], IO[B])` | 并行运行两个普通动作；`Result[Pair[A, B], Str]` |
| `par2[A, B](IO[Result[A, Str]], IO[Result[B, Str]])` | 并行运行两个可失败动作并聚合结果 |
| `par2Result(IO[Result[Str, Str]], IO[Result[Str, Str]])` | 字符串特化的并行结果 |
| `parAll[A](List[IO[Result[A, Str]]])` | 运行一组可失败动作；`Result[List[A], Str]` |
| `parMap[A, B](List[A], (A) => IO[Result[B, Str]])` | 为每个元素运行一个可失败动作；`Result[List[B], Str]` |
| `race2[A](IO[A], IO[B])` | 首个成功者胜出，取消另一个 |
| `raceAll[A](List[IO[A]])` | 首个成功者胜出，取消其余 |
| `ioScope[A](IO[A])` | 子动作的层级取消作用域 |
| `ioFinally[A](IO[A], IO[Null])` | 无论动作成功还是失败都运行清理 |
| `ioTimeout[A](Nat, IO[A])` | 超时；`Err("timeout")` |
| `ioCancelAfter[A](Nat, IO[A])` | 延迟后取消 |
| `ioDelay[A](Nat, A)` | 延迟后产生一个值 |

取消会通过 `bind`、`then`、`map`、`par2`、`parAll` 和 `parMap` 传播。取消在语言中不是异常；它由运行时处理，并通过相应的结果或作用域体现出来。

## 流、TCP 与 TLS

<a id="streams-tcp-and-tls"></a>

流是在 `stdlib/core.subl` 中声明的句柄：

```subl
struct Stream(handle: Nat)
struct Chunk(data: Str, eof: Bool)
struct Server(handle: Nat)
```

| 根原语 | 用途 |
|---|---|
| `openRead`, `openWrite` | 文件流 |
| `openStdin` | 标准输入流 |
| `readChunk(stream, maxBytes)` | `IO[Result[Chunk, Str]]` |
| `writeChunk(stream, text)` | `IO[Result[Null, Str]]` |
| `closeStream(stream)` | `IO[Null]` |
| `withStream(stream, body)` | 运行主体，并在成功、失败或取消时关闭流 |
| `openTcp(host, port)` | TCP 客户端 |
| `openTcpTimeout(host, port, ms)` | 带超时的 TCP 客户端 |
| `openTls(host, port, ca)` | 带可选 CA 校验的 TLS 客户端 |
| `openTlsTimeout(host, port, ca, ms)` | 带超时的 TLS 客户端 |
| `listenTcp(host, port)` | TCP 服务端 |
| `listenTls(host, port, cert, key)` | TLS 服务端（PEM 证书与私钥） |
| `acceptTcp(server)` | 接受一个连接 |
| `acceptTcpTimeout(server, ms)` | 带超时地接受连接 |
| `acceptTcpMany(server, count)` | 接受限定数量的连接 |
| `localPort(server)` | 查询已绑定的端口 |
| `closeServer(server)` | 关闭服务端 |

`tests/conformance/cases/` 中的目录示例覆盖普通流、stdin、TCP echo、多客户端、TLS 校验和超时：`io-stream`、`io-stdin-stream`、`io-tcp-echo`、`io-tcp-multi`、`io-tls-echo`、`io-tls-verify`、`io-net-timeout`。

## IO 实用建议

<a id="practical-io-advice"></a>

- 把多步效果放进 `do { ... }`；需要结果时使用 `<-`。
- 记住 `print` 返回 `IO[Null]`；普通块中位于末尾表达式之前的裸 `print` 会被丢弃。
- 当失败需要处理时，优先使用 `readFileResult`/`writeFileResult`。
- 尽可能使用 `withStream`，而不是手动调用 `closeStream`。
- 使用 `ioScope` / `ioFinally` 做结构化清理，而不是临时拼凑取消逻辑。
- `main` 必须返回 `IO[Null]`；`.subs` 脚本会自动获得包装。