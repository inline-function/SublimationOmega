# Standard library tour

[中文版](../../zh/guides/standard-library.md) · [Modules](../language/modules.md) · [Effects](../language/effects.md)

The standard library lives in `stdlib/` in this repository (twelve
`.subl` files). Mount it in your project's `.settings`:

```text
mount stdlib ../../stdlib
```

Then call things as `stdlib::listLength(...)`, `stdlib::fac`t — wait,
`stdlib::fact(5)`. Verify your mount by compiling the **project
directory** (see [Modules](../language/modules.md)).

> This page lists what actually exists in the files. One honesty note:
> `list.subl`'s header says plainly that some container postconditions
> (map/append/take/drop) currently rest on in-body `axiom`s, while
> filter/reverse are genuinely proven. Treat those method contracts as
> assumptions, not theorems.

## `core.subl` — host primitives (`@root`)

`Stream`, `Chunk`, `Server` handles plus 53 `@root` declarations:

- Text/math/JSON: `strConcat`, `strLength`, `strCharAt`, `strUpper`,
  `absInt`, `powNat`, `minNat`, `maxNat`, `hostDouble`,
  `jsonGet`/`jsonAt`/`jsonToStr`
- IO: `readLine`, `readFile`, `writeFile`, `readFileResult`,
  `writeFileResult`
- Combinators: `ioPure`, `ioFail`, `ioOk`, `ioResultFail`, `par2`,
  `par2Plain`, `par2Result`, `parAll`, `parMap`, `ioDelay`, `ioTimeout`,
  `ioCancelAfter`, `ioScope`, `race2`, `raceAll`, `ioFinally`
- Clock/random: `now`, `rand`
- Streams/network: `openRead`/`openWrite`/`openStdin`,
  `openTcp`/`openTcpTimeout`, `openTls`/`openTlsTimeout`,
  `listenTcp`/`listenTls`, `acceptTcp`/`acceptTcpTimeout`,
  `acceptTcpMany`, `localPort`, `closeServer`, `readChunk`,
  `writeChunk`, `closeStream`, `withStream`

Only code mounted as `stdlib` may declare `@root` (`E-ROOT-NOT-TRUSTED`
otherwise).

## `list.subl` — `List[T]`

Linked list: `Nil`, `Cons[T]`, type `List[T] = Nil | Cons[T]`, plus a
concrete `NList` for `Nat` lists.

Functions: `listLength`, `listAppend`, `listMap`, `listFilter`,
`listReverse`/`listReverseOnto`, `listRange`/`rangeFrom`/`range`,
`listFold`, `listGet`, `listTake`, `listDrop`, `listSlice`,
`listInsert`, `listSort`, `listIsEmpty`, `listHead`, `listTail`,
`listLast`, `listConcat`, `listFlatMap`, `listAny`, `listAll`,
`listElem`, `listSum`, `listRepeat`, `listZip`, `listUpdateAt`,
`listMem`, `listNonEmpty`.

Method-style extensions (with contracts): `List[T].filter`,
`.map`, `.append`, `.reverse`, `.take`, `.drop`, `.first`,
`.last`, `.get`.

## `map.subl` / `set.subl` — association lists

`Map[K,V]` (`MapNil`/`MapCons`) with `mapNew`, `mapInsert`, `mapHas`,
`mapLookup`, `mapCount`, `mapDelete`, `mapKeys`, `mapValues`,
`mapToList`, `mapFromList`; plus a concrete `NMap` over `Nat`.
`Set[T]` (`SetNil`/`SetCons`) with `setNew`, `setHas`, `setInsert`,
`setCount`, `setDelete`, `setToList`, `setFromList`, `setMerge`,
`setIntersect`, `setDifference`; plus a concrete `NSet`.

Note the `eq` parameter: these containers are structural, and generic
equality is passed in explicitly as `(K, K) => Bool`.

## `optional.subl` / `result.subl` — `Option` and `Result`

`Option[T] = NoValue | SomeValue[T]`: `some`, `none`, `optionGetOr`,
`optionIsSome`/`optionIsNone`, `optionMap`, `optionAndThen`,
`optionToList`. Also a concrete `NatOpt`.

`Result[T,E] = Ok[T] | Err[E]`: `resultGetOr`, `resultIsOk`/`resultIsErr`,
`resultMap`, `resultMapErr`, `resultAndThen`; plus `Pair`, `StrPair`,
and a concrete `NatResult`.

## `string.subl` / `math.subl`

Strings: `greet`, `shout`, `strIsEmpty`, `strRepeat`, `strConcatAll`,
`strJoin`, `strSurround` (all built on the `core` roots).

Math over `Nat` (structural recursion throughout): `sumTo`, `fact`,
`fib`, mutually recursive `isEven`/`isOdd`, `modNat`, `gcd`,
`natAbsDiff`, `clampNat`, `square`, `cube`, `triangle`
(`(n*(n+1))/2`, correct because the division is in a `Nat` context).

## `io.subl` — IO loops

`repeatIO(n, step)` (terminating), `forever(step)` and
`whileIO(init, cond, step)` — the latter two marked `@diverges`.

## `traits.subl`, `theorems.subl`, `axioms.subl`

- `traits.subl`: `Show`, `Eq[T]`, `Ord[T]`.
- `theorems.subl`: five `@theorem`s — `addComm`, `addAssoc`, `addZero`,
  `mulOne`, `mulZero` — each proved by `#ring`.
- `axioms.subl`: the two demo `axiom`s `1 + 1 = 2` and `2 + 2 = 4`
  (this is what `subl-frontend axioms stdlib` reports: 2).

## Mini tour (verified output)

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

Set/map sketch (from the conformance cases):

```subl
var s = stdlib::setAdd(stdlib::setAdd(stdlib::setEmpty(), 1), 2)
print(toStr(stdlib::setSize(s)))              // 2
var m = stdlib::mapPut(stdlib::mapPut(stdlib::mapEmpty(), 1, 10), 2, 20)
print(toStr(stdlib::mapGet(m, 2, 0)))          // 20
```
