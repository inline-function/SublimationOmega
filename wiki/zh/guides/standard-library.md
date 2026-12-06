# 标准库

[返回中文 Wiki](../README.md) | [English](../../en/guides/standard-library.md)

> 本页只列本页探针实际跑过的函数。标准库源码在 [`stdlib/`](../../../stdlib/)。

## 先挂载

```text
mount stdlib ../../../stdlib
```

挂载名是 `stdlib`，所以调用写成 `stdlib::listLength`。挂载名换成别的，前缀也要换。

## List

```subl
var xs: stdlib::List[Nat] = 1..5   // 两端都包含
```

`1..5` 产生 5 个元素；`5..1` 是空表；`1..1` 只有一个元素。

| 函数 | 说明 | 实测 |
|---|---|---|
| `stdlib::listLength(xs)` | 长度 | `1..5` → `5` |
| `stdlib::listSum(xs)` | 求和 | `1..5` → `15` |
| `stdlib::listMap(xs, f)` | 映射 | `*2` 后求和 → `30` |
| `stdlib::listFilter(xs, p)` | 过滤 | 去掉 2 后长度 → `4` |
| `stdlib::listFold(xs, init, f)` | 折叠 | 求和 → `15` |
| `stdlib::listGet(xs, i)` | 取下标，返回 `Result` | 下标 1 → `2`；99 → `Err` |
| `stdlib::listSort(xs, before)` | 排序 | `3,1,2` → `1,2,3` |

扩展方法（点号调用）：

```subl
xs.map { x: Nat => x * 10 }
xs.filter { x: Nat => x > 3 }
xs.append(6..10)
xs.reverse()
xs.take(2)
xs.drop(3)
```

> 泛型扩展方法有时需要给 lambda 参数标注类型（例：`{ x: Nat => ... }`），否则可能得到 `E-CANNOT-INFER`。

构造子：`stdlib::Cons(head, tail)`、`stdlib::Nil`。

## Option

```subl
var o: stdlib::Option[Nat] = stdlib::some(7)
var n: stdlib::Option[Nat] = stdlib::none[Nat]()
```

| 函数 | 实测 |
|---|---|
| `stdlib::optionGetOr(o, d)` | `7` / `0` |
| `stdlib::optionIsSome(o)` | `true` |
| `stdlib::optionIsNone(n)` | `true` |
| `stdlib::optionMap(o, f)` | `7 + 1 = 8` |
| `stdlib::optionToList(o)` | 求和 `7` |

## Result

```subl
var ok: stdlib::Result[Nat, Str] = stdlib::Ok(3)
var err: stdlib::Result[Nat, Str] = stdlib::Err("bad")
```

| 函数 | 实测 |
|---|---|
| `stdlib::resultGetOr(r, d)` | `3` / `0` |
| `stdlib::resultIsOk(r)` | `true` |
| `stdlib::resultIsErr(r)` | `true` |
| `stdlib::resultMap(r, f)` | `3 * 5 = 15` |

用 `when` 直接匹配也可以：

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

| 函数 | 实测 |
|---|---|
| `stdlib::setFromList(xs, eq)` | `[1,2,1]` → 元素数 `2` |
| `stdlib::setCount(s)` | `2` |
| `stdlib::setHas(s, 2, eq)` | `true` |

## Map

```subl
var m = stdlib::mapInsert(stdlib::mapNew[Str, Nat](), "a", 1, { a: Str, b: Str => a == b })
var m2 = stdlib::mapInsert(m, "b", 2, { a: Str, b: Str => a == b })
```

| 函数 | 实测 |
|---|---|
| `stdlib::mapNew[K, V]()` | 空表 |
| `stdlib::mapInsert(m, k, v, eq)` | 插入 |
| `stdlib::mapLookup(m, k, d, eq)` | `"b"` → `2` |
| `stdlib::mapCount(m)` | `2` |

## Math

| 函数 | 实测 |
|---|---|
| `stdlib::fact(5)` | `120` |
| `stdlib::gcd(12, 18)` | `6` |
| `stdlib::fib(10)` | `55` |

## String

| 函数 | 实测 |
|---|---|
| `stdlib::strConcat("hello ", "omega")` | `hello omega` |
| `stdlib::strLength("omega")` | `5` |
| `stdlib::strUpper("omega")` | `OMEGA` |
| `stdlib::strRepeat("ab", 3)` | `ababab` |
| `stdlib::strJoin(xs, "-")` | `a-b` |

## 完整例子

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

预期输出：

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

## 已验证

- 探针：`target/wiki-verify/stdlib/`（含 `.settings`）
- 命令：

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/stdlib -o target/wiki-verify/out/stdlib.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/out/stdlib.sir -o target/wiki-verify/out/stdlib
node target/wiki-verify/out/stdlib/main.mjs
```
