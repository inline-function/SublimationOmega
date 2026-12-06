[中文](../zh/stdlib.md) | English

# Standard library (v1)

The v1 standard library lives in [`stdlib/`](../../stdlib/). It is compiled as
a single module named `stdlib`, so all of its declarations are accessed as
`stdlib::name` from other modules. There are no per-file submodules.

```text
mount stdlib ../../stdlib
```

Mount paths are relative to the project directory. Examples under
`examples/<name>/` use `../../stdlib`; a project directly under the repository
root uses `../stdlib`. The two universal builtins are not in `stdlib`:

```subl
print: (Str) => IO[Null]
toStr: (Any) => Str
```

The rest of this page lists the public surface. Signatures are copied from the
`.subl` sources; when in doubt, the source is authoritative.

## `core`

Host primitives and basic runtime types. All `@root` declarations are in
[`stdlib/core.subl`](../../stdlib/core.subl).

### String, math and JSON helpers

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

### IO roots

```subl
readLine(): IO[Str]
readFile(path: Str): IO[Str]
writeFile(path: Str, contents: Str): IO[Null]
readFileResult(path: Str): IO[Result[Str, Str]]
writeFileResult(path: Str, contents: Str): IO[Result[Null, Str]]
now(): IO[Int]
rand(): IO[Rat]
```

### Concurrency and IO constructors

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

### Streams, servers and TLS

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

See [IO](io.md) for sequencing, `do`, `<-`, cancellation and examples.

## `list`

Source: [`stdlib/list.subl`](../../stdlib/list.subl).

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
```

`List[T]` is a persistent singly linked list. Values are built with
`stdlib::Nil` and `stdlib::Cons` from outside the module:

```subl
var xs: stdlib::List[Nat] =
    stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)))
```

### Functions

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

Notes:

- `listGet` returns `Err("index out of bounds")` on an out-of-range index.
- `listHead` / `listLast` return `Err("empty list")` when empty.
- `listRange(n)` is the older helper; it produces the `n` values
  `n-1, n-2, ..., 0`. `range(start, end)` is the ascending inclusive range used
  by the `..` syntax.
- `listTake`/`listDrop` are count-based and return `Nil` rather than failing.

### Extension methods

The same module declares extensions with contracts and companion facts:

```subl
fun List[T].filter[T](keep: (T) => Bool): List[T]<...>
fun List[T].map[T, U](f: (T) => U): List[U]<...>
fun List[T].append[T](other: List[T]): List[T]<...>
fun List[T].reverse[T](): List[T]<...>
fun List[T].take[T](count: Nat): List[T]<...>
fun List[T].drop[T](count: Nat): List[T]<...>
```

They are callable with method syntax:

```subl
var evens = xs.filter({ x: Nat => stdlib::modNat(x, 2) == 0 })
var doubled = xs.map({ x: Nat => x * 2 })
var combined = xs.append(xs)
```

`%` is **not** an expression operator in v1; use `stdlib::modNat` or
`x - (x / n) * n` in an integer context.

The extensions' postconditions express membership and length properties. Some
membership facts are currently asserted with `axiom` inside the bodies; the
interfaces are stable. See
[`docs/spec/CONTEXT.md`](../../docs/spec/CONTEXT.md).

## `optional`

Source: [`stdlib/optional.subl`](../../stdlib/optional.subl).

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

Example:

```subl
var o: stdlib::Option[Nat] = stdlib::some(3)
print(toStr(stdlib::optionGetOr(o, 0)))   // 3
print(toStr(stdlib::optionGetOr(stdlib::none(), 0))) // 0
```

The module also contains a small `NatOpt` demo (`optSome`, `optOrElse`) used by
older examples. Prefer `Option[T]` in new code.

> Naming note: [`docs/spec/decisions.md`](../../docs/spec/decisions.md) D-003 describes
> `Optional[T] = T | None`; the v1 stdlib exposes `Option[T]` with
> `NoValue` / `SomeValue`. Use the stdlib names.

## `result`

Source: [`stdlib/result.subl`](../../stdlib/result.subl).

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

`Result` is the language's error channel. There is no `panic`; roots such as
`readFileResult` return `Result`. `Pair` and `StrPair` are used by the
concurrency roots.

## `set`

Source: [`stdlib/set.subl`](../../stdlib/set.subl).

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

Equality is supplied explicitly as an `eq` function; there is no implicit
`Eq` instance. A `Nat`-specific demo (`NSet`, `setEmpty`, `setContains`,
`setAdd`, `setSize`, `setUnion`) is also present.

## `map`

Source: [`stdlib/map.subl`](../../stdlib/map.subl).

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

`mapLookup` returns the supplied default on a missing key. A `Nat`-specific
demo (`NMap`, `mapEmpty`, `mapPut`, `mapGet`, `mapSize`) is also present.

## `math`

Source: [`stdlib/math.subl`](../../stdlib/math.subl).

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

`modNat(a, 0)` returns `a`. `triangle(n)` is `(n * (n + 1)) / 2` and relies on
integer division in the `Nat` return context.

## `string`

Source: [`stdlib/string.subl`](../../stdlib/string.subl).

```subl
greet(name: Str): Str
shout(name: Str): Str
strIsEmpty(s: Str): Bool
strRepeat(s: Str, count: Nat): Str
strConcatAll(xs: List[Str]): Str
strJoin(xs: List[Str], sep: Str): Str
strSurround(left: Str, middle: Str, right: Str): Str
```

`greet("ada")` is `"Hello, ada!"`; `shout` upper-cases it. These are ordinary
library functions built on the `strConcat`/`strUpper` roots.

## `traits`

Source: [`stdlib/traits.subl`](../../stdlib/traits.subl).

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

There are no default implementations and no `Functor`/`Applicative` in v1.
A type satisfies a trait when visible extensions implement all members. See
[functions](functions.md#traits-and-witnesses).

## `theorems`

Source: [`stdlib/theorems.subl`](../../stdlib/theorems.subl).

```subl
addComm(a: Nat, b: Nat): Null<a + b = b + a>
addAssoc(a: Nat, b: Nat, c: Nat): Null<a + b + c = a + (b + c)>
addZero(a: Nat): Null<a + 0 = a>
mulOne(a: Nat): Null<a * 1 = a>
mulZero(a: Nat): Null<a * 0 = 0>
```

These are real `@theorem` declarations discharged by `#ring`. Use them through
`∵ form, premises ∴ conclusion`; see [prover](prover.md#theorems) and
[`docs/spec/THEOREMS.md`](../../docs/spec/THEOREMS.md).

## `axioms`

Source: [`stdlib/axioms.subl`](../../stdlib/axioms.subl).

```subl
axiom 1 + 1 = 2
axiom 2 + 2 = 4
```

These are trusted global facts available when `stdlib` is mounted.

## Common usage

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

The runnable example
[`stdlib-list-v1`](../../tests/conformance/cases/stdlib-list-v1/main.subl)
covers head/last/concat/flatMap/any/all/elem/sum/repeat/updateAt/zip.
Additional conformance cases cover every module:
`stdlib-list-v1`, `stdlib-map-v1`, `stdlib-math-v1`, `stdlib-optional-v1`,
`stdlib-result-v1`, `stdlib-set-v1`, `stdlib-string-v1`, `stdlib-traits-v1`,
`stdlib-collections`, `stdlib-list-index-slice-sort`.