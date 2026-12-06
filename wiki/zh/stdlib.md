[English](../en/stdlib.md) | 中文

# 标准库（v1）

<a id="standard-library-v1"></a>

v1 标准库位于 [`stdlib/`](../../stdlib/)。它被编译为名为 `stdlib` 的单一模块，因此其他模块通过 `stdlib::name` 访问它的所有声明。没有按文件划分的子模块。

```text
mount stdlib ../../stdlib
```

挂载路径相对于项目目录。`examples/<name>/` 下的示例使用 `../../stdlib`；直接位于仓库根目录下的项目使用 `../stdlib`。两个通用内建不在 `stdlib` 中：

```subl
print: (Str) => IO[Null]
toStr: (Any) => Str
```

本页其余部分列出公开接口。签名复制自 `.subl` 源码；有疑问时，以源码为准。

## `core`

<a id="core"></a>

宿主原语与基本运行时类型。所有 `@root` 声明都在 [`stdlib/core.subl`](../../stdlib/core.subl) 中。

### 字符串、数学与 JSON 辅助函数

<a id="string-math-and-json-helpers"></a>

```subl
strConcat(a: Str, b: Str): Str
strLength(s: Str): Nat
strUpper(s: Str): Str
absInt(i: Int): Nat
powNat(a: Nat, b: Nat): Nat
minNat(a: Nat, b: Nat): Nat
maxNat(a: Nat, b: Nat): Nat
hostDouble(n: Nat): Nat
jsonGet(json: Str, key: Str): Str
jsonAt(json: Str, index: Nat): Str
jsonToStr(value: Str): Str
```

### IO 根原语

<a id="io-roots"></a>

```subl
readLine(): IO[Str]
readFile(path: Str): IO[Str]
writeFile(path: Str, contents: Str): IO[Null]
readFileResult(path: Str): IO[Result[Str, Str]]
writeFileResult(path: Str, contents: Str): IO[Result[Null, Str]]
now(): IO[Int]
rand(): IO[Rat]
```

### 并发与 IO 构造子

<a id="concurrency-and-io-constructors"></a>

```subl
ioPure[A](value: A): IO[A]
ioFail(message: Str): IO[Null]
ioOk[A](value: A): IO[Result[A, Str]]
ioResultFail(message: Str): IO[Result[Null, Str]]
par2Result(a: IO[Result[Str, Str]], b: IO[Result[Str, Str]]): IO[Result[StrPair, Str]]
par2Plain[A, B](a: IO[A], b: IO[B]): IO[Result[Pair[A, B], Str]]
par2[A, B](a: IO[Result[A, Str]], b: IO[Result[B, Str]]): IO[Result[Pair[A, B], Str]]
parAll[A](actions: List[IO[Result[A, Str]]]): IO[Result[List[A], Str]]
parMap[A, B](xs: List[A], f: (A) => IO[Result[B, Str]]): IO[Result[List[B], Str]]
ioDelay[A](ms: Nat, value: A): IO[A]
ioTimeout[A](ms: Nat, action: IO[A]): IO[Result[A, Str]]
ioCancelAfter[A](ms: Nat, action: IO[A]): IO[Result[Null, Str]]
ioScope[A](body: IO[A]): IO[A]
race2[A](a: IO[A], b: IO[A]): IO[Result[A, Str]]
raceAll[A](actions: List[IO[A]]): IO[Result[A, Str]]
ioFinally[A](action: IO[A], cleanup: IO[Null]): IO[A]
```

### 流、服务端与 TLS

<a id="streams-servers-and-tls"></a>

```subl
struct Stream(handle: Nat)
struct Chunk(data: Str, eof: Bool)
struct Server(handle: Nat)

openRead(path: Str): IO[Result[Stream, Str]]
openWrite(path: Str): IO[Result[Stream, Str]]
openStdin(): IO[Result[Stream, Str]]
openTcp(host: Str, port: Nat): IO[Result[Stream, Str]]
openTcpTimeout(host: Str, port: Nat, ms: Nat): IO[Result[Stream, Str]]
openTls(host: Str, port: Nat, ca: Str): IO[Result[Stream, Str]]
openTlsTimeout(host: Str, port: Nat, ca: Str, ms: Nat): IO[Result[Stream, Str]]
listenTcp(host: Str, port: Nat): IO[Result[Server, Str]]
listenTls(host: Str, port: Nat, cert: Str, key: Str): IO[Result[Server, Str]]
acceptTcp(server: Server): IO[Result[Stream, Str]]
acceptTcpTimeout(server: Server, ms: Nat): IO[Result[Stream, Str]]
acceptTcpMany(server: Server, count: Nat): IO[Result[List[Stream], Str]]
localPort(server: Server): IO[Result[Nat, Str]]
closeServer(server: Server): IO[Null]
readChunk(stream: Stream, maxBytes: Nat): IO[Result[Chunk, Str]]
writeChunk(stream: Stream, text: Str): IO[Result[Null, Str]]
closeStream(stream: Stream): IO[Null]
withStream[A](stream: Stream, body: (Stream) => IO[Result[A, Str]]): IO[Result[A, Str]]
```

关于串行、`do`、`<-`、取消和示例，参见 [IO](io.md)。

## `list`

<a id="list"></a>

源码：[`stdlib/list.subl`](../../stdlib/list.subl)。

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
```

`List[T]` 是持久化的单链表。从模块外部用 `stdlib::Nil` 和 `stdlib::Cons` 构造值：

```subl
var xs: stdlib::List[Nat] =
    stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)))
```

### 函数

<a id="functions"></a>

```subl
listLength[T](xs: List[T]): Nat
listAppend[T](a: List[T], b: List[T]): List[T]
listMap[T, U](xs: List[T], f: (T) => U): List[U]
listFilter[T](xs: List[T], keep: (T) => Bool): List[T]
listReverseOnto[T](xs: List[T], acc: List[T]): List[T]
listReverse[T](xs: List[T]): List[T]
listRange(n: Nat): List[Nat]
rangeFrom(start: Nat, count: Nat): List[Nat]
range(start: Nat, end: Nat): List[Nat]
listFold[T, U](xs: List[T], init: U, step: (U, T) => U): U
listGet[T](xs: List[T], index: Nat): Result[T, Str]
listTake[T](xs: List[T], count: Nat): List[T]
listDrop[T](xs: List[T], count: Nat): List[T]
listSlice[T](xs: List[T], start: Nat, count: Nat): List[T]
listInsert[T](xs: List[T], value: T, before: (T, T) => Bool): List[T]
listSort[T](xs: List[T], before: (T, T) => Bool): List[T]
listIsEmpty[T](xs: List[T]): Bool
listHead[T](xs: List[T]): Result[T, Str]
listTail[T](xs: List[T]): List[T]
listLast[T](xs: List[T]): Result[T, Str]
listConcat[T](xs: List[List[T]]): List[T]
listFlatMap[T, U](xs: List[T], f: (T) => List[U]): List[U]
listAny[T](xs: List[T], pred: (T) => Bool): Bool
listAll[T](xs: List[T], pred: (T) => Bool): Bool
listElem[T](xs: List[T], target: T, eq: (T, T) => Bool): Bool
listSum(xs: List[Nat]): Nat
listRepeat[T](value: T, count: Nat): List[T]
listZip[A, B](a: List[A], b: List[B]): List[Pair[A, B]]
listUpdateAt[T](xs: List[T], index: Nat, value: T): List[T]
```

说明：

- `listGet` 在索引越界时返回 `Err("index out of bounds")`。
- `listHead` / `listLast` 在列表为空时返回 `Err("empty list")`。
- `listRange(n)` 是较早的辅助函数；它产生 `n` 个值 `n-1, n-2, ..., 0`。`range(start, end)` 是 `..` 语法使用的升序闭区间范围。
- `listTake`/`listDrop` 基于数量，返回 `Nil` 而不是失败。

### 扩展方法

<a id="extension-methods"></a>

同一模块还声明了带契约和伴生事实的扩展：

```subl
fun List[T].filter[T](keep: (T) => Bool): List[T]<...>
fun List[T].map[T, U](f: (T) => U): List[U]<...>
fun List[T].append[T](other: List[T]): List[T]<...>
fun List[T].reverse[T](): List[T]<...>
fun List[T].take[T](count: Nat): List[T]<...>
fun List[T].drop[T](count: Nat): List[T]<...>
```

它们可以用方法语法调用：

```subl
var evens = xs.filter({ x: Nat => stdlib::modNat(x, 2) == 0 })
var doubled = xs.map({ x: Nat => x * 2 })
var combined = xs.append(xs)
```

在 v1 中，`%` **不是**表达式运算符；请使用 `stdlib::modNat`，或在整数上下文中使用 `x - (x / n) * n`。

这些扩展的后置条件表达成员关系和长度性质。目前有些成员关系事实是在函数体内用 `axiom` 断言的；接口是稳定的。参见 [`docs/spec/CONTEXT.md`](../../docs/spec/CONTEXT.md)。

## `optional`

<a id="optional"></a>

源码：[`stdlib/optional.subl`](../../stdlib/optional.subl)。

```subl
struct NoValue
struct SomeValue[T](value: T)
type Option[T] = NoValue | SomeValue[T]

some[T](value: T): Option[T]
none[T](): Option[T]
optionGetOr[T](o: Option[T], d: T): T
optionIsSome[T](o: Option[T]): Bool
optionIsNone[T](o: Option[T]): Bool
optionMap[T, U](o: Option[T], f: (T) => U): Option[U]
optionAndThen[T, U](o: Option[T], f: (T) => Option[U]): Option[U]
optionToList[T](o: Option[T]): List[T]
```

示例：

```subl
var o: stdlib::Option[Nat] = stdlib::some(3)
print(toStr(stdlib::optionGetOr(o, 0)))   // 3
print(toStr(stdlib::optionGetOr(stdlib::none(), 0))) // 0
```

该模块还包含一个小的 `NatOpt` 演示（`optSome`、`optOrElse`），供较早的示例使用。新代码中请优先使用 `Option[T]`。

> 命名说明：[`docs/spec/decisions.md`](../../docs/spec/decisions.md) D-003 描述的是
> `Optional[T] = T | None`；v1 标准库提供的是带
> `NoValue` / `SomeValue` 的 `Option[T]`。请使用标准库中的名称。

## `result`

<a id="result"></a>

源码：[`stdlib/result.subl`](../../stdlib/result.subl)。

```subl
struct Ok[T](value: T)
struct Err[E](error: E)
type Result[T, E] = Ok[T] | Err[E]

struct Pair[A, B](first: A, second: B)
struct StrPair(first: Str, second: Str)

resultGetOr[T, E](r: Result[T, E], d: T): T
resultIsOk[T, E](r: Result[T, E]): Bool
resultIsErr[T, E](r: Result[T, E]): Bool
resultMap[T, U, E](r: Result[T, E], f: (T) => U): Result[U, E]
resultMapErr[T, E, F](r: Result[T, E], f: (E) => F): Result[T, F]
resultAndThen[T, U, E](r: Result[T, E], f: (T) => Result[U, E]): Result[U, E]
```

`Result` 是语言的错误通道。没有 `panic`；诸如 `readFileResult` 的根原语返回 `Result`。`Pair` 与 `StrPair` 供并发根原语使用。

## `set`

<a id="set"></a>

源码：[`stdlib/set.subl`](../../stdlib/set.subl)。

```subl
struct SetNil
struct SetCons[T](elem: T, tail: Set[T])
type Set[T] = SetNil | SetCons[T]

setNew[T](): Set[T]
setHas[T](s: Set[T], x: T, eq: (T, T) => Bool): Bool
setInsert[T](s: Set[T], x: T, eq: (T, T) => Bool): Set[T]
setCount[T](s: Set[T]): Nat
setDelete[T](s: Set[T], x: T, eq: (T, T) => Bool): Set[T]
setToList[T](s: Set[T]): List[T]
setFromList[T](xs: List[T], eq: (T, T) => Bool): Set[T]
setMerge[T](a: Set[T], b: Set[T], eq: (T, T) => Bool): Set[T]
setIntersect[T](a: Set[T], b: Set[T], eq: (T, T) => Bool): Set[T]
setDifference[T](a: Set[T], b: Set[T], eq: (T, T) => Bool): Set[T]
```

相等性通过 `eq` 函数显式提供；没有隐式的 `Eq` 实例。还包含一个针对 `Nat` 的演示（`NSet`、`setEmpty`、`setContains`、`setAdd`、`setSize`、`setUnion`）。

## `map`

<a id="map"></a>

源码：[`stdlib/map.subl`](../../stdlib/map.subl)。

```subl
struct MapNil
struct MapCons[K, V](key: K, value: V, tail: Map[K, V])
type Map[K, V] = MapNil | MapCons[K, V]

mapNew[K, V](): Map[K, V]
mapInsert[K, V](m: Map[K, V], k: K, v: V, eq: (K, K) => Bool): Map[K, V]
mapHas[K, V](m: Map[K, V], k: K, eq: (K, K) => Bool): Bool
mapLookup[K, V](m: Map[K, V], k: K, d: V, eq: (K, K) => Bool): V
mapCount[K, V](m: Map[K, V]): Nat
mapDelete[K, V](m: Map[K, V], k: K, eq: (K, K) => Bool): Map[K, V]
mapKeys[K, V](m: Map[K, V]): List[K]
mapValues[K, V](m: Map[K, V]): List[V]
mapToList[K, V](m: Map[K, V]): List[Pair[K, V]]
mapFromList[K, V](xs: List[Pair[K, V]], eq: (K, K) => Bool): Map[K, V]
```

`mapLookup` 在键缺失时返回提供的默认值。还包含一个针对 `Nat` 的演示（`NMap`、`mapEmpty`、`mapPut`、`mapGet`、`mapSize`）。

## `math`

<a id="math"></a>

源码：[`stdlib/math.subl`](../../stdlib/math.subl)。

```subl
sumTo(n: Nat): Nat
fact(n: Nat): Nat
fib(n: Nat): Nat
isEven(n: Nat): Bool
isOdd(n: Nat): Bool
modNat(a: Nat, b: Nat): Nat
gcdFrom(a: Nat, b: Nat, d: Nat): Nat
gcd(a: Nat, b: Nat): Nat
natAbsDiff(a: Nat, b: Nat): Nat
clampNat(n: Nat, lo: Nat, hi: Nat): Nat
square(n: Nat): Nat
cube(n: Nat): Nat
triangle(n: Nat): Nat
```

`modNat(a, 0)` 返回 `a`。`triangle(n)` 是 `(n * (n + 1)) / 2`，依赖 `Nat` 返回上下文中的整除。

## `string`

<a id="string"></a>

源码：[`stdlib/string.subl`](../../stdlib/string.subl)。

```subl
greet(name: Str): Str
shout(name: Str): Str
strIsEmpty(s: Str): Bool
strRepeat(s: Str, count: Nat): Str
strConcatAll(xs: List[Str]): Str
strJoin(xs: List[Str], sep: Str): Str
strSurround(left: Str, middle: Str, right: Str): Str
```

`greet("ada")` 得到 `"Hello, ada!"`；`shout` 将其转为大写。这些是基于 `strConcat`/`strUpper` 根原语的普通库函数。

## `traits`

<a id="traits"></a>

源码：[`stdlib/traits.subl`](../../stdlib/traits.subl)。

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

v1 中没有默认实现，也没有 `Functor`/`Applicative`。当可见扩展实现了某个 trait 的全部成员时，该类型就满足这个 trait。参见 [functions](functions.md#traits-and-witnesses)。

## `theorems`

<a id="theorems"></a>

源码：[`stdlib/theorems.subl`](../../stdlib/theorems.subl)。

```subl
addComm(a: Nat, b: Nat): Null<a + b = b + a>
addAssoc(a: Nat, b: Nat, c: Nat): Null<a + b + c = a + (b + c)>
addZero(a: Nat): Null<a + 0 = a>
mulOne(a: Nat): Null<a * 1 = a>
mulZero(a: Nat): Null<a * 0 = 0>
```

这些是真正的 `@theorem` 声明，由 `#ring` 完成证明。通过 `∵ form, premises ∴ conclusion` 使用它们；参见 [prover](prover.md#theorems) 和 [`docs/spec/THEOREMS.md`](../../docs/spec/THEOREMS.md)。

## `axioms`

<a id="axioms"></a>

源码：[`stdlib/axioms.subl`](../../stdlib/axioms.subl)。

```subl
axiom 1 + 1 = 2
axiom 2 + 2 = 4
```

这些是受信的全局事实，在挂载 `stdlib` 后可用。

## 常见用法

<a id="common-usage"></a>

```subl
fun main(): IO[Null] = do {
    var xs: stdlib::List[Nat] = stdlib::range(1, 5)
    print(toStr(stdlib::listLength(xs)))                 // 5
    print(toStr(stdlib::listSum(xs)))                    // 15
    print(toStr(stdlib::listSum(stdlib::listMap(xs, { x: Nat => x * 2 })))) // 30

    var o: stdlib::Option[Nat] = stdlib::some(3)
    print(toStr(stdlib::optionGetOr(o, 0)))              // 3

    var r: stdlib::Result[Nat, Str] = stdlib::Ok(7)
    print(toStr(stdlib::resultGetOr(r, 0)))              // 7
}
```

可运行示例 [`stdlib-list-v1`](../../tests/conformance/cases/stdlib-list-v1/main.subl) 覆盖 head/last/concat/flatMap/any/all/elem/sum/repeat/updateAt/zip。其他一致性用例覆盖每个模块：`stdlib-list-v1`、`stdlib-map-v1`、`stdlib-math-v1`、`stdlib-optional-v1`、`stdlib-result-v1`、`stdlib-set-v1`、`stdlib-string-v1`、`stdlib-traits-v1`、`stdlib-collections`、`stdlib-list-index-slice-sort`。