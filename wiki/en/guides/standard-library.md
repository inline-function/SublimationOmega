# Standard library

[Back to English Wiki](../README.md) | [中文](../../zh/guides/standard-library.md)

> This page lists only functions exercised by its probe. The source lives in [`stdlib/`](../../../stdlib/).

## Mount it first

```text
mount stdlib ../../../stdlib
```

The mount name is `stdlib`, so calls look like `stdlib::listLength`. A different mount name changes the prefix.

## List

```subl
var xs: stdlib::List[Nat] = 1..5   // both ends inclusive
```

`1..5` has five elements; `5..1` is empty; `1..1` has one.

| Function | Meaning | Measured |
|---|---|---|
| `stdlib::listLength(xs)` | length | `1..5` → `5` |
| `stdlib::listSum(xs)` | sum | `1..5` → `15` |
| `stdlib::listMap(xs, f)` | map | sum after `*2` → `30` |
| `stdlib::listFilter(xs, p)` | filter | drop 2, length → `4` |
| `stdlib::listFold(xs, init, f)` | fold | sum → `15` |
| `stdlib::listGet(xs, i)` | index, returns `Result` | index 1 → `2`; 99 → `Err` |
| `stdlib::listSort(xs, before)` | sort | `3,1,2` → `1,2,3` |

Extension methods (dot syntax):

```subl
xs.map { x: Nat => x * 10 }
xs.filter { x: Nat => x > 3 }
xs.append(6..10)
xs.reverse()
xs.take(2)
xs.drop(3)
```

> Generic extensions sometimes need an annotated lambda parameter (e.g. `{ x: Nat => ... }`), otherwise inference may report `E-CANNOT-INFER`.

Constructors: `stdlib::Cons(head, tail)`, `stdlib::Nil`.

## Option

```subl
var o: stdlib::Option[Nat] = stdlib::some(7)
var n: stdlib::Option[Nat] = stdlib::none[Nat]()
```

| Function | Measured |
|---|---|
| `stdlib::optionGetOr(o, d)` | `7` / `0` |
| `stdlib::optionIsSome(o)` | `true` |
| `stdlib::optionIsNone(n)` | `true` |
| `stdlib::optionMap(o, f)` | `7 + 1 = 8` |
| `stdlib::optionToList(o)` | sum `7` |

## Result

```subl
var ok: stdlib::Result[Nat, Str] = stdlib::Ok(3)
var err: stdlib::Result[Nat, Str] = stdlib::Err("bad")
```

| Function | Measured |
|---|---|
| `stdlib::resultGetOr(r, d)` | `3` / `0` |
| `stdlib::resultIsOk(r)` | `true` |
| `stdlib::resultIsErr(r)` | `true` |
| `stdlib::resultMap(r, f)` | `3 * 5 = 15` |

You can also match directly:

```subl
when(r) {
    is stdlib::Ok(v) -> ...
    is stdlib::Err(e) -> ...
}
```

## Set

```subl
var eq = { a: Nat, b: Nat => a == b }
var s = stdlib::setFromList(stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(1, stdlib::Nil))), eq)
```

| Function | Measured |
|---|---|
| `stdlib::setFromList(xs, eq)` | `[1,2,1]` → count `2` |
| `stdlib::setCount(s)` | `2` |
| `stdlib::setHas(s, 2, eq)` | `true` |

## Map

```subl
var m = stdlib::mapInsert(stdlib::mapNew[Str, Nat](), "a", 1, { a: Str, b: Str => a == b })
var m2 = stdlib::mapInsert(m, "b", 2, { a: Str, b: Str => a == b })
```

| Function | Measured |
|---|---|
| `stdlib::mapNew[K, V]()` | empty map |
| `stdlib::mapInsert(m, k, v, eq)` | insert |
| `stdlib::mapLookup(m, k, d, eq)` | `"b"` → `2` |
| `stdlib::mapCount(m)` | `2` |

## Math

| Function | Measured |
|---|---|
| `stdlib::fact(5)` | `120` |
| `stdlib::gcd(12, 18)` | `6` |
| `stdlib::fib(10)` | `55` |

## String

| Function | Measured |
|---|---|
| `stdlib::strConcat("hello ", "omega")` | `hello omega` |
| `stdlib::strLength("omega")` | `5` |
| `stdlib::strUpper("omega")` | `OMEGA` |
| `stdlib::strRepeat("ab", 3)` | `ababab` |
| `stdlib::strJoin(xs, "-")` | `a-b` |

## Complete example

```subl
fun main(): IO[Null] = do {
    // List
    var xs: stdlib::List[Nat] = 1..5
    print(toStr(stdlib::listLength(xs)))
    print(toStr(stdlib::listLength(5..1)))
    print(toStr(stdlib::listLength(1..1)))
    print(toStr(stdlib::listSum(xs)))
    print(toStr(stdlib::listSum(stdlib::listMap(xs, { x: Nat => x * 2 }))))
    print(toStr(stdlib::listLength(stdlib::listFilter(xs, { x: Nat => x != 2 }))))
    print(toStr(stdlib::listSum(xs.map { x: Nat => x * 10 })))
    print(toStr(stdlib::listLength(xs.filter { x: Nat => x > 3 })))
    print(toStr(stdlib::listSum(xs.append(6..10))))
    print(toStr(stdlib::listSum(xs.reverse())))
    print(toStr(stdlib::listSum(xs.take(2))))
    print(toStr(stdlib::listSum(xs.drop(3))))
    print(toStr(stdlib::resultGetOr(stdlib::listGet(xs, 1), 0)))
    print(toStr(stdlib::resultGetOr(stdlib::listGet(xs, 99), 0)))
    print(toStr(stdlib::listFold(xs, 0, { acc: Nat, x: Nat => acc + x })))
    var sorted = stdlib::listSort(
        stdlib::Cons(3, stdlib::Cons(1, stdlib::Cons(2, stdlib::Nil))),
        { a: Nat, b: Nat => a < b })
    print(stdlib::strJoin(stdlib::listMap(sorted, { x: Nat => toStr(x) }), ","))

    // Option
    var o: stdlib::Option[Nat] = stdlib::some(7)
    var n: stdlib::Option[Nat] = stdlib::none[Nat]()
    print(toStr(stdlib::optionGetOr(o, 0)))
    print(toStr(stdlib::optionGetOr(n, 0)))
    print(toStr(stdlib::optionIsSome(o)))
    print(toStr(stdlib::optionIsNone(n)))
    print(toStr(stdlib::optionGetOr(stdlib::optionMap(o, { x: Nat => x + 1 }), 0)))
    print(toStr(stdlib::listSum(stdlib::optionToList(o))))

    // Result
    var ok: stdlib::Result[Nat, Str] = stdlib::Ok(3)
    var err: stdlib::Result[Nat, Str] = stdlib::Err("bad")
    print(toStr(stdlib::resultGetOr(ok, 0)))
    print(toStr(stdlib::resultGetOr(err, 0)))
    print(toStr(stdlib::resultIsOk(ok)))
    print(toStr(stdlib::resultIsErr(err)))
    print(toStr(stdlib::resultGetOr(stdlib::resultMap(ok, { x: Nat => x * 5 }), 0)))

    // Set / Map
    var eq = { a: Nat, b: Nat => a == b }
    var s = stdlib::setFromList(stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(1, stdlib::Nil))), eq)
    print(toStr(stdlib::setCount(s)))
    print(toStr(stdlib::setHas(s, 2, eq)))

    var m = stdlib::mapInsert(stdlib::mapNew[Str, Nat](), "a", 1, { a: Str, b: Str => a == b })
    var m2 = stdlib::mapInsert(m, "b", 2, { a: Str, b: Str => a == b })
    print(toStr(stdlib::mapLookup(m2, "b", 0, { a: Str, b: Str => a == b })))
    print(toStr(stdlib::mapCount(m2)))

    // Math / String
    print(toStr(stdlib::fact(5)))
    print(toStr(stdlib::gcd(12, 18)))
    print(toStr(stdlib::fib(10)))
    print(stdlib::strConcat("hello ", "omega"))
    print(toStr(stdlib::strLength("omega")))
    print(stdlib::strUpper("omega"))
    print(stdlib::strRepeat("ab", 3))
    print(stdlib::strJoin(stdlib::Cons("a", stdlib::Cons("b", stdlib::Nil)), "-"))
}
```

Expected output:

```text
5
0
1
15
30
4
150
2
55
15
3
9
2
0
15
1,2,3
7
0
true
true
8
7
3
0
true
true
15
2
true
2
2
120
6
55
hello omega
5
OMEGA
ababab
a-b
```

## Verified

- Probe: `target/wiki-verify/stdlib/` (with `.settings`)
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/stdlib -o target/wiki-verify/out/stdlib.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/stdlib.sir -o target/wiki-verify/out/stdlib
node target/wiki-verify/out/stdlib/main.mjs
```
