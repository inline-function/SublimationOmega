# 模块

[English](../../en/language/modules.md) · [快速入门](../getting-started.md)

## 目录就是模块

一个项目就是一个目录。传给 `emit`（或 `check`）的目录会被整体
编译成一个项目。子目录自动成为子模块，同一目录里的文件彼此可见。

布局示例：

```text
myproj/
  .settings          （mount 行，见下）
  main.subl
  tool/
    math.subl
    deep/
      util.subl
```

用 `::` 限定名引用子模块里的东西：

```subl
fun main(): IO[Null] = print(toStr(tool::six(2)))
```

其中 `tool/math.subl` 写着：

```subl
fun triple(n: Nat): Nat = n * 3
fun six(n: Nat): Nat = triple(n * 2)
```

输出：

```text
12
```

嵌套同理：`tool::deep::triple(3)`。

## `.settings` 与 `mount`

项目的 `.settings` 文件声明 mount——把外部目录挂到某个名字下面：

```text
mount stdlib ../../stdlib
```

标准库就是这样变成 `stdlib::listLength(...)` 等的。路径相对于
`.settings` 所在目录。mount 只写名字（`mount tool`）表示挂载同名
兄弟目录。

**重要：** 要编译*目录*，不是单个文件：

```sh
cargo run -p subl-frontend -- emit myproj -o out.sir   # 正确
cargo run -p subl-frontend -- emit myproj/main.subl -o out.sir  # mount 会被忽略！
```

emit 单个文件只编译那一个文件，不读任何项目设置——`stdlib::...`
和模块限定名都会找不到（`E-NAME-UNKNOWN`）。这是第一天最常见的意外。

## 限定名到处用

模块限定对函数、类型、构造子、模式都一样：
`stdlib::List[Nat]`、`stdlib::Cons(1, stdlib::Nil)`、
`is stdlib::Ok(v) -> ...`。

单独的 `.` 是给值取字段/调方法（`u.name`、`xs.filter`）的；
`::` 是模块限定。写成 `stdlib.listLength` 会报 `E-QUALIFIED-DOT`。

## `.settings` 里的 profile 与预算

还有两行你可能会见到：

```text
profile kernel
budget 8000
steps 200000
```

- `profile kernel` 限制这个模块子树里能用的证明策略
  （禁用 `#auto`/`#blast` 等重搜索策略）——见[证明](proofs.md)。
- `budget`/`steps` 设置项目的证明器墙钟/步数预算
  （`check` 的 CLI 参数优先级更高）。

## 受信标准库与 `@root`

只有挂载名为 `stdlib` 的子树才被信任声明 `@root`（宿主原语）。
在别处声明 `@root` 会报 `E-ROOT-NOT-TRUSTED`。这是有意的：让宿主
能力可审计。见[标准库导览](../guides/standard-library.md)。

## 易踩的坑

- emit 单个文件而不是项目目录（见上）。
- 用 `.` 而不是 `::` 做命名空间限定（`E-QUALIFIED-DOT`）。
- mount 里多个文件顶层定义重名：`E-DUPLICATE-DEF`。
- 引用既不是项目子目录、也没 mount 的子模块：名字解析不到
  （`E-NAME-UNKNOWN`）。
