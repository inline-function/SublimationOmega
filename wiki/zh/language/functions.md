# 函数与 lambda

[English version](../../en/language/functions.md) · [基础](basics.md) · [Trait](traits.md)

## 声明函数

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

函数 = 名字、参数 `(名字: 类型, ...)`、返回类型、函数体。最常见的是
单表达式形式 `= 表达式`；块体也存在：

```subl
fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)

fun main(): IO[Null] = print(toStr(fact(5)))
```

```text
120
```

函数可以递归（也可以互相递归），但每次递归调用必须*结构上递减*——
编译器会检查停机。像 `fun loop(n: Nat): Nat = loop(n)` 这样的死循环
会被 `E-NOT-TERMINATING` 拒绝，并给出详细说明：哪个实参没递减。
逃生口：`@diverges` 标记一个可能不停机的函数，但它只用于 IO 层循环
（见[效果](effects.md)）。

## 局部函数

在 `do` 块内部也可以声明函数：能捕获局部环境，也能递归：

```subl
fun main(): IO[Null] = do {
    fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)
    print(toStr(fact(5)))
}
```

```text
120
```

## Lambda

花括号里的 `参数 => 函数体`：

```subl
fun applyFn(f: (Nat) => Nat, x: Nat): Nat = f(x)

fun main(): IO[Null] = do {
    var inc: (Nat) => Nat = { x => x + 1 }
    print(toStr(inc(1)))
    var add: (Nat, Nat) => Nat = { x, y => x + y }
    print(toStr(add(2, 3)))
    print(toStr(applyFn({ y => y + 1 }, 10)))
    var zero: () => Nat = { 7 }
    print(toStr(zero()))
}
```

```text
2
5
11
7
```

需要知道的形式：

| 形式 | 含义 |
|---|---|
| `{ x => x + 1 }` | 命名的单参数 lambda（类型从上下文推断） |
| `{ x, y => x + y }` | 两个参数 |
| `{ 7 }` | 零参 lambda；若期望的是单参函数，则是 `$` |
| `{ $ * 2 }` | 隐式单参数，名字就是 `$` |
| `{ x: Nat => x + 1 }` | 显式参数类型——帮推断器一把 |

两个实践提醒：

- 推断有时需要帮忙。参数类型推不出来会报 `E-LAMBDA-PARAM-TYPE` 或
  `E-CANNOT-INFER`；给参数或变量加注解
  （`var f: (Nat) => Nat = ...`）即可。
- 解构参数（`{ (a, b) => ... }`）存在但有限制；在那里写显式类型
  会被拒绝（`E-DESTRUCTURE-TYPE`）。

## 尾随 lambda（方法风格）

函数带 lambda 参数时，lambda 可以跟在调用后面：

```subl
// xs 是标准库的 List[Nat]；注意显式类型——它们让推断稳定成功。
var ys = xs.filter { x: Nat => x != 0 }
var zs = xs.map { x: Nat => x * 2 }
```

`xs` 为 `(0, 2, 3)` 时，长度/求和打印 `2` 和 `10`。

> 易踩坑（已实测）：在*没有注解*的列表上写 `xs.filter { $ != 0 }`
> 会失败，报 `E-DOLLAR-OUTSIDE-POST` / `E-CANNOT-INFER`。
> 给列表加注解（`var xs: stdlib::List[Nat] = ...`）或给 lambda 参数加类型。

## 接收者块：`apply` / `run`

Kotlin 风格的接收者块让你在块里用 `self`：

```subl
struct Box(n: Nat)

fun main(): IO[Null] = do {
    var b = Box(3)
    var c = b.apply { self.n }
    print(toStr(c.n))
    print(toStr(7.run { self * 2 }))
}
```

```text
3
14
```

`apply` 返回接收者本身；`run` 返回块的值。块内 `self` 就是接收者。

## 函数当作值

函数名当作值用时，表示函数本身。类型实参可以显式给出：
`stdlib::ioPure[Nat]`。

## 易踩的坑

- **同一 lambda 参数重名**：`E-DUPLICATE-BINDING`。
- **空箭头** `{ => 1 }`：`E-LAMBDA-EMPTY-ARROW`。
- **调用了非函数的东西**：`E-NOT-CALLABLE`。
- 互递归的每一圈都必须结构递减。
