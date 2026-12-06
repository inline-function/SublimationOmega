# 模块与项目

[English](../en/08-modules.md) | 中文

Sublimation Omega 没有 `import`。项目目录本身就是模块树，编译器会递归收集所有 `.subl` 文件。

## 1. 单文件模式

不依赖标准库、不依赖其他目录时，可以直接编译一个文件：

```powershell
target/debug/subl-frontend.exe check hello.subl
target/debug/subl-frontend.exe emit hello.subl -o hello.sir
```

单文件模式的模块名是空字符串，所有顶层声明都在根命名空间。

## 2. 项目模式

目录：

```text
my-project/
  .settings
  main.subl
  tool/
    math.subl
    deep/
      util.subl
```

编译时要传目录：

```powershell
target/debug/subl-frontend.exe check my-project
target/debug/subl-frontend.exe emit my-project -o demo.sir
```

编译器会递归读取：

- 根目录的 `.subl`：模块名为空
- `tool/` 下的文件：模块名 `tool`
- `tool/deep/` 下的文件：模块名 `tool.deep`

**文件名不决定模块名，目录才决定模块名。** 例如 `tool/math.subl` 里的 `fun six` 调用方式是：

```subl
tool::six(2)
```

不是 `tool::math::six(2)`。

同一个目录下的多个 `.subl` 文件共享一个模块命名空间，可以直接互相调用，不需要限定名。

## 3. 目录就是模块

`tool/math.subl`：

```subl
fun triple(n: Nat): Nat = n * 3

fun six(n: Nat): Nat = triple(n * 2)
```

`main.subl`：

```subl
fun main(): IO[Null] = print(toStr(tool::six(2)))
```

输出：

```text
12
```

嵌套目录：

```text
tool/
  util.subl
  deep/
    util.subl
```

调用分别是：

```subl
tool::base(2)
tool::deep::triple(3)
```

`::` 只用于模块限定；字段和方法用 `.`。写成 `tool.deep.triple` 会报 `E-QUALIFIED-DOT`。

## 4. `.settings` 和挂载

`.settings` 用来把外部目录挂到当前项目：

```text
mount stdlib ../../stdlib
```

含义：

- `mount` 是关键字。
- `stdlib` 是挂载后的模块名。
- `../../stdlib` 是相对于 `.settings` 所在目录的路径。

挂载后，被挂载目录里的根文件属于模块 `stdlib`，子目录属于 `stdlib.xxx`。所以标准库函数写成：

```subl
stdlib::listLength(xs)
stdlib::listMap(xs, f)
```

如果只写：

```text
mount stdlib
```

默认路径是 `.settings` 所在目录下的 `stdlib/`。

路径不存在会在加载项目时直接报错。

## 5. 挂载不是复制

挂载只是把目录加入模块树，不会复制文件，也不会生成额外源码。修改被挂载目录里的文件，下一次编译就会看到变化。

一个项目可以挂多个库：

```text
mount stdlib ../../stdlib
mount mylib ../../mylib
```

调用：

```subl
stdlib::strLength("hello")
mylib::helper(1)
```

## 6. 嵌套 `.settings`

子目录也可以有自己的 `.settings`。它只影响该子目录下的收集过程，适合把一个大项目拆成多个独立单元。

大多数项目只需要在根目录写一个 `.settings`。如果你不确定，先用一个根配置。

## 7. `@root` 和受信模块

标准库里的 IO 原语用 `@root` 声明，没有函数体：

```subl
@root fun readLine(): IO[Str]
@root fun writeFile(path: Str, contents: Str): IO[Null]
```

这些函数由后端运行时提供。只有受信模块（挂载名为 `stdlib` 的模块树）可以声明 `@root`。

在普通项目里写：

```subl
@root fun evil(n: Nat): Nat
```

会报 `E-ROOT-NOT-TRUSTED`。

`@root` 函数可以用限定名调用，也可以直接使用裸名：

```subl
stdlib::readLine()
readLine()
```

前提是标准库已经挂载，并且名字可见。

## 8. `.subs` 脚本

`.subs` 是脚本模式。顶层可以写语句，编译器会自动包成 `main`：

```subl
fun twice(n: Nat): Nat = n * 2

var x = 2 + 3
print(toStr(x))
print(toStr(twice(x)))
```

输出：

```text
5
10
```

普通 `.subl` 文件顶层只能放声明；`.subs` 适合一次性脚本和小实验。

## 9. 项目编译的完整流程

```powershell
target/debug/subl-frontend.exe check my-project
target/debug/subl-frontend.exe emit my-project -o demo.sir
target/debug/subl-backend-js.exe build demo.sir -o dist
node dist/main.mjs
```

如果项目里有 `.settings`，`check` 和 `emit` 都要传目录，不能传单个文件，否则编译器不会加载挂载和子模块。

## 10. 常见模块错误

| 错误 | 原因 |
|---|---|
| `E-NAME-UNKNOWN` | 忘了模块限定，或模块没有挂载 |
| `E-QUALIFIED-DOT` | 用 `.` 写模块限定 |
| `E-ROOT-NOT-TRUSTED` | 在普通模块声明 `@root` |
| `E-DUPLICATE-DEF` | 同一模块里定义了同名函数/类型 |
| `E-TYPE-UNKNOWN` | 类型在另一个模块里但没写限定名 |

## 11. 一条实用规则

先问自己：

- 这个文件需要和别的文件共享声明吗？
- 需要标准库吗？
- 需要 `.settings` 吗？

只要有一个答案是“是”，就用**项目目录 + `.settings`**，不要用单文件命令。