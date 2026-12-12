# 基本语法

[返回中文 Wiki](../README.md) | [English](../../en/language/basics.md)

> 本页代码已在 `target/wiki-verify/basics/` 跑通，预期输出见页底。

## 源文件与入口

- `.subl`：普通源文件。顶层只放 `fun` / `struct` / `type` / `trait` / `axiom` 等声明。
- `.subs`：脚本文件。顶层可以直接写语句，编译器会自动包装成 `main`。
- 程序入口：

```subl
fun main(): IO[Null] = print("hello")
```

`main` 返回 `IO[Null]`；`print` 本身就是一个 `IO` 动作。

## 注释

```subl
// 行注释
/* 块注释
   可以跨行 */
```

## 值

```subl
0                 // Nat
7                 // Nat
1.5               // Rat（有理数）
"hello"           // Str
True              // Bool
False             // Bool
(1, "pair", True) // 三元组
```

`Int` 可以表示负数，但当前没有一元负号；写 `0 - 7`，见[当前限制](../guides/limitations.md)。

### 字符串

字符串支持 `\n`、`\t` 等转义。

**字符串不会做插值**：`"hello, $who"` 会原样输出 `hello, $who`。

```subl
var who = "world"
print(who)          // world
print("hello, $who") // hello, $who
```

需要拼接字符串时，挂载标准库后用 `strConcat`：

```subl
stdlib::strConcat("hello, ", who)
```

## 变量

用 `var` 声明。**当前没有赋值语句**，绑定后不能再改：

```subl
var n = 1
var m = n + 1
print(toStr(m))   // 2
```

写 `n = 2` 会得到语法错误（见[当前限制](../guides/limitations.md)）。需要“更新”时，重新声明一个新名字，或把变化写进递归函数。

## 运算

支持：

```text
+  -  *  /       算术
== != < <= > >=  比较
&& ||            布尔与、或
```

没有一元负号，也没有 `%` 取模：

- 负数：`0 - 7`
- 取模：`a - (a / b) * b`（在整除上下文中）

### `/` 的结果

`/` 默认产生 `Rat`：

```subl
print(toStr(7 / 2))       // 7/2
print(toStr(3 / 2))       // 3/2
```

如果期望类型是 `Nat` 或 `Int`，会使用整除：

```subl
var a = 7
var b = 2
var q: Nat = a / b
print(toStr(q))           // 3
```

`Rat` 用分数显示：

```subl
var r = 3.5
var s = 1.25
print(toStr(r + s))       // 19/4
print(toStr(r / s))       // 14/5
```

## 条件

`if` 的条件必须带括号，两个分支都返回值：

```subl
var label = if (n == 0) "zero" else "nonzero"
```

分支也可以写块：

```subl
if (n == 0) {
    print("zero")
} else {
    print("many")
}
```

块的值是最后一条表达式。

## 顺序执行 IO：`do`

`print` 是 `IO` 动作。多个 `IO` 动作要用 `do { ... }` 串起来：

```subl
fun main(): IO[Null] = do {
    print("a")
    print("b")
}
```

如果直接写函数块而不用 `do`：

```subl
fun main(): IO[Null] {
    print("a")
    print("b")
}
```

只有最后一条 `IO` 会执行，输出只有 `b`，编译器会给出 `W-UNUSED-IO` 警告。**看到这个警告，通常说明你漏了 `do`。**

## 一个完整例子

```subl
// 行注释
/* 块注释
   可以跨行 */

fun main(): IO[Null] = do {
    var who = "world"
    print(who)
    print("hello, $who")          // 字符串里的 $who 只是普通字符
    print("a\tb\nc")

    var n = 1
    var m = n + 1
    print(toStr(m))

    var a = 7
    var b = 2
    print(toStr(a + b))
    print(toStr(a - b))
    print(toStr(a * b))
    print(toStr(a / b))           // 默认 Rat：7/2
    var q: Nat = a / b
    print(toStr(q))               // 期望 Nat 时转换为整除：3
    print(toStr(a == b))
    print(toStr(a != b))
    print(toStr(a > b && b > 0))
    print(toStr(a == 7 || b == 7))

    var r = 3.5
    var s = 1.25
    print(toStr(r + s))
    print(toStr(r / s))
    print(toStr(3 / 2))           // 默认 Rat

    var t = (1, "pair", True)
    print(toStr(t is (Nat, Str, Bool)))
}
```

预期输出：

```text
world
hello, $who
a	b
c
2
9
5
14
7/2
3
false
true
true
true
19/4
14/5
3/2
true
```

## 保留字与运算符

以下标识符是关键字，不能用作变量名、字段名或模块名：

```text
fun struct type trait axiom theorem root impure mut var
if else when do is with apply run return by
forall exists True False Null
```

`@root` / `@theorem` 里的 `root`、`theorem` 也只作为注解出现。模块名与挂载名避免使用这些词。

常用运算符：

| 运算符 | 含义 | 备注 |
|---|---|---|
| `+ - * /` | 算术 | `/` 默认得到 `Rat`；需要整除时显式标注 `Nat` |
| `%` | 取模 | 只支持 `Nat` / `Int` |
| `-x` | 一元负号 | 结果是 `Int`；`Rat` 操作数保持 `Rat` |
| `!p` | 逻辑非 | `p` 必须是 `Bool` |
| `s[i]` | 字符串下标 | `i : Nat`，返回单字符 `Str`；需要挂载 stdlib |
| `== != < <= > >=` | 比较 | |
| `&& \|\|` | 布尔连接 | 不能把运算符单独留在行尾 |

## 已验证

- 探针：`target/wiki-verify/basics/main.subl`
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/basics -o target/wiki-verify/out/basics.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/basics.sir -o target/wiki-verify/out/basics
node target/wiki-verify/out/basics/main.mjs
```
