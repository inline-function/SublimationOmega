[中文](../zh/contracts.md) | English

# Contracts

Contracts are the language's refinement mechanism. A precondition is an
obligation on callers; a postcondition is an obligation on the function body
and a fact for callers. The same syntax is used on functions, extensions,
function types and struct constructors.

## Preconditions

A precondition follows the parameter list:

```subl
fun safeDiv(a: Int, b: Int)<$2 != 0>: Int = a / b
```

`$2` refers to the second parameter. The call is accepted only if the prover
can establish the precondition at the call site:

```subl
fun main(): IO[Null] {
    var y = 2
    axiom y != 0
    print(toStr(safeDiv(10, y)))
}
```

With an unknown divisor, the caller must add a fact or a matching precondition:

```subl
fun call(b: Int)<b != 0>: Int = safeDiv(10, b)
```

A call whose precondition cannot be proved is `E-CANNOT-PROVE`. This is a
compile-time error, not a runtime check.

<a id="dollar-and-n"></a>

### `$` and `$n`

| Form | Meaning |
|---|---|
| `$` | The return value, in a **postcondition** |
| `$1`, `$2`, … | The 1st, 2nd, … parameter, in a precondition or postcondition |
| `self` | The receiver in an extension contract |

For a method, `$1` is the receiver and `$2` is the first explicit argument.
This matches the function-type encoding `T.(A) => B` ≡ `(T, A) => B`.

Errors:

- `$0` → `E-PARAM-REF-INDEX`;
- an index beyond the arity → `E-PARAM-REF-ARITY`;
- `$` outside a postcondition → `E-DOLLAR-OUTSIDE-POST`;
- `$n` outside a contract → `E-PARAM-REF-OUTSIDE-CONTRACT`.

Do not confuse the contract `$` with the implicit lambda parameter:

```subl
xs.filter({ $ != 0 })      // $ is the lambda parameter
fun f(x: Nat): Nat<$ > 0>  // $ is the return value
```

The two uses are contextual. In `{ $ != 0 }` the expected type is a unary
function, so `$` names its argument. In a contract, `$` always names the
return value.

## Postconditions

A postcondition follows the return type:

```subl
fun abs(n: Int): Int<$ >= 0> =
    if (n < 0) 0 - n else n
```

The body must prove it. Once proved, callers may use it as a fact and the
result type is narrowed:

```subl
fun needNat(n: Nat): Nat = n

fun main(): IO[Null] =
    print(toStr(needNat(abs(0 - 5))))   // abs : Int, but $ >= 0 makes it Nat-compatible
```

If the body cannot establish the postcondition, the definition fails with
`E-CANNOT-PROVE`:

```subl
fun bad(n: Int): Int<$ >= 0> = n   // E-CANNOT-PROVE
```

Several postconditions may be written comma-separated; they are conjoined:

```subl
fun pin(n: Nat): Nat<
    n ∈ tagged,
    $ = n
> {
    axiom n ∈ tagged
    n
}
```

### Postconditions that mention parameters

A postcondition can relate the result to arguments:

```subl
fun seven(x: Int): Int<x = 7> {
    axiom x = 7
    7
}
```

At a call site `seven(n)`, the instance `n = 7` is injected. Companion
propositions record the type and value arguments; see
[prover](prover.md#companion-propositions).

### Function bodies and `$`

In a `= expression` body, `$` in the postcondition is replaced by the returned
term before proof search. This makes contracts such as `<$ = a + b>` cheap to
check:

```subl
fun addNat(a: Nat, b: Nat): Nat<$ = a + b> = a + b
```

For block bodies, the block's final expression is the return value; proof
statements before it do not contribute to the result term.

## No return type

If a function returns `Null`, the postcondition can be attached directly:

```subl
fun tagged(n: Nat): <n ∈ tagged> {
    axiom n ∈ tagged
}
```

This is the `: <prop>` form: no explicit return type, result `Null`.

## Function-type contracts

Function types can carry contracts positionally:

```subl
fun inc(x: Nat)<$1 > 0>: Nat<$ > 0> = x + 1

fun main(): IO[Null] = do {
    var g: (Nat)<$1 > 0> => Nat<$ > 0> = inc
    print(toStr(g(3)))
}
```

Rules:

- The contract on the value must match the contract on the type; a mismatch is
  `E-TYPE-MISMATCH`.
- Calling a contracted function value verifies its precondition and injects its
  postcondition, exactly like calling a named function.
- Assigning an uncontracted function to a contracted type is rejected:

  ```subl
  fun plain(x: Nat): Nat = x
  var g: (Nat)<$1 > 0> => Nat<$ > 0> = plain   // E-TYPE-MISMATCH
  ```

## Contract propagation

Contracts travel with function values through:

- aliases: `var g = f`;
- struct fields: `var h = Holder(pin); var g = h.f`;
- return values: `fun make(): (Nat) => Nat = pin`;
- forwarded parameters: `fun applyFn(f: (Nat) => Nat, k: Nat): Nat = f(k)`;
- trait dictionaries and generic constraints.

The conformance cases
[`contract-through-field`](../../tests/conformance/cases/contract-through-field/main.subl),
[`contract-through-parameter`](../../tests/conformance/cases/contract-through-parameter/main.subl)
and
[`contract-through-return`](../../tests/conformance/cases/contract-through-return/main.subl)
exercise these paths.

## Extension contracts

Extensions use the same syntax; `self` is available and `$1` is the receiver:

```subl
struct Box(value: Nat)

fun Box.add(n: Nat)<self : Box ∧ n > 0>: Nat<n + 1 > 0> = n + 1

fun demo(k: Nat)<k > 0>: Nat {
    var b = Box(1)
    var y = b.add(k)
    ∴ k + 1 > 0
    y
}
```

The call site proves `self : Box ∧ k > 0`, then receives `k + 1 > 0`.
Local extensions support contracts too.

## Struct constraints

A `struct` declaration may end with a postcondition:

```subl
struct Positive(n: Int)<n > 0>

fun main(): IO[Null] {
    var n: Int = 1
    var p = Positive(n)
    ∴ n > 0
    print("ok")
}
```

Construction checks the constraint and injects it into the surrounding context.
If it cannot be proved, construction fails with `E-CANNOT-PROVE`. The
conformance case is
[`struct-context`](../../tests/conformance/cases/struct-context/main.subl).

Generic struct fields also generate companion facts such as
`Box.value<[T](v)> → v : T`; see [prover](prover.md#companion-propositions).

## Trait member contracts

Trait members may declare pre/postconditions:

```subl
trait Guarded {
    fun checked(n: Nat)<n > 0>: Nat<n + 1 > 0>
}

struct Box(value: Nat)
fun Box.checked(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1
```

Both dictionary dispatch (`viaGeneric`) and concrete receiver calls
(`viaTrait`) verify the precondition and inject the postcondition. The witness
compatibility check requires:

- the extension precondition is implied by the member precondition;
- the extension postcondition implies the member postcondition.

A violation is `E-WITNESS-CONTRACT`. See
[`trait-member-contract`](../../tests/conformance/cases/trait-member-contract/main.subl).

## Refinement and fallback

Postconditions participate in result-type narrowing. If a call's postcondition
cannot be established strongly enough to narrow a union or numeric type, the
caller simply keeps the declared type; this is **not** an error. Only a failed
proof obligation at a definition or a failed precondition at a call site is an
error.

Example: an `Int` function with `<$ >= 0>` is usable where `Nat` is expected.
Without the postcondition, the caller would need an explicit narrowing
(`if (x is Nat)`) or a proof.

## Practical advice

- Write preconditions in terms of named parameters when possible; `$n` is best
  for generated or positional specifications.
- Keep postconditions in the fragment the prover handles: linear arithmetic,
  equalities, type membership, simple container membership.
- Use `axiom` only when the property is intentionally trusted; it is the
  escape hatch, not a proof.
- For container membership postconditions, stdlib currently asserts some facts
  with `axiom` inside the function body; the interface is stable even where the
  proof is deferred. See [stdlib](stdlib.md#list) and
  [limitations](limitations.md#prover-limits).