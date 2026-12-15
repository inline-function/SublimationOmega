# 标准库导览

[English](../../en/guides/standard-library.md) · [模块](../language/modules.md) · [效果](../language/effects.md)

标准库位于仓库的 `stdlib/`（十二个 `.subl` 文件）。在项目的
`.settings` 里挂载它：

```text
mount stdlib ../../stdlib
```

然后就能用 `stdlib::listLength(...)`、`stdlib::fact(5)` 这样调用。
验证挂载是否生效：编译**项目目录**（见[模块](../language/modules.md)）。

> 这一页只列文件里真有的东西。先说一句诚实话：`list.subl` 头部明说
> 有些容器后件（map/append/take/drop）目前靠体内 `axiom`，而
> filter/reverse 是真证明的。把那些方法契约当假设，别当定理。

## `core.subl`——宿主原语（`@root`）

`Stream`、`Chunk`、`Server` 句柄，外加 53 个 `@root` 声明：

- 文本/数学/JSON：`strConcat`、`strLength`、`strCharAt`、`strUpper`、
  `absInt`、`powNat`、`minNat`、`maxNat`、`hostDouble`、
  `jsonGet`/`jsonAt`/`jsonToStr`
- IO：`readLine`、`readFile`、`writeFile`、`readFileResult`、`writeFileResult`
- 组合子：`ioPure`、`ioFail`、`ioOk`、`ioResultFail`、`par2`、
  `par2Plain`、`par2Result`、`parAll`、`parMap`、`ioDelay`、`ioTimeout`、
  `ioCancelAfter`、`ioScope`、`race2`、`raceAll`、`ioFinally`
- 时钟/随机：`now`、`rand`
- 流/网络：`openRead`/`openWrite`/`openStdin`、`openTcp`/`openTcpTimeout`、
  `openTls`/`openTlsTimeout`、`listenTcp`/`listenTls`、
  `acceptTcp`/`acceptTcpTimeout`、`acceptTcpMany`、`localPort`、
  `closeServer`、`readChunk`、`writeChunk`、`closeStream`、`withStream`

只有挂载名为 `stdlib` 的代码可声明 `@root`（否则 `E-ROOT-NOT-TRUSTED`）。

## `list.subl`——`List[T]`

链表：`Nil`、`Cons[T]`、类型 `List[T] = Nil | Cons[T]`，外加一个具体的
`Nat` 链表 `NList`。

函数：`listLength`、`listAppend`、`listMap`、`listFilter`、
`listReverse`/`listReverseOnto`、`listRange`/`rangeFrom`/`range`、
`listFold`、`listGet`、`listTake`、`listDrop`、`listSlice`、
`listInsert`、`listSort`、`listIsEmpty`、`listHead`、`listTail`、
`listLast`、`listConcat`、`listFlatMap`、`listAny`、`listAll`、
`listElem`、`listSum`、`listRepeat`、`listZip`、`listUpdateAt`、
`listMem`、`listNonEmpty`。

方法风格扩展（带契约）：`List[T].filter`、`.map`、`.append`、`.reverse`、
`.take`、`.drop`、`.first`、`.last`、`.get`。

## `map.subl` / `set.subl`——关联表结构

`Map[K,V]`（`MapNil`/`MapCons`）：`mapNew`、`mapInsert`、`mapHas`、
`mapLookup`、`mapCount`、`mapDelete`、`mapKeys`、`mapValues`、
`mapToList`、`mapFromList`；外加键值均为 `Nat` 的具体版 `NMap`。
`Set[T]`（`SetNil`/`SetCons`）：`setNew`、`setHas`、`setInsert`、
`setCount`、`setDelete`、`setToList`、`setFromList`、`setMerge`、
`setIntersect`、`setDifference`；外加具体版 `NSet`。

注意 `eq` 参数：这些容器是结构式的，泛型相等要显式以
`(K, K) => Bool` 传入。

## `optional.subl` / `result.subl`——`Option` 与 `Result`

`Option[T] = NoValue | SomeValue[T]`：`some`、`none`、`optionGetOr`、
`optionIsSome`/`optionIsNone`、`optionMap`、`optionAndThen`、
`optionToList`。外加具体的 `NatOpt`。

`Result[T,E] = Ok[T] | Err[E]`：`resultGetOr`、`resultIsOk`/`resultIsErr`、
`resultMap`、`resultMapErr`、`resultAndThen`；外加 `Pair`、`StrPair`
和具体的 `NatResult`。

## `string.subl` / `math.subl`

字符串：`greet`、`shout`、`strIsEmpty`、`strRepeat`、`strConcatAll`、
`strJoin`、`strSurround`（都建在 `core` 的根原语上）。

`Nat` 上的数学（全程结构递归）：`sumTo`、`fact`、`fib`、互递归的
`isEven`/`isOdd`、`modNat`、`gcd`、`natAbsDiff`、`clampNat`、`square`、
`cube`、`triangle`（`(n*(n+1))/2`，在 `Nat` 上下文里整除所以正确）。

## `io.subl`——IO 循环

`repeatIO(n, step)`（会停机）、`forever(step)` 与
`whileIO(init, cond, step)`——后两者标了 `@diverges`。

## `traits.subl`、`theorems.subl`、`axioms.subl`

- `traits.subl`：`Show`、`Eq[T]`、`Ord[T]`。
- `theorems.subl`：五条 `@theorem`——`addComm`、`addAssoc`、`addZero`、
  `mulOne`、`mulZero`——每条都用 `#ring` 证明。
- `axioms.subl`：两条演示用 `axiom`，`1 + 1 = 2` 与 `2 + 2 = 4`
  （这就是 `subl-frontend axioms stdlib` 报出的数字：2）。

## 小型导览（输出已实跑验证）

```subl
fun main(): IO[Null] = do {
    print(toStr(stdlib::listLength(1..10)))
    print(toStr(stdlib::listSum(1..10)))
    print(stdlib::greet("Ada"))
    print(toStr(stdlib::fact(5)))
    print(toStr(stdlib::gcd(12, 18)))
}
```

```text
10
55
Hello, Ada!
120
6
```

Set/Map 速写（来自 conformance 用例）：

```subl
var s = stdlib::setAdd(stdlib::setAdd(stdlib::setEmpty(), 1), 2)
print(toStr(stdlib::setSize(s)))              // 2
var m = stdlib::mapPut(stdlib::mapPut(stdlib::mapEmpty(), 1, 10), 2, 20)
print(toStr(stdlib::mapGet(m, 2, 0)))          // 20
```
