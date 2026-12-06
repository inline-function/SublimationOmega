# Errors and limits

[中文](../zh/13-errors-and-limits.md) | English

This chapter collects common diagnostics, language boundaries, and debugging
orders.

## 1. Diagnostic format

```text
Error[E-CODE]: message
  --> path:line:col
  note: extra context
```

Read the code first, then the location. Codes are more stable than messages.

## 2. Quick reference

| Error | Typical cause | First thing to try |
|---|---|---|
| `E-NAME-UNKNOWN` | name missing, module not mounted, forgot `::` | check spelling, `.settings`, qualification |
| `E-UNBOUND-NAME` | variable out of scope | check binding location/destructuring |
| `E-TYPE-MISMATCH` | argument/return/branch types disagree | inspect intermediate types, add minimal annotation |
| `E-CANNOT-INFER` | generic has no information | add type arguments or variable type |
| `E-NOT-EXHAUSTIVE` | missing `when` case | add constructor or `_`/`else` |
| `E-PATTERN-TYPE` | constructor not in the union | check union members |
| `E-PATTERN-ARITY` | wrong constructor field count | compare with `struct` |
| `E-DESTRUCTURE-TYPE` | component type in destructuring | remove it, or use `is (a: T, b: U)` |
| `E-QUALIFIED-DOT` | used `.` for a module | use `::` |
| `E-NOT-TERMINATING` | recursion does not decrease | make an argument smaller or add fuel |
| `E-TRAIT-NOT-SATISFIED` | type does not implement trait | add extension, check constraint |
| `E-AMBIGUOUS-EXTENSION` | multiple same-named extensions | add explicit type or qualify |
| `E-ROOT-NOT-TRUSTED` | `@root` in ordinary module | declare only in trusted stdlib |
| `E-CANNOT-PROVE` | pre/post/theorem cannot be proved | add facts, split lemmas, inspect proposition |
| `E-STRATEGY-FAIL` | explicit strategy failed | change strategy or goal |
| `E-IO-EXPECTED` | pure value where IO is required | use `do` or `ioPure` |
| `W-UNUSED-IO` | bare IO not connected | add `do` or bind with `<-` |
| `W-ARROW-BLOCK` | `-> { ... }` used as block | use `:>` |
| `E-PARSE-EXPECTED-EXPR` | `-7`, newline after `->`, etc. | write `0 - 7` or use `:>` |
| `E-PARSE-EXPECTED-RPAREN` | unsupported operator such as `%` | use a library function |
| `E-HKT-UNSUPPORTED` | wrote `F[_]` | higher-kinded type constructors are not in the surface syntax |
| `E-RANK-N-UNSUPPORTED` | wrote `forall` in a type | use ordinary generics or value-level proofs |

## 3. Language boundaries

### No unary minus

```subl
-7          // syntax error
0 - 7       // ok
```

### No `%`

```subl
7 % 2                    // syntax error
stdlib::modNat(7, 2)     // ok
```

### No loops or assignment

There is no `for`, `while`, `break`, `continue`, or `x = x + 1`.

Use recursion and immutable data:

```subl
fun sumTo(n: Nat): Nat =
    if (n == 0) 0 else n + sumTo(n - 1)
```

### No `import`

Modules come from the project directory and `.settings` mounts. All `.subl`
files are collected; there is no import declaration.

### No overloading, named arguments, or defaults

Calls are positional. Field and parameter default values are not implemented.

### Destructuring component types

Only tuple `is` patterns allow component types:

```subl
is (a: Nat, b: Str) -> ...
```

`var (a: Nat, b: Str) = ...` and lambda destructuring report
`E-DESTRUCTURE-TYPE`.

### No higher-kinded types or rank-N

`F[_]` and `forall [T] ...` in types are rejected.

### No exceptions

Ordinary functions have no `throw`. Use `Result` for recoverable errors; IO
failures use `Result` or root-specific conventions.

### No lazy sequences

`1..10` is a `List[Nat]` and is constructed immediately. There are no
generators, stream syntax, or lazy evaluation.

### `Nat` is not a runtime assertion

`Nat` is a static type. `n - 1` can still produce `-1` when `n = 0`. Guarantee
boundaries yourself, preferably in preconditions.

### `toStr` is not a pretty-printer

```subl
print(toStr(stdlib::Cons(1, stdlib::Nil)))  // [object Object]
```

Write your own formatter for lists, structs, and unions, or implement `Show` and
call `.show()`.

## 4. Standard library boundaries

- `range` / `1..10` only accepts `Nat` endpoints.
- Ranges require mounting `stdlib`.
- `listGet`, `listHead`, and `listLast` return `Result`.
- Generic Set/Map require explicit equality functions.
- `modNat(a, 0)` returns `a` rather than an error.
- Some container postconditions in the standard library are backed by `axiom`,
  not a complete formal proof.

## 5. Prover boundaries

The prover is sound but incomplete:

- linear arithmetic, propositional logic, Nat induction, and some structural
  induction usually work
- nonlinear arithmetic, complex existential search, and algorithms needing
  custom invariants often fail
- `axiom` introduces assumptions; it is not a proof

When a proof fails:

1. split the goal
2. add intermediate `∴` facts
3. try a more suitable strategy
4. check quantifier domains
5. only then consider `axiom`, and document that it is an assumption

## 6. Checklist

### Names

- Is the spelling right?
- `stdlib::`, not `stdlib.`?
- Is `.settings` mounting the module?
- Are you compiling a directory or a single file?
- Is the type in another module and needs `mod::Type`?

### Types

- Is the return type written?
- Does the generic have information?
- Is an empty container annotated?
- Do branches agree?
- Do you need explicit type arguments?

### Patterns

- Does `when` cover every constructor?
- Is the constructor arity right?
- Does a guard leave a gap?
- Did you write `-> { ... }` instead of `:> { ... }`?

### Contracts

- Is the precondition right?
- Can the call site prove it?
- Does the body really guarantee the postcondition?
- Are `$n` indices right?
- In an extension, `self` is `$1`; did you count it?

### Recursion

- Does a recursive argument get structurally smaller?
- Does every mutual-recursion edge decrease?
- Do you need fuel?
- Did a wrapper hide the decrease?

### IO

- Did you use `do`?
- Is a bare IO action being discarded?
- Is `main` `IO[Null]`?
- Are file errors handled with `Result`?

## 7. Minimal reproduction

When something is strange, reduce to:

```subl
fun main(): IO[Null] = print("ok")
```

Add one feature at a time:

1. mount `stdlib`
2. add a function
3. add a type
4. add a contract
5. add a proof

The step where it breaks is the problem.

## 8. Final principles

- Make illegal states unconstructible.
- Let contracts express real assumptions, not after-the-fact `axiom`s.
- Keep recursion structurally clear.
- Keep module boundaries simple.
- Send errors through `Result`, not exceptions.

The language is small; these principles cover most real code.