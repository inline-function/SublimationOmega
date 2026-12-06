# 契约

[English](../en/06-contracts.md) | 中文

契约是 Sublimation Omega 最重要的特色：函数可以把“调用前必须满足什么”和“返回时保证什么”写进类型。

## 1. 基本写法

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b
```

- `<b != 0>` 是前置条件，写在参数表后面、返回类型前面。
- `: Int` 是返回类型。
- 返回类型后面的 `<...>` 是后置条件。

带后置条件：

```subl
fun safeHalf(value: Nat)<value > 0>: Nat<$ * 2 <= value> = value / 2
```

这里的 `$` 表示函数返回值。

完整形状：

```text
fun name(args)<pre>: Ret<post>
```

多个条件用逗号分隔：

```subl
fun f(x: Nat)<x > 0>: Nat<
    $ > 0,
    $ <= x
> = x
```

## 2. 前置条件和后置条件分别由谁负责

前置条件：

- 在函数**内部**，它是可以假设的事实。
- 在**调用点**，它是必须证明的义务。

后置条件：

- 在函数**内部**，它是返回时必须证明的义务。
- 在**调用点**，它是调用后可以假设的事实。

例子：

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun call(b: Int)<b != 0>: Int = safeDiv(10, b)
```

`safeDiv` 内部可以假设 `b != 0`；`call` 调用 `safeDiv` 时必须证明第二个参数不为 0。因为 `call` 的前件就是 `b != 0`，所以能通过。

如果直接写：

```subl
fun bad(b: Int): Int = safeDiv(10, b)
```

编译器会报 `E-CANNOT-PROVE`：它不知道 `b` 是否可能为 0。

## 3. `$` 和 `$n`

在**后置条件**里：

- `$` 是返回值。
- `$1` 是第一个参数。
- `$2` 是第二个参数。
- 依此类推。

```subl
fun inc(x: Nat)<$1 > 0>: Nat<$ > 0> = x + 1
```

的意思是：第一个参数大于 0，返回值也大于 0。

对于扩展函数，`self` 是第一个位置参数：

```subl
struct Box(value: Nat)

fun Box.add(n: Nat)<self : Box ∧ n > 0>: Nat<$ > 0> = n + 1
```

因此 `$1` 指 `self`，`$2` 指 `n`。不过可读性更好的写法是直接用名字 `self` 和 `n`。

`$0` 不合法，编号从 1 开始；越界会报 `E-PARAM-REF-ARITY`。

在**lambda** 里，`$` 是隐式参数，不是返回值：

```subl
stdlib::listMap(1..3, { $ + 1 })
```

同一个符号在不同上下文里的含义不同，这是语言里需要习惯的一点。

## 4. 函数类型上的契约

函数类型也可以带前置/后置条件：

```subl
type Checked = (Nat)<$1 > 0> => Nat<$ > 0>
```

- `(Nat)` 是参数类型。
- `<$1 > 0>` 是参数契约。
- `=>` 后面是返回类型。
- `<$ > 0>` 是返回值契约。

把函数赋给带契约的类型时，契约必须兼容：

```subl
fun inc(x: Nat)<x > 0>: Nat<$ > 0> = x + 1

var g: Checked = inc
print(toStr(g(3)))
```

如果把一个没有前置条件的函数赋给 `Checked`，会报 `E-TYPE-MISMATCH`。因为调用方会按 `Checked` 的契约调用，实现必须接得住。

## 5. 契约会跟着函数值走

契约不是只写在声明处。函数值经过别名、字段、参数、返回值时，契约会继续传播：

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun main(): IO[Null] = do {
    var g = safeDiv
    var x = 10
    var y = 2
    axiom y != 0
    print(toStr(g(x, y)))
}
```

`g` 仍然带 `b != 0` 的调用义务。这里用 `axiom y != 0` 提供了证明。

字段和返回值也类似：

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

struct Holder(f: (Int, Int)<$2 != 0> => Int)

fun main(): IO[Null] = do {
    var h = Holder(safeDiv)
    var g = h.f
    var y = 3
    axiom y != 0
    print(toStr(g(6, y)))
}
```

## 6. struct 约束

`struct` 也可以在构造时要求条件：

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)
    ∴ n > 0
    print("ok")
}
```

构造 `Positive(n)` 时，编译器必须证明 `n > 0`。这相当于构造子的前置条件。

## 7. trait 成员的契约

trait 成员可以声明契约，实现必须一致：

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct Box(value: Nat)

fun Box.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1

fun viaTrait(g: Guarded, n: Nat)<n > 0>: Nat {
    var y = g.checked(n)
    ∴ n + 1 > 0
    y
}
```

调用 `g.checked(n)` 时使用 trait 声明的契约；实现必须满足同样的前后件。

## 8. 证明语句

函数体里可以写证明语句：

```subl
fun inc(x: Nat)<x > 0>: Nat<x + 1 > 0> = x + 1

fun demo(k: Nat)<k > 0>: Nat {
    var y = inc(k)
    ∴ k + 1 > 0
    y
}
```

- `axiom P`：把 `P` 作为假设引入。
- `∴ P`：要求证明 `P`，证明成功后 `P` 进入上下文。
- `∵ P, Q ∴ R`：从前提 `P, Q` 推出 `R`。

`axiom` 是假设，不是自动证明。它能让你继续写下去，但也可能掩盖真正的缺口；在库代码里应尽量少用。

## 9. 伴生命题

声明为 `fun f(...)` 的函数，除了普通调用，还可以在命题里写：

```subl
f<args>
```

这读作“`f` 在 `args` 上满足它的伴生命题”。后置条件会通过伴生命题在调用点注入。

这个概念在容器和高阶函数里最有用。例如：

```subl
fun nonzero(xs: stdlib::List[Nat], e: Nat): stdlib::List[Nat]<
    (e ∈ $) → (e ≠ 0)
> = xs.filter({ $ != 0 })
```

`filter` 的后件知道结果元素来自 `self`，lambda 的后件知道 `$ != 0`，两者组合起来就能证明结果中的每个元素都非零。

日常业务代码不一定需要手写伴生命题；知道它存在，能解释为什么某些后件能自动通过即可。

## 10. 常见契约错误

| 错误 | 原因 |
|---|---|
| `E-CANNOT-PROVE` | 前置条件在调用点证不出来，或后置条件在返回时证不出来 |
| `E-PARAM-REF-ARITY` | `$n` 超出参数数量 |
| `E-PARAM-REF-INDEX` | 写了 `$0` |
| `E-PARAM-REF-OUTSIDE-CONTRACT` | 在契约外使用了位置参数引用 |
| `E-DOLLAR-OUTSIDE-POST` | 在不能使用 `$` 的位置使用了返回值记号 |
| `E-TYPE-MISMATCH` | 函数值契约不兼容 |

排查顺序：

1. 先确认前置条件写对了没有。
2. 再看调用点能不能证明它。
3. 如果是后置条件失败，检查函数体是否真的满足它。
4. 最后才考虑补充中间 `∴` 或更强的引理；不要一上来就 `axiom`。