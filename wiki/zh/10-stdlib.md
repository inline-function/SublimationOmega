# 标准库

[English](../en/10-stdlib.md) | 中文

标准库通过 `.settings` 挂载：

```text
mount stdlib ../../stdlib
```

所有名字都用模块限定：

```subl
stdlib::listLength(xs)
stdlib::strConcat("a", "b")
```

这一页按类型分组介绍常用 API。完整签名可以直接看 `stdlib/*.subl`。

## 1. List

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
```

构造：

```subl
var xs: stdlib::List[Nat] = stdlib::Cons(
    1,
    stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)),
)
```

空列表需要类型标注：

```subl
var empty: stdlib::List[Str] = stdlib::Nil
```

模式匹配：

```subl
when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(h, t) -> 1 + stdlib::listLength(t)
}
```

### 自由函数

| 函数 | 说明 |
|---|---|
| `listLength(xs)` | 长度 |
| `listAppend(a, b)` | 拼接 |
| `listMap(xs, f)` | 映射 |
| `listFilter(xs, keep)` | 过滤 |
| `listFold(xs, init, step)` | 折叠 |
| `listReverse(xs)` | 反转 |
| `listReverseOnto(xs, acc)` | 带累加器反转 |
| `listTake(xs, n)` | 前 n 个 |
| `listDrop(xs, n)` | 去掉前 n 个 |
| `listSlice(xs, start, count)` | 切片 |
| `listInsert(xs, value, before)` | 按比较器插入 |
| `listSort(xs, before)` | 按比较器排序 |
| `listIsEmpty(xs)` | 是否为空 |
| `listHead(xs)` | 头，返回 `Result` |
| `listTail(xs)` | 尾，空表返回 `Nil` |
| `listLast(xs)` | 最后一个，返回 `Result` |
| `listConcat(xs)` | 展平一层 |
| `listFlatMap(xs, f)` | map + concat |
| `listAny(xs, pred)` | 是否存在 |
| `listAll(xs, pred)` | 是否全部 |
| `listElem(xs, target, eq)` | 是否包含 |
| `listSum(xs)` | Nat 列表求和 |
| `listRepeat(value, n)` | 重复 |
| `listZip(a, b)` | 配对 |
| `listUpdateAt(xs, i, value)` | 更新下标 |
| `listGet(xs, i)` | 下标访问，返回 `Result` |

例子：

```subl
var xs = stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)))
print(toStr(stdlib::listLength(xs)))                 // 3
print(toStr(stdlib::listFold(xs, 0, { a, x => a + x }))) // 6
print(toStr(stdlib::listSum(stdlib::listMap(xs, { x => x * 2 })))) // 12
```

### 方法形式

`List` 还提供扩展方法：

```subl
xs.filter({ x => x > 1 })
xs.map({ x => x * 2 })
xs.append(ys)
xs.reverse()
xs.take(2)
xs.drop(1)
```

它们和自由函数做同样的事。方法形式在链式调用里更短。

### 范围

```subl
range(start, end)        // 包含两端，start > end 时为空
rangeFrom(start, count)  // 从 start 开始，共 count 个
listRange(n)             // n-1 .. 0，降序
```

语法 `start..end` 会降级成 `stdlib::range(start, end)`：

```subl
print(toStr(stdlib::listSum(1..10)))   // 55
print(toStr(stdlib::listLength(5..1))) // 0
```

`listRange` 是旧名字，容易和 `range` 混淆；新代码优先用 `range` 或 `..`。

`listGet`、`listHead`、`listLast` 返回 `Result`：

```subl
when(stdlib::listGet(xs, 2)) {
    is stdlib::Ok(v) -> print(toStr(v))
    is stdlib::Err(e) -> print(e)
}
```

## 2. Option

```subl
struct NoValue
struct SomeValue[T](value: T)
type Option[T] = NoValue | SomeValue[T]
```

| 函数 | 说明 |
|---|---|
| `some(value)` | `SomeValue(value)` |
| `none()` | `NoValue`，通常需要类型上下文 |
| `optionGetOr(o, default)` | 取值或默认 |
| `optionIsSome(o)` | 是否有值 |
| `optionIsNone(o)` | 是否为空 |
| `optionMap(o, f)` | 映射内部值 |
| `optionAndThen(o, f)` | 链式返回 Option |
| `optionToList(o)` | 转成 0 或 1 个元素的列表 |

```subl
var o: stdlib::Option[Nat] = stdlib::some(5)
print(toStr(stdlib::optionGetOr(o, 0)))    // 5
print(toStr(stdlib::optionGetOr(stdlib::none[Nat](), 0))) // 0
```

## 3. Result 和 Pair

```subl
struct Ok[T](value: T)
struct Err[E](error: E)
type Result[T, E] = Ok[T] | Err[E]

struct Pair[A, B](first: A, second: B)
```

| 函数 | 说明 |
|---|---|
| `resultGetOr(r, default)` | 取值或默认 |
| `resultIsOk(r)` | 是否成功 |
| `resultIsErr(r)` | 是否失败 |
| `resultMap(r, f)` | 映射成功值 |
| `resultMapErr(r, f)` | 映射错误 |
| `resultAndThen(r, f)` | 链式返回 Result |

```subl
fun parsePositive(n: Nat): stdlib::Result[Nat, Str] =
    if (n > 0) stdlib::Ok(n)
    else stdlib::Err("not positive")
```

模式匹配：

```subl
when(parsePositive(3)) {
    is stdlib::Ok(n) -> print(toStr(n))
    is stdlib::Err(e) -> print(e)
}
```

## 4. Set

泛型版本：

```subl
struct SetNil
struct SetCons[T](elem: T, tail: Set[T])
type Set[T] = SetNil | SetCons[T]
```

| 函数 | 说明 |
|---|---|
| `setNew()` | 空集合 |
| `setInsert(s, x, eq)` | 插入 |
| `setHas(s, x, eq)` | 是否存在 |
| `setCount(s)` | 元素个数 |
| `setDelete(s, x, eq)` | 删除 |
| `setToList(s)` | 转列表 |
| `setFromList(xs, eq)` | 从列表构造 |
| `setMerge(a, b, eq)` | 并集 |
| `setIntersect(a, b, eq)` | 交集 |
| `setDifference(a, b, eq)` | 差集 |

`eq` 是相等比较函数：

```subl
var s = stdlib::setFromList(
    stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(2, stdlib::Nil))),
    { a: Nat, b: Nat => a == b },
)
print(toStr(stdlib::setCount(s)))  // 2
```

还有 Nat 专用版本：`setEmpty`、`setContains`、`setAdd`、`setSize`、`setUnion`。新代码优先用泛型版本。

## 5. Map

泛型版本：

```subl
struct MapNil
struct MapCons[K, V](key: K, value: V, tail: Map[K, V])
type Map[K, V] = MapNil | MapCons[K, V]
```

| 函数 | 说明 |
|---|---|
| `mapNew()` | 空映射 |
| `mapInsert(m, k, v, eq)` | 插入/覆盖 |
| `mapHas(m, k, eq)` | 是否存在键 |
| `mapLookup(m, k, default, eq)` | 查找 |
| `mapCount(m)` | 键值对数量 |
| `mapDelete(m, k, eq)` | 删除 |
| `mapKeys(m)` | 键列表 |
| `mapValues(m)` | 值列表 |
| `mapToList(m)` | `Pair` 列表 |
| `mapFromList(xs, eq)` | 从 `Pair` 列表构造 |

```subl
var m: stdlib::Map[Str, Nat] = stdlib::mapNew()
var m2 = stdlib::mapInsert(m, "a", 10, { a: Str, b: Str => a == b })
print(toStr(stdlib::mapLookup(m2, "a", 0, { a: Str, b: Str => a == b }))) // 10
```

Nat 专用版本：`mapEmpty`、`mapPut`、`mapGet`、`mapSize`。

## 6. Math

```text
sumTo(n)         1 + ... + n
fact(n)          阶乘
fib(n)           斐波那契
isEven(n), isOdd(n)
modNat(a, b)     取模，b == 0 时返回 a
gcd(a, b)
natAbsDiff(a, b)
clampNat(n, lo, hi)
square(n), cube(n)
triangle(n)      n * (n + 1) / 2
```

根原语：

```text
absInt(i): Nat
powNat(a, b): Nat
minNat(a, b): Nat
maxNat(a, b): Nat
```

## 7. String

```text
strConcat(a, b): Str
strLength(s): Nat
strUpper(s): Str
strIsEmpty(s): Bool
strRepeat(s, n): Str
strConcatAll(xs: List[Str]): Str
strJoin(xs: List[Str], sep: Str): Str
strSurround(left, middle, right): Str
greet(name): Str
shout(name): Str
```

```subl
print(stdlib::strJoin(
    stdlib::Cons("a", stdlib::Cons("b", stdlib::Nil)),
    ",",
)) // a,b
```

## 8. Traits

标准库声明：

```subl
trait Show {
    fun show(): Str
}

trait Eq[T] {
    fun eq(other: T): Bool
}

trait Ord[T] {
    fun compare(other: T): Int
}
```

实现方式是扩展函数：

```subl
struct Item(name: Str)
fun Item.show(): Str = self.name

var shown: stdlib::Show = Item("apple")
print(shown.show())
```

## 9. 其他根原语

```text
hostDouble(n): Nat
jsonGet(json, key): Str
jsonAt(json, index): Str
jsonToStr(value): Str
now(): IO[Int]
rand(): IO[Rat]
```

`jsonAt` 在大型解释器示例里用来从 JSON 字符串中取字符，因为语言本身没有字符原语。

IO 根原语（文件、流、网络、并发）见 [IO](09-io.md)。

## 10. 使用建议

- `listGet`、`listHead`、`listLast` 用 `Result`，不要假设一定有值。
- `listTail` 在空表上返回 `Nil`，不报错。
- 泛型 Set/Map 需要显式相等函数；语言没有自动 `Eq` 字典。
- `toStr` 只适合基础值；列表和自定义类型要自己格式化。
- `range` 是包含两端的；`listRange(n)` 是旧的 `n-1..0`（降序）。
- 标准库契约里有不少 `axiom` 支撑的容器后件；不要把它们当成完整的形式化证明。