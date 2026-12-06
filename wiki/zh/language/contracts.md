# 契约（前置 / 后置条件）

[返回中文 Wiki](../README.md) | [English](../../en/language/contracts.md)

> 本页代码在 `target/wiki-verify/contracts/` 跑通。

## 前置条件

写在参数表后、返回类型前：

```subl
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b
```

`<b != 0>` 是**调用点义务**：每次调用 `safeDiv` 时，编译器都要能证明第二个实参不为 0。

```subl
var a = 10
var b = 2
axiom b != 0
print(toStr(safeDiv(a, b)))   // 5
```

如果证明不了，会得到 `E-CANNOT-PROVE`（无法证明函数的前件）。

## 后置条件

写在返回类型后：

```subl
fun pin(n: Nat)<$1 > 0>: Nat<$ = $1 + 1> = n + 1
```

- `<$1 > 0>`：前置条件，`$1` 是第一个参数。
- `<$ = $1 + 1>`：后置条件，`$` 是函数返回值，`$1` 是第一个参数。
- 调用之后，后置条件会作为事实进入上下文：

```subl
var n = 3
axiom n > 0
var y = pin(n)
∴ y = n + 1
print(toStr(y))   // 4
```

## 命名参数

后置条件里也可以直接写参数名：

```subl
fun check(n: Int)<n > 0>: Int<n + n > 0> = n + n
```

调用：

```subl
var k: Int = 1
var z = check(k)
∴ k + k > 0
print(toStr(z))   // 2
```

## `$n` 编号

- `$1`、`$2`…… 指第 1、2 个参数。
- `$` 在后件里指返回值。
- `$` 只能出现在后件或隐式单参 lambda 中；在别处写 `$` 会得到 `E-DOLLAR-OUTSIDE-POST`。

## 函数值保留契约

把函数赋给变量后，契约仍然有效：

```subl
var f = safeDiv
print(toStr(f(a, b)))   // 5
```

调用 `f` 时仍要满足 `b != 0`。

## 结构体约束

结构体可以在字段表后写约束：

```subl
struct Positive(n: Int)<n > 0>
```

构造 `Positive(k)` 时，编译器把 `k > 0` 作为新事实加入上下文：

```subl
var k: Int = 1
var p = Positive(k)
∴ k > 0
```

## trait 成员契约

trait 成员可以带契约，实现必须兼容：

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct GBox(value: Nat)
fun GBox.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1

fun viaTrait(g: Guarded, n: Nat)<n > 0>: Nat {
    var y = g.checked(n)
    ∴ n + 1 > 0
    y
}
```

## 完整例子

```subl
// 前置条件是每个调用点的义务。
fun safeDiv(a: Nat, b: Nat)<b != 0>: Nat = a / b

// `$1`/`$2` 指参数；后件里的 `$` 是返回值。
fun pin(n: Nat)<$1 > 0>: Nat<$ = $1 + 1> = n + 1

// 命名参数等价于 `$1`。
fun check(n: Int)<n > 0>: Int<n + n > 0> = n + n

// 构造约束结构体时注入事实。
struct Positive(n: Int)<n > 0>

// trait 成员契约。
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct GBox(value: Nat)
fun GBox.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1

fun viaTrait(g: Guarded, n: Nat)<n > 0>: Nat {
    var y = g.checked(n)
    ∴ n + 1 > 0
    y
}

fun main(): IO[Null] = do {
    var a = 10
    var b = 2
    axiom b != 0
    print(toStr(safeDiv(a, b)))

    var n = 3
    axiom n > 0
    var y = pin(n)
    ∴ y = n + 1

    var k: Int = 1
    var z = check(k)
    ∴ k + k > 0

    var p = Positive(k)
    ∴ k > 0

    // 函数值保留契约。
    var f = safeDiv
    print(toStr(f(a, b)))

    print(toStr(y))
    print(toStr(z))
    print(toStr(viaTrait(GBox(0), 2)))
}
```

预期输出：

```text
5
5
4
2
3
```

## 已验证

- 探针：`target/wiki-verify/contracts/main.subl`
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/contracts -o target/wiki-verify/out/contracts.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/contracts.sir -o target/wiki-verify/out/contracts
node target/wiki-verify/out/contracts/main.mjs
```
