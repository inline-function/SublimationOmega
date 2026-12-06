[English](../en/modules.md) | 中文

# 模块

<a id="modules"></a>

Sublimation Omega **没有 import 语句**。模块是目录，可见性由项目布局和 `.settings` 挂载决定。模块中的每个 `.subl` 文件都属于该模块；文件名不会创建子模块。

## 目录模块

<a id="directory-modules"></a>

一个项目就是一棵目录树：

```text
my-app/
├─ .settings
├─ main.subl
├─ util.subl
└─ tool/
   └─ math.subl
```

如果 `.settings` 包含：

```text
mount tool
```

那么 `tool/` 就是模块 `tool`。`main.subl` 和 `util.subl` 都属于根模块。限定访问使用 `::`：

```subl
fun main(): IO[Null] = print(toStr(tool::six(2)))
```

```subl
// tool/math.subl
fun triple(n: Nat): Nat = n * 3
fun six(n: Nat): Nat = triple(n * 2)
```

一致性用例 [`modules`](../../tests/conformance/cases/modules/main.subl) 正是采用这一布局，并输出 `12`。

当项目以目录方式编译时，根目录下的子目录也会成为模块。主要需要 `.settings` 文件来**挂载**目录树之外的目录（例如 `stdlib`），或重命名目录。

### 嵌套模块

<a id="nested-modules"></a>

挂载是递归的。模块目录可以拥有自己的 `.settings`：

```text
nested-settings/
├─ .settings            mount app
└─ app/
   ├─ .settings         mount core
   ├─ base.subl
   └─ core/
      ├─ .settings      mount deep ./nested
      ├─ core.subl
      └─ nested/
         ├─ .settings   mount leaf ./sub
         ├─ ops.subl
         └─ sub/
            └─ leaf.subl
```

名称通过 `::` 嵌套：

```subl
app::base(1)
app::core::value()
app::core::deep::inc(4)
app::core::deep::leaf::twice(6)
```

这就是 [`nested-settings`](../../tests/conformance/cases/nested-settings/main.subl)。

## `.settings`

<a id="settings"></a>

该格式按行组织：

```text
// comment
mount stdlib ../../stdlib
mount tool
mount app ./src/app
```

一条 `mount` 行具有以下形式：

```text
mount <name> [<path>]
```

- `<name>` 成为模块名（或当前模块下的子段）。
- `<path>` 相对于包含该 `.settings` 文件的目录。
- 若省略 `<path>`，则默认为与 `<name>` 同名的同级目录。
- 目标必须存在；否则项目加载失败。
- 空行和以 `//` 开头的行会被忽略。
- 同一文件中重复的挂载名，第一次之后的会被忽略。

编译器会跳过隐藏目录以及常规构建目录 `out`、`target` 和 `node_modules`。已显式挂载的目录不会再作为自动模块被收集。

## 项目模式与单文件模式

<a id="project-mode-vs-single-file-mode"></a>

当你传入**目录**时，前端会选择项目模式：

```powershell
cargo run -p subl-frontend -- check my-app
cargo run -p subl-frontend -- emit my-app -o app.sir
```

如果传入单个文件，则只编译该编译单元：

```powershell
cargo run -p subl-frontend -- check examples/hello.subl
```

单个文件看不到同级文件或已挂载的模块。因此，使用 `stdlib` 的示例都会包含 `.settings` 文件，并由示例运行器以目录方式编译。有些项目使用空 `.settings` 或仅含注释的 `.settings`，只是为了强制启用项目模式：

```text
// Force project mode so root subdirectories become modules.
```

[`module-types`](../../tests/conformance/cases/module-types/main.subl) 正是通过这种方式保留它的两个模块 `a` 和 `b`。

## 限定名

<a id="qualified-names"></a>

`::` 是唯一的模块限定符：

```subl
stdlib::listLength(xs)
tool::deep::triple(3)
a::User("x")
```

用 `.` 做模块限定会得到 `E-QUALIFIED-DOT`：

```subl
stdlib.List      // error: use stdlib::List
```

限定名适用于：

- 函数：`tool::six(2)`；
- 函数值：`var f = tool::base`；
- 类型：`var u: a::User = a::make()`；
- 构造子：`a::User("c")`；
- 模式：`is a::User(n)`；
- `axiom` 与自定义命题。

### 模块作用域内的类型名

<a id="module-scoped-type-names"></a>

两个模块可以定义同名类型：

```subl
// a/user.subl
struct User(name: Str)

// b/user.subl
struct User(name: Str, age: Nat)
```

`a::User` 与 `b::User` 是不同的类型。在模块内部，非限定名按以下顺序解析：

1. 当前模块；
2. 外层模块（父模块，然后是根模块）；
3. 若写有显式限定名，则解析到该名。

参见 [`module-types`](../../tests/conformance/cases/module-types/main.subl)，它输出 `a`、`b`、`2`、`c`。

顶层 `axiom` 属于声明它们的模块，其类型在该模块中解析。

## 脚本模式（`.subs`）

<a id="script-mode-subs"></a>

`.subs` 文件是脚本。它可以同时包含声明和顶层语句；编译器会把这些语句包装进一个 `main`，并像 `do` 块那样对它们排序执行：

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

这就是 [`script-mode/main.subs`](../../tests/conformance/cases/script-mode/main.subs)。脚本仍然可以属于某个项目并看到已挂载的模块，因为模块可见性是项目范围的。

## 受信 `stdlib` 挂载

<a id="the-trusted-stdlib-mount"></a>

只有在**项目根目录下名为 `stdlib` 的挂载**才会创建受信模块。标准库用 `@root` 声明宿主原语；用户代码不能这样做：

```subl
@root fun myEffect(): IO[Null]   // E-ROOT-NOT-TRUSTED in user code
```

常见的挂载写法如下（路径相对于项目目录；这一条来自 `examples/<name>/` 下的示例）：

```text
mount stdlib ../../stdlib
```

它使 `stdlib::readLine`、`stdlib::List`、`stdlib::Cons` 等可用。`@root` 原语也可以用裸名调用（`readLine()`），泛型根原语还可以作为值使用（`ioPure[Nat]`）。参见 [IO](io.md#roots) 和 [stdlib](stdlib.md)。

## 常见模块错误

<a id="common-module-errors"></a>

| 代码 | 原因 |
|---|---|
| `E-QUALIFIED-DOT` | 使用了 `.` 而不是 `::` |
| `E-UNKNOWN-FIELD` / `E-UNKNOWN-METHOD` | 看起来像限定名的名称既不是模块也不是字段 |
| `E-ROOT-NOT-TRUSTED` | 在受信 `stdlib` 挂载之外使用 `@root` |
| `E-NAME-UNKNOWN` | 缺少挂载、模块名错误，或非限定名不在其模块内 |
| `E-DUPLICATE-DEF` | 两个声明具有相同的限定名 |
| `E-ALIAS-CYCLE` | 类型别名在整个项目范围内形成环 |

如果一个项目单独编译能通过，但作为目录中的一部分却不行，请检查是否误把项目目录当成了单个文件来编译。