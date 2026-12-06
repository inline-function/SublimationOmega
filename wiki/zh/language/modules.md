# 模块与 mount

[返回中文 Wiki](../README.md) | [English](../../en/language/modules.md)

> 本页代码在 `target/wiki-verify/modules/` 和 `target/wiki-verify/script/` 跑通。

## 目录就是模块

没有 `import`。一个目录对应一个模块，目录名就是模块名：

```text
app/
├─ .settings          # mount tool
├─ main.subl          # 根模块
└─ tool/
   ├─ math.subl       # 模块 tool
   └─ deep/
      ├─ more.subl    # 模块 tool.deep
      └─ util.subl    # 模块 tool.deep
```

- 同一目录下的多个 `.subl` 文件属于同一个模块。
- 同一模块内的函数可以直接用裸名字调用。
- 其他模块用 `模块名::函数名` 调用。
- 嵌套模块用 `tool::deep::triple`。

## `.settings`

`.settings` 每一行写一个 mount：

```text
mount tool
```

表示把当前目录下的 `tool/` 目录挂载为模块 `tool`。

也可以指定路径：

```text
mount stdlib ../../../stdlib
```

路径相对于 `.settings` 所在的目录。

## 例子

`target/wiki-verify/modules/.settings`：

```text
mount tool
```

`tool/math.subl`：

```subl
fun six(n: Nat): Nat = tool::deep::triple(n * 2)
```

`tool/deep/more.subl`：

```subl
fun base(x: Nat): Nat = x + 1
```

`tool/deep/util.subl`：

```subl
fun triple(n: Nat): Nat = n * 3

fun describe(x: Nat): Str = toStr(base(x) + triple(x))
```

`main.subl`：

```subl
fun main(): IO[Null] = do {
    print(toStr(tool::six(2)))
    print(toStr(tool::deep::triple(3)))
    print(tool::deep::describe(2))
    var f = tool::deep::triple
    print(toStr(f(5)))
}
```

预期输出：

```text
12
9
9
15
```

注意 `describe` 直接调用同模块的 `base` 和 `triple`；它们虽然在不同文件里，但都属于模块 `tool.deep`。

## 编译整个项目

带 `.settings` 的目录要当成项目编译：

```powershell
cargo run -q -p subl-frontend -- check target/wiki-verify/modules
cargo run -q -p subl-frontend -- emit target/wiki-verify/modules -o modules.sir
```

如果只把 `main.subl` 当单文件传入，`tool::...` 不会被挂载，会找不到名字。

## `.subs` 脚本

`.subs` 文件允许顶层直接写语句：

```subl
print("script start")
var x = 2 + 3
print(toStr(x))
```

编译运行：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/script/main.subs -o script.sir
cargo run -q -p subl-backend-js -- build script.sir -o script-dist
node script-dist/main.mjs
```

预期输出：

```text
script start
5
```

`.subs` 适合小脚本；正式程序仍建议用 `main` 和模块。

## 已验证

- 探针：`target/wiki-verify/modules/`（含 `.settings`、子目录）、`target/wiki-verify/script/main.subs`
- 命令见上；项目输出为 `12 / 9 / 9 / 15`，脚本输出为 `script start / 5`。
