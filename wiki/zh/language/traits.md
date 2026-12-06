# trait 与扩展函数

[返回中文 Wiki](../README.md) | [English](../../en/language/traits.md)

> 本页代码在 `target/wiki-verify/traits/` 跑通。

## trait 是能力清单

```subl
trait Show {
    fun show(): Str
}
```

trait 只声明成员签名，不写实现。

## 用扩展函数实现

```subl
struct User(name: Str, age: Nat)

fun User.show(): Str = self.name
```

- 不需要 `impl` 块。
- `fun User.show()` 是给 `User` 增加方法。
- `self` 是接收者。
- 当类型提供了 trait 要求的全部方法时，就自动满足该 trait。

## trait 作为类型

```subl
fun describe(x: Show): Str = x.show()
```

把 `User` 传给 `describe` 时会隐式上转成 `Show`，并携带对应实现（witness）：

```subl
var u = User("Ada", 36)
print(describe(u))   // Ada
```

也可以把值显式标注为 trait 类型：

```subl
var shown: Show = User("Grace", 85)
print(shown.show())  // Grace
print(toStr(shown is Show))  // true
```

方法用点号调用：`u.show()`。当前编译器**不**把 `show(u)` 识别为自由函数调用。

## trait 继承

```subl
trait Ranked: Show {
    fun rank(): Nat
}
```

`Ranked` 继承 `Show`。实现 `Ranked` 的类型也必须实现 `Show`：

```subl
fun User.show(): Str = self.name
fun User.rank(): Nat = 1
```

## 泛型约束

```subl
fun rankedText[T: Ranked](x: T): Str =
    stdlib::strConcat(x.show(), stdlib::strConcat("#", toStr(x.rank())))
```

- `[T: Ranked]` 表示 `T` 必须满足 `Ranked`。
- 在函数体里可以调用父 trait 的 `show()` 和本 trait 的 `rank()`。
- 调用点会自动提供 witness。

如果类型不满足约束，会得到 `E-TRAIT-NOT-SATISFIED`：

```subl
struct Dog(name: Str)

fun render[T: Show](x: T): Str = x.show()

fun main(): IO[Null] = print(render(Dog("dog")))  // 错误
```

## 成员契约

trait 成员可以带前后条件，实现必须兼容：

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct GBox(value: Nat)
fun GBox.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1
```

细节见[契约](contracts.md)。

## 完整例子

```subl
struct User(name: Str, age: Nat)

trait Show {
    fun show(): Str
}

trait Ranked: Show {
    fun rank(): Nat
}

fun User.show(): Str = self.name
fun User.rank(): Nat = 1

// trait 作为参数类型：值携带 witness。
fun describe(x: Show): Str = x.show()

// 泛型约束：witness 在调用点提供。
fun rankedText[T: Ranked](x: T): Str =
    stdlib::strConcat(x.show(), stdlib::strConcat("#", toStr(x.rank())))

fun main(): IO[Null] = do {
    var u = User("Ada", 36)
    var (name, age) = u
    print(name)
    print(toStr(age))

    var shown: Show = User("Grace", 85)
    print(shown.show())
    print(u.show())
    print(toStr(shown is Show))
    print(describe(u))

    print(rankedText(u))
    print(rankedText(User("Bob", 1)))
}
```

该例子需要挂载标准库（`stdlib::strConcat`）：

```text
mount stdlib ../../../stdlib
```

预期输出：

```text
Ada
36
Grace
Ada
true
Ada
Ada#1
Bob#1
```

## 已验证

- 探针：`target/wiki-verify/traits/`（含 `.settings`）
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/traits -o target/wiki-verify/out/traits.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/traits.sir -o target/wiki-verify/out/traits
node target/wiki-verify/out/traits/main.mjs
```
