# Contracts

[中文](../zh/06-contracts.md) | English

Contracts are a defining feature: a function can write down what must hold
before a call and what it guarantees on return.

## 1. Basic form

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b
```

- `<b != 0>` is a precondition, placed after the parameter list and before the
  return type.
- `: Int` is the return type.
- A `<...>` after the return type is a postcondition.

With a postcondition:

```subl
fun safeHalf(value: Nat)<value > 0>: Nat<$ * 2 <= value> = value / 2
```

Here `$` is the return value.

Full shape:

```text
fun name(args)<pre>: Ret<post>
```

Multiple conditions are comma-separated:

```subl
fun f(x: Nat)<x > 0>: Nat<
    $ > 0,
    $ <= x
> = x
```

## 2. Who is responsible for what

Precondition:

- Inside the function, it is an assumption.
- At the call site, it is an obligation.

Postcondition:

- Inside the function, it is an obligation at return.
- At the call site, it is an assumption after the call.

Example:

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun call(b: Int)<b != 0>: Int = safeDiv(10, b)
```

Inside `safeDiv`, assume `b != 0`. At the call in `call`, prove the second
argument is non-zero. The precondition of `call` is exactly `b != 0`, so it
goes through.

This fails:

```subl
fun bad(b: Int): Int = safeDiv(10, b)
```

The compiler reports `E-CANNOT-PROVE`: it does not know whether `b` can be zero.

## 3. `$` and `$n`

In a **postcondition**:

- `$` is the return value.
- `$1` is the first parameter.
- `$2` is the second parameter.
- and so on.

```subl
fun inc(x: Nat)<$1 > 0>: Nat<$ > 0> = x + 1
```

means the first argument is positive and the result is positive.

For an extension function, `self` is the first positional parameter:

```subl
struct Box(value: Nat)

fun Box.add(n: Nat)<self : Box ∧ n > 0>: Nat<$ > 0> = n + 1
```

So `$1` is `self` and `$2` is `n`. Using the names `self` and `n` is usually
more readable.

`$0` is invalid; numbering starts at 1. Out-of-range references report
`E-PARAM-REF-ARITY`.

In a **lambda**, `$` is the implicit parameter, not the return value:

```subl
stdlib::listMap(1..3, { $ + 1 })
```

The same symbol means different things in different contexts; this is one of
the language’s quirks to get used to.

## 4. Contracts on function types

Function types can carry pre/postconditions:

```subl
type Checked = (Nat)<$1 > 0> => Nat<$ > 0>
```

- `(Nat)` is the parameter type.
- `<$1 > 0>` is the parameter contract.
- `=>` separates parameters from the return type.
- `<$ > 0>` is the result contract.

Assigning a function to a checked type requires compatible contracts:

```subl
fun inc(x: Nat)<x > 0>: Nat<$ > 0> = x + 1

var g: Checked = inc
print(toStr(g(3)))
```

Assigning a function without the precondition to `Checked` reports
`E-TYPE-MISMATCH`: callers rely on the contract, so the implementation must
accept it.

## 5. Contracts travel with function values

Contracts are not limited to declarations. They propagate through aliases,
fields, parameters, and returns:

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun main(): IO[Null] = do {
    var g = safeDiv
    var x = 10
    var y = 2
    axiom y != 0
    print(toStr(g(x, y)))
}
```

`g` still carries the `b != 0` obligation. Here `axiom y != 0` supplies the
proof.

Fields and returns work similarly:

```subl
fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

struct Holder(f: (Int, Int)<$2 != 0> => Int)

fun main(): IO[Null] = do {
    var h = Holder(safeDiv)
    var g = h.f
    var y = 3
    axiom y != 0
    print(toStr(g(6, y)))
}
```

## 6. Struct constraints

A `struct` can require a condition at construction:

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)
    ∴ n > 0
    print("ok")
}
```

Constructing `Positive(n)` requires proving `n > 0`, effectively a constructor
precondition.

## 7. Trait member contracts

Trait members may declare contracts, and implementations must match:

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct Box(value: Nat)

fun Box.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1

fun viaTrait(g: Guarded, n: Nat)<n > 0>: Nat {
    var y = g.checked(n)
    ∴ n + 1 > 0
    y
}
```

A call through the trait uses the trait contract; the implementation must
satisfy the same pre/postconditions.

## 8. Proof statements

Function bodies may contain proof statements:

```subl
fun inc(x: Nat)<x > 0>: Nat<x + 1 > 0> = x + 1

fun demo(k: Nat)<k > 0>: Nat {
    var y = inc(k)
    ∴ k + 1 > 0
    y
}
```

- `axiom P` assumes `P`.
- `∴ P` proves `P` and adds it to the context.
- `∵ P, Q ∴ R` derives `R` from `P, Q`.

`axiom` is an assumption, not an automatic proof. It keeps you moving but can
hide a real gap; use it sparingly in library code.

## 9. Companion propositions

For a declared function `f`, you can write in a proposition:

```subl
f<args>
```

This reads as “`f` satisfies its companion proposition at `args`”. Postconditions
are injected at call sites through companion propositions.

The concept is most useful in containers and higher-order functions:

```subl
fun nonzero(xs: stdlib::List[Nat], e: Nat): stdlib::List[Nat]<
    (e ∈ $) → (e ≠ 0)
> = xs.filter({ $ != 0 })
```

The `filter` postcondition knows result elements come from `self`; the lambda
postcondition knows `$ != 0`; together they prove every result element is
non-zero.

Everyday code does not always need explicit companion propositions; knowing
they exist explains why some postconditions pass automatically.

## 10. Common contract errors

| Error | Cause |
|---|---|
| `E-CANNOT-PROVE` | a precondition cannot be proved at the call, or a postcondition at return |
| `E-PARAM-REF-ARITY` | `$n` is beyond the parameter count |
| `E-PARAM-REF-INDEX` | wrote `$0` |
| `E-PARAM-REF-OUTSIDE-CONTRACT` | positional reference outside a contract |
| `E-DOLLAR-OUTSIDE-POST` | used the result marker where it is not allowed |
| `E-TYPE-MISMATCH` | function-value contracts are incompatible |

Debugging order:

1. Check the precondition itself.
2. Check whether the call site can prove it.
3. If a postcondition fails, check whether the body really satisfies it.
4. Only then add intermediate `∴` facts or stronger lemmas; avoid `axiom` as a
   first move.