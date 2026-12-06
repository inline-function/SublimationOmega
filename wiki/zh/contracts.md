# 契约

[English](../en/contracts.md) | 中文

契约是这门语言的精化机制。前置条件是对调用方的义务；后置条件是对函数体的义务，
同时是调用方可以使用的事实。同一套语法用于函数、扩展、函数类型与结构体构造子。

## 前置条件

前置条件位于参数列表之后：

```subl
fun safeDiv(a: Int, b: Int)<$2 != 0>: Int = a / b
```

`$2` 指第二个参数。只有当证明器能在调用点建立前置条件时，调用才会被接受：

```subl
fun main(): IO[Null] {
    var y = 2
    axiom y != 0
    print(toStr(safeDiv(10, y)))
}
```

除数未知时，调用方必须添加事实或匹配的前置条件：

```subl
fun call(b: Int)<b != 0>: Int = safeDiv(10, b)
```

前置条件无法证明的调用是 `E-CANNOT-PROVE`。这是编译期错误，不是运行时检查。

<a id="dollar-and-n"></a>

### `$` 与 `$n`

| 形式 | 含义 |
|---|---|
| `$` | **后置条件**中的返回值 |
| `$1`、`$2`、… | 前置条件或后置条件中的第 1、第 2、… 个参数 |
| `self` | 扩展契约中的接收者 |

对于方法，`$1` 是接收者，`$2` 是第一个显式实参。这与函数类型编码
`T.(A) => B` ≡ `(T, A) => B` 一致。

错误：

- `$0` → `E-PARAM-REF-INDEX`；
- 超出元数的索引 → `E-PARAM-REF-ARITY`；
- 后置条件之外的 `$` → `E-DOLLAR-OUTSIDE-POST`；
- 契约之外的 `$n` → `E-PARAM-REF-OUTSIDE-CONTRACT`。

不要把契约中的 `$` 与隐式 lambda 参数混淆：

```subl
xs.filter({ $ != 0 })      // $ is the lambda parameter
fun f(x: Nat): Nat<$ > 0>  // $ is the return value
```

这两种用法是上下文相关的。在 `{ $ != 0 }` 中，期望类型是一元函数，因此 `$` 指其参数。
在契约中，`$` 始终指返回值。

## 后置条件

后置条件位于返回类型之后：

```subl
fun abs(n: Int): Int<$ >= 0> =
    if (n < 0) 0 - n else n
```

函数体必须证明它。一旦证明，调用方就可以把它当作事实，并且结果类型会被收窄：

```subl
fun needNat(n: Nat): Nat = n

fun main(): IO[Null] =
    print(toStr(needNat(abs(0 - 5))))   // abs : Int, but $ >= 0 makes it Nat-compatible
```

如果函数体无法建立后置条件，定义会以 `E-CANNOT-PROVE` 失败：

```subl
fun bad(n: Int): Int<$ >= 0> = n   // E-CANNOT-PROVE
```

多个后置条件可以用逗号分隔书写；它们会被合取：

```subl
fun pin(n: Nat): Nat<
    n ∈ tagged,
    $ = n
> {
    axiom n ∈ tagged
    n
}
```

### 提及参数的后置条件

后置条件可以把结果与实参关联起来：

```subl
fun seven(x: Int): Int<x = 7> {
    axiom x = 7
    7
}
```

在调用点 `seven(n)`，实例 `n = 7` 会被注入。伴生命题记录类型实参与值实参；参见
[证明器](prover.md#companion-propositions)。

### 函数体与 `$`

在 `= expression` 函数体中，后置条件里的 `$` 在证明搜索之前会被替换为返回项。这让
`<$ = a + b>` 这样的契约检查起来很廉价：

```subl
fun addNat(a: Nat, b: Nat): Nat<$ = a + b> = a + b
```

对于块体，块的最后一个表达式是返回值；它之前的证明语句不会对结果项作出贡献。

## 无返回类型

如果函数返回 `Null`，后置条件可以直接附加：

```subl
fun tagged(n: Nat): <n ∈ tagged> {
    axiom n ∈ tagged
}
```

这就是 `: <prop>` 形式：没有显式返回类型，结果为 `Null`。

<a id="function-type-contracts"></a>

## 函数类型契约

函数类型可以按位置携带契约：

```subl
fun inc(x: Nat)<$1 > 0>: Nat<$ > 0> = x + 1

fun main(): IO[Null] = do {
    var g: (Nat)<$1 > 0> => Nat<$ > 0> = inc
    print(toStr(g(3)))
}
```

规则：

- 值上的契约必须与类型上的契约匹配；不匹配是 `E-TYPE-MISMATCH`。
- 调用带契约的函数值会验证其前置条件并注入其后置条件，与调用命名函数完全相同。
- 把没有契约的函数赋给带契约的类型会被拒绝：

  ```subl
  fun plain(x: Nat): Nat = x
  var g: (Nat)<$1 > 0> => Nat<$ > 0> = plain   // E-TYPE-MISMATCH
  ```

<a id="contract-propagation"></a>

## 契约传播

契约随函数值经过以下路径传播：

- 别名：`var g = f`；
- 结构体字段：`var h = Holder(pin); var g = h.f`；
- 返回值：`fun make(): (Nat) => Nat = pin`；
- 转发的参数：`fun applyFn(f: (Nat) => Nat, k: Nat): Nat = f(k)`；
- trait 字典与泛型约束。

一致性用例
[`contract-through-field`](../../tests/conformance/cases/contract-through-field/main.subl)、
[`contract-through-parameter`](../../tests/conformance/cases/contract-through-parameter/main.subl)
与
[`contract-through-return`](../../tests/conformance/cases/contract-through-return/main.subl)
检验这些路径。

## 扩展契约

扩展使用相同的语法；`self` 可用，`$1` 是接收者：

```subl
struct Box(value: Nat)

fun Box.add(n: Nat)<self : Box ∧ n > 0>: Nat<n + 1 > 0> = n + 1

fun demo(k: Nat)<k > 0>: Nat {
    var b = Box(1)
    var y = b.add(k)
    ∴ k + 1 > 0
    y
}
```

调用点证明 `self : Box ∧ k > 0`，然后获得 `k + 1 > 0`。局部扩展也支持契约。

<a id="struct-constraints"></a>

## 结构体约束

`struct` 声明可以以后置条件结尾：

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)
    ∴ n > 0
    print("ok")
}
```

构造时会检查约束并将其注入外围上下文。如果无法证明，构造会以 `E-CANNOT-PROVE` 失败。
一致性用例是
[`struct-context`](../../tests/conformance/cases/struct-context/main.subl)。

泛型结构体字段还会生成诸如 `Box.value<[T](v)> → v : T` 的伴生事实；参见
[证明器](prover.md#companion-propositions)。

## Trait 成员契约

Trait 成员可以声明前置/后置条件：

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct Box(value: Nat)
fun Box.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1
```

字典分派（`viaGeneric`）与具体接收者调用（`viaTrait`）都会验证前置条件并注入后置条件。
见证兼容性检查要求：

- 成员前置条件蕴含扩展前置条件；
- 扩展后置条件蕴含成员后置条件。

违反时是 `E-WITNESS-CONTRACT`。参见
[`trait-member-contract`](../../tests/conformance/cases/trait-member-contract/main.subl)。

## 精化与回退

后置条件参与结果类型收窄。如果某次调用的后置条件无法强到足以收窄联合或数值类型，
调用方就保留声明的类型；这**不是**错误。只有定义处失败的证明义务，或调用点失败的前置条件，
才是错误。

示例：带 `<$ >= 0>` 的 `Int` 函数可以在期望 `Nat` 的地方使用。没有该后置条件时，
调用方需要显式收窄（`if (x is Nat)`）或一个证明。

## 实用建议

- 尽可能用命名参数书写前置条件；`$n` 最适合生成的或位置式的规格。
- 把后置条件保持在证明器能处理的片段内：线性算术、等式、类型成员关系、简单的容器成员关系。
- 只有当你有意信任某性质时才使用 `axiom`；它是逃生通道，不是证明。
- 对于容器成员关系后置条件，标准库目前会在函数体内用 `axiom` 断言一些事实；即使证明被推迟，
  接口也是稳定的。参见[标准库](stdlib.md#list)与[局限](limitations.md#prover-limits)。