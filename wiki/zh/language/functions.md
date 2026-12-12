# 函数

[返回中文 Wiki](../README.md) | [English](../../en/language/functions.md)

> 本页代码在 `target/wiki-verify/functions/` 跑通。

## 声明

表达式体：

```subl
fun add(a: Nat, b: Nat): Nat = a + b
```

块体：

```subl
fun describe(n: Nat): Str {
    if (n == 0) { "zero" } else { "nonzero" }
}
```

块的值是最后一条表达式。**当前没有 `return` 语句**；不要写 `return x`，把 `x` 放在块的最后一行即可。

## 泛型

```subl
fun identity[T](x: T): T = x

print(identity("generic"))    // generic
print(toStr(identity(42)))    // 42
print(toStr(identity[Nat](7))) // 7，显式类型实参
```

类型参数通常由实参推断；也可以显式写 `[Nat]`。

## 函数类型与 lambda

函数类型写作 `(参数类型) => 返回类型`：

```subl
fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))
```

lambda 用 `{ 参数 => 表达式 }`：

```subl
print(toStr(applyTwice({ x => x + 1 }, 10))) // 12
print(toStr(applyTwice({ x => x * 2 }, 10))) // 40
```

可以标注参数类型：

```subl
{ a: Nat, b: Nat => a + b }
```

零参数 lambda 直接写 `{ 表达式 }`：

```subl
var zero: () => Nat = { 7 }
print(toStr(zero()))   // 7
```

`$` 是“唯一参数”的简写，适用于期望函数类型已知的 lambda：

```subl
print(toStr(Box(5).bump { $ + 1 }))  // 6
```

`_` **不是** lambda 参数占位符；`{ _ * 2 }` 会报错，见[当前限制](../guides/limitations.md)。

## 尾随 lambda

Kotlin 风格：如果调用的最后一个参数是函数，可以把 lambda 写在括号外：

```subl
Box(5).bump { $ + 1 }
applyOne(3) { x => x + 1 }
go { 42 }
```

也支持先写空括号：

```subl
go() { 7 }
```

## 接收者函数（扩展函数）

```subl
struct Box(value: Nat)

fun Box.bump(f: (Nat) => Nat): Nat = f(self.value)
fun Box.basePlus(base: Nat, f: (Nat, Nat) => Nat): Nat = f(base, self.value)
```

- `Box.` 表示给 `Box` 类型增加方法。
- `self` 是接收者。
- 用点号调用：`Box(5).bump { $ + 1 }`。
- 扩展函数和 trait 的关系见 [trait 与扩展函数](traits.md)。

## 局部函数与递归

函数可以定义在块里，并递归调用自己：

```subl
fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)
print(toStr(fact(5)))   // 120
```

编译器会做停机检查。`fun loop(n: Nat): Nat = loop(n)` 会得到 `E-NOT-TERMINATING`。

## 作用域辅助：`with` / `apply` / `run`

```subl
var b2 = Box(3).apply { self.value + 1 }
print(toStr(b2.value))                 // 3（apply 返回接收者）

print(toStr(with(Box(4)) { self.value })) // 4（with 返回块的值）
print(toStr(7.run { self * 2 }))          // 14（run 返回块的值）
```

## 完整例子

```subl
struct Box(value: Nat)

fun add(a: Nat, b: Nat): Nat = a + b

fun describe(n: Nat): Str {
    if (n == 0) { "zero" } else { "nonzero" }
}

fun identity[T](x: T): T = x

fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))

fun go(f: () => Nat): Nat = f()

fun applyOne(x: Nat, f: (Nat) => Nat): Nat = f(x)

fun Box.bump(f: (Nat) => Nat): Nat = f(self.value)

fun Box.basePlus(base: Nat, f: (Nat, Nat) => Nat): Nat = f(base, self.value)

fun main(): IO[Null] = do {
    print(toStr(add(2, 3)))
    print(describe(0))
    print(describe(5))
    print(identity("generic"))
    print(toStr(identity(42)))
    print(toStr(applyTwice({ x => x + 1 }, 10)))
    print(toStr(applyTwice({ x => x * 2 }, 10)))
    print(toStr(identity[Nat](7)))
    var zero: () => Nat = { 7 }
    print(toStr(zero()))
    print(toStr(Box(5).bump { $ + 1 }))
    print(toStr(go { 42 }))
    print(toStr(go() { 7 }))
    print(toStr(applyOne(3) { x => x + 1 }))
    print(toStr(Box(3).basePlus(10) { a: Nat, b: Nat => a + b }))
    var b2 = Box(3).apply { self.value + 1 }
    print(toStr(b2.value))
    print(toStr(with(Box(4)) { self.value }))
    print(toStr(7.run { self * 2 }))

    fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)
    print(toStr(fact(5)))
}
```

预期输出：

```text
5
zero
nonzero
generic
42
12
40
7
7
6
42
7
4
13
3
4
14
120
```

## 不透明函数

`@opaque fun` 声明一个没有定义的函数符号，供证明使用：

```subl
struct R(tag: Nat)
@opaque fun myPow(a: R, b: R): R

axiom myPow(mySqrt2(), myTwo()) = myR()
```

- 没有函数体，证明器不会展开它；
- 可以出现在公理、定理和项里；
- 运行时如果调用会抛出错误（它只用于证明/建模）；
- 删除依赖它的公理后，相关定理必须失败。

这是把 `Pow`、抽象实数等对象从“具体表”提升为“不可解释符号”的方式。

## 已验证

- 探针：`target/wiki-verify/functions/main.subl`
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/functions -o target/wiki-verify/out/functions.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/functions.sir -o target/wiki-verify/out/functions
node target/wiki-verify/out/functions/main.mjs
```
