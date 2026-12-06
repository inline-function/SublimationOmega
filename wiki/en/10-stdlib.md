# Standard library

[中文](../zh/10-stdlib.md) | English

Mount the standard library with `.settings`:

```text
mount stdlib ../../stdlib
```

All names are module-qualified:

```subl
stdlib::listLength(xs)
stdlib::strConcat("a", "b")
```

This chapter groups the common APIs by type. Exact signatures are in
`stdlib/*.subl`.

## 1. List

```subl
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
```

Construction:

```subl
var xs: stdlib::List[Nat] = stdlib::Cons(
    1,
    stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)),
)
```

An empty list needs an annotation:

```subl
var empty: stdlib::List[Str] = stdlib::Nil
```

Pattern matching:

```subl
when(xs) {
    stdlib::Nil -> 0
    is stdlib::Cons(h, t) -> 1 + stdlib::listLength(t)
}
```

### Free functions

| Function | Meaning |
|---|---|
| `listLength(xs)` | length |
| `listAppend(a, b)` | concatenate |
| `listMap(xs, f)` | map |
| `listFilter(xs, keep)` | filter |
| `listFold(xs, init, step)` | fold |
| `listReverse(xs)` | reverse |
| `listReverseOnto(xs, acc)` | reverse with accumulator |
| `listTake(xs, n)` | first n |
| `listDrop(xs, n)` | drop first n |
| `listSlice(xs, start, count)` | slice |
| `listInsert(xs, value, before)` | insert by comparator |
| `listSort(xs, before)` | sort by comparator |
| `listIsEmpty(xs)` | empty check |
| `listHead(xs)` | head, returns `Result` |
| `listTail(xs)` | tail; empty returns `Nil` |
| `listLast(xs)` | last, returns `Result` |
| `listConcat(xs)` | flatten one level |
| `listFlatMap(xs, f)` | map + concat |
| `listAny(xs, pred)` | any |
| `listAll(xs, pred)` | all |
| `listElem(xs, target, eq)` | membership |
| `listSum(xs)` | sum a Nat list |
| `listRepeat(value, n)` | repeat |
| `listZip(a, b)` | pair elements |
| `listUpdateAt(xs, i, value)` | update index |
| `listGet(xs, i)` | index access, returns `Result` |

Example:

```subl
var xs = stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)))
print(toStr(stdlib::listLength(xs)))                      // 3
print(toStr(stdlib::listFold(xs, 0, { a, x => a + x })))  // 6
print(toStr(stdlib::listSum(stdlib::listMap(xs, { x => x * 2 })))) // 12
```

### Method form

`List` also has extension methods:

```subl
xs.filter({ x => x > 1 })
xs.map({ x => x * 2 })
xs.append(ys)
xs.reverse()
xs.take(2)
xs.drop(1)
```

They do the same as the free functions; method form is shorter in chains.

### Ranges

```subl
range(start, end)        // inclusive; empty if start > end
rangeFrom(start, count)  // count values starting at start
listRange(n)             // n-1 .. 0, descending
```

`start..end` lowers to `stdlib::range(start, end)`:

```subl
print(toStr(stdlib::listSum(1..10)))   // 55
print(toStr(stdlib::listLength(5..1))) // 0
```

`listRange` is the old name and is easy to confuse with `range`; prefer `range`
or `..` in new code.

`listGet`, `listHead`, and `listLast` return `Result`:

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

| Function | Meaning |
|---|---|
| `some(value)` | `SomeValue(value)` |
| `none()` | `NoValue`; usually needs type context |
| `optionGetOr(o, default)` | value or default |
| `optionIsSome(o)` | has a value |
| `optionIsNone(o)` | empty |
| `optionMap(o, f)` | map inner value |
| `optionAndThen(o, f)` | chain returning Option |
| `optionToList(o)` | list of zero or one element |

```subl
var o: stdlib::Option[Nat] = stdlib::some(5)
print(toStr(stdlib::optionGetOr(o, 0)))    // 5
print(toStr(stdlib::optionGetOr(stdlib::none[Nat](), 0))) // 0
```

## 3. Result and Pair

```subl
struct Ok[T](value: T)
struct Err[E](error: E)
type Result[T, E] = Ok[T] | Err[E]

struct Pair[A, B](first: A, second: B)
```

| Function | Meaning |
|---|---|
| `resultGetOr(r, default)` | value or default |
| `resultIsOk(r)` | success |
| `resultIsErr(r)` | failure |
| `resultMap(r, f)` | map success value |
| `resultMapErr(r, f)` | map error |
| `resultAndThen(r, f)` | chain returning Result |

```subl
fun parsePositive(n: Nat): stdlib::Result[Nat, Str] =
    if (n > 0) stdlib::Ok(n)
    else stdlib::Err("not positive")
```

Pattern:

```subl
when(parsePositive(3)) {
    is stdlib::Ok(n) -> print(toStr(n))
    is stdlib::Err(e) -> print(e)
}
```

## 4. Set

Generic version:

```subl
struct SetNil
struct SetCons[T](elem: T, tail: Set[T])
type Set[T] = SetNil | SetCons[T]
```

| Function | Meaning |
|---|---|
| `setNew()` | empty set |
| `setInsert(s, x, eq)` | insert |
| `setHas(s, x, eq)` | membership |
| `setCount(s)` | size |
| `setDelete(s, x, eq)` | delete |
| `setToList(s)` | to list |
| `setFromList(xs, eq)` | from list |
| `setMerge(a, b, eq)` | union |
| `setIntersect(a, b, eq)` | intersection |
| `setDifference(a, b, eq)` | difference |

`eq` is an equality function:

```subl
var s = stdlib::setFromList(
    stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(2, stdlib::Nil))),
    { a: Nat, b: Nat => a == b },
)
print(toStr(stdlib::setCount(s)))  // 2
```

There are also Nat-specific functions: `setEmpty`, `setContains`, `setAdd`,
`setSize`, `setUnion`. Prefer the generic version in new code.

## 5. Map

Generic version:

```subl
struct MapNil
struct MapCons[K, V](key: K, value: V, tail: Map[K, V])
type Map[K, V] = MapNil | MapCons[K, V]
```

| Function | Meaning |
|---|---|
| `mapNew()` | empty map |
| `mapInsert(m, k, v, eq)` | insert/overwrite |
| `mapHas(m, k, eq)` | key exists |
| `mapLookup(m, k, default, eq)` | lookup |
| `mapCount(m)` | number of pairs |
| `mapDelete(m, k, eq)` | delete |
| `mapKeys(m)` | key list |
| `mapValues(m)` | value list |
| `mapToList(m)` | `Pair` list |
| `mapFromList(xs, eq)` | from a `Pair` list |

```subl
var m: stdlib::Map[Str, Nat] = stdlib::mapNew()
var m2 = stdlib::mapInsert(m, "a", 10, { a: Str, b: Str => a == b })
print(toStr(stdlib::mapLookup(m2, "a", 0, { a: Str, b: Str => a == b }))) // 10
```

Nat-specific: `mapEmpty`, `mapPut`, `mapGet`, `mapSize`.

## 6. Math

```text
sumTo(n)         1 + ... + n
fact(n)          factorial
fib(n)           Fibonacci
isEven(n), isOdd(n)
modNat(a, b)     modulo; returns a when b == 0
gcd(a, b)
natAbsDiff(a, b)
clampNat(n, lo, hi)
square(n), cube(n)
triangle(n)      n * (n + 1) / 2
```

Roots:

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

The standard library declares:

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

Implement with extensions:

```subl
struct Item(name: Str)
fun Item.show(): Str = self.name

var shown: stdlib::Show = Item("apple")
print(shown.show())
```

## 9. Other roots

```text
hostDouble(n): Nat
jsonGet(json, key): Str
jsonAt(json, index): Str
jsonToStr(value): Str
now(): IO[Int]
rand(): IO[Rat]
```

`jsonAt` is used by the large interpreter example to index characters in a JSON
string, because the language has no character primitive.

IO roots (files, streams, networking, concurrency) are covered in
[IO](09-io.md).

## 10. Usage advice

- `listGet`, `listHead`, and `listLast` use `Result`; do not assume success.
- `listTail` returns `Nil` on an empty list instead of failing.
- Generic Set/Map need an explicit equality function; there is no automatic
  `Eq` dictionary.
- `toStr` is only for basic values; format lists and custom types yourself.
- `range` is inclusive; `listRange(n)` is the old `n-1..0` (descending).
- Some list postconditions in the standard library are backed by `axiom`, not a
  complete formal proof.