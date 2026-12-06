# IO 与 `do`

[返回中文 Wiki](../README.md) | [English](../../en/language/effects.md)

> 本页代码在 `target/wiki-verify/io/` 跑通（需要标准库）。

## IO 是类型

```subl
fun main(): IO[Null] = print("hello")
```

- `print(s)` 的类型是 `IO[Null]`。
- `readFile(path)` 的类型是 `IO[Str]`。
- `IO[T]` 表示“执行后得到 T 的动作”，动作本身是值。

`toStr`、`strConcat`、`strUpper` 等是纯函数，不是 `IO`。

## `do` 顺序执行

```subl
fun main(): IO[Null] = do {
    print("a")
    print("b")
}
```

输出：

```text
a
b
```

如果不用 `do`：

```subl
fun main(): IO[Null] {
    print("a")
    print("b")
}
```

只有最后一条 `IO` 执行，输出只有 `b`，并出现 `W-UNUSED-IO` 警告。

## `<-` 绑定 IO 的结果

```subl
fun main(): IO[Null] = do {
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

- `var x <- action`：执行 `action`，把结果绑定到 `x`。

要用一个 IO 动作的结果，必须用 `<-`。

## 文件与标准输入

先挂载标准库：

```text
mount stdlib ../../../stdlib
```

```subl
fun main(): IO[Null] = do {
    print("start")
    stdlib::writeFile("wiki-io-note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("wiki-io-note.txt")
    print(text)
    var name <- stdlib::readLine()
    print(stdlib::strConcat("hi, ", name))
    print("done")
}
```

运行：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/io -o io.sir
cargo run -q -p subl-backend-js -- build io.sir -o io-dist
"Omega" | node io-dist/main.mjs
```

预期输出：

```text
start
HELLO OMEGA
hi, Omega
done
```

文件路径相对于运行 `node` 时的工作目录。

## 当前没有 `@impure`

`@` 只接受 `@root` 和 `@theorem`。不要写 `@impure`；副作用通过 `IO[T]` 类型表达。

## 完整例子

```subl
// IO 动作是值；`do { ... }` 把它们串起来。
fun main(): IO[Null] = do {
    print("start")
    stdlib::writeFile("wiki-io-note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("wiki-io-note.txt")
    print(text)
    var name <- stdlib::readLine()
    print(stdlib::strConcat("hi, ", name))
    print("done")
}
```

`.settings`：

```text
mount stdlib ../../../stdlib
```

预期输出：

```text
start
HELLO OMEGA
hi, Omega
done
```

## 已验证

- 探针：`target/wiki-verify/io/`（含 `.settings`）
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/io -o target/wiki-verify/io-run/io.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/io-run/io.sir -o target/wiki-verify/io-run/dist
cmd /c "echo Omega|node target/wiki-verify/io-run/dist/main.mjs"
```
