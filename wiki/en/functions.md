[中文](../zh/functions.md) | English

# Functions

Functions are pure, total and immutable. A function may be a top-level
declaration, a local declaration inside a block, a lambda, an extension method,
or a trait member signature.

## Declarations

```subl
fun add(a: Nat, b: Nat): Nat = a + b

fun greet(name: Str): Str {
    var prefix = "Hello, "
    stdlib::strConcat(prefix, name)
}
```

Syntax:

```text
fun [typeParams] [receiver] name [typeParams] ( params ) [ <pre> ]
    [ : returnType [ <post> ] | : <post> ]
    ( = expression | block )
```

- Parameter types are required; parameter names are local bindings.
- The body is either `= expression` or a block `{ ... }`.
- A block's value is its last expression; without one it is `Null`.
- There is no early `return` and no assignment.
- Calls are positional; there are no named arguments and no overloading.
- A non-generic function rejects type arguments with `E-ARITY`.

### Definitional equality

A single-expression body `= e` registers the natural definitional equality

```text
∀ parameters. f(parameters) = e
```

for the prover. Block bodies do not. This is why many proof-friendly functions
are written with `=` even when they are short:

```subl
fun double(n: Nat): Nat = n + n
```

The prover can unfold `double(3)` to `3 + 3`. A block body `{ n + n }` does not
get that automatic equation. See [prover](prover.md#definitional-equality).

## Recursion and termination

Every function must pass a size-change/structural-recursion check. The checker
accepts calls where an argument is structurally smaller than the corresponding
parameter:

```subl
fun countdown(n: Nat): Nat =
    if (n == 0) 0 else countdown(n - 1)

struct Nil
struct Cons(head: Nat, tail: List)
type List = Nil | Cons

fun total(xs: List): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> h + total(t)
}
```

Accepted decreases include:

- `n - k` on a `Nat`;
- a constructor field such as `t` from `is Cons(h, t)`;
- a field projection such as `n.next` from `is Node(n)`.

Not accepted:

```subl
fun loop(n: Nat): Nat = loop(n)            // E-NOT-TERMINATING

fun f(n: Nat, m: Nat): Nat =
    if (n == 0) 0 else f(m, n)             // E-NOT-TERMINATING: swapped args
```

There is no `unchecked` escape hatch. The diagnostic is
`E-NOT-TERMINATING`.

### Mutual recursion

Top-level and local mutually recursive functions are grouped into strongly
connected components. **Every** recursive edge must have a structurally
decreasing argument, matched by parameter position:

```subl
fun evenDepth(t: Tree): Bool = when(t) {
    Leaf -> True
    is Node(_, n) -> oddDepth(n)
}

fun oddDepth(t: Tree): Bool = when(t) {
    Leaf -> False
    is Node(_, n) -> evenDepth(n)
}
```

The example
[`mutual`](../../examples/mutual/main.subl) is checked this way. Reordering
parameters is allowed if the decreasing argument is still passed to the
corresponding parameter:

```subl
fun a(n: Nat, fuel: Nat): Nat =
    if (fuel == 0) n else b(fuel - 1, n)

fun b(fuel: Nat, n: Nat): Nat =
    if (fuel == 0) n else a(n, fuel - 1)
```

But a cycle with no decreasing edge fails:

```subl
fun f(n: Nat): Nat = if (n == 0) { 0 } else { g(n) }
fun g(n: Nat): Nat = if (n == 0) { 0 } else { f(n - 1) }
// E-NOT-TERMINATING: the f -> g edge does not decrease
```

Calls through function values are not treated as structural recursive calls;
higher-order recursion is outside the v1 termination fragment.

### Local functions

A block may declare local functions:

```subl
fun main(): IO[Null] = do {
    fun pin(n: Nat)<n > 0>: Nat<n ∈ pinned> {
        axiom n ∈ pinned
        n
    }

    var k = 2
    var v = pin(k)
    ∴ k ∈ pinned
    print(toStr(v))
}
```

Local functions:

- can capture outer bindings;
- can be passed as values;
- are visible throughout the enclosing block (hoisted), so they may be used
  before their declaration;
- support preconditions/postconditions;
- support mutual recursion with the same size-change rule as top-level
  functions.

## Generics

Type parameters precede the function name:

```subl
fun identity[T](x: T): T = x

fun pair[A, B](a: A, b: B): Pair[A, B] = Pair(a, b)
```

They are inferred from arguments and the expected return type:

```subl
print(identity("hi"))          // T = Str
var n: Nat = identity(3)       // T = Nat from expected type
```

Explicit instantiation is allowed:

```subl
print(toStr(identity[Nat](3)))
var f = identity[Nat]          // monomorphic function value
```

A non-generic function does not accept type arguments (`E-ARITY`). Too few or
too many type arguments produce `E-GENERIC-ARITY`.

### Constraints

```subl
trait Show { fun show(): Str }

fun render[T: Show](x: T): Str = x.show()
```

The constraint is discharged at the call site by finding a visible extension
that implements `Show` for the concrete type. If none is visible,
`E-TRAIT-NOT-SATISFIED`. Constraint dictionaries are forwarded through generic
calls:

```subl
fun twice[T: Show](x: T): Str = render(x)
```

Constraints may carry type arguments and be inferred:

```subl
trait Container[T] { fun get(): T }

fun pick[T, U: Container[T]](u: U): T = u.get()
```

A constrained generic function used as a value needs either explicit type
arguments or an expected function type:

```subl
var f = render[User]          // explicit
var g: (User) => Str = render // inferred from expected type
```

If neither is available, the checker reports `E-CANNOT-INFER`.

### Generic lambdas

Rank-1 generic lambdas are supported:

```subl
var id = { [T] (x: T) => x }
```

Explicit `forall`/`∀` **type** syntax, rank-N and impredicative instantiation
are rejected with `E-RANK-N-UNSUPPORTED`. Higher-kinded type constructors such
as `F[_]` are rejected with `E-HKT-UNSUPPORTED`. Prenex generics, monomorphic
instantiation `identity[Nat]` and the rank-1 generic lambda remain.

## Lambdas and function values

```subl
var inc: (Nat) => Nat = { x => x + 1 }
var add: (Nat, Nat) => Nat = { x, y => x + y }
var zero: () => Nat = { 7 }
var id = { [T] (x: T) => x }
```

- Parameter types may be omitted when an expected function type is available;
  otherwise annotate them or get `E-LAMBDA-PARAM-TYPE`.
- `{ expr }` is a zero-parameter lambda, except that when a unary function is
  expected, `$` is the implicit parameter:

  ```subl
  var double: (Nat) => Nat = { $ * 2 }
  ```

- `{ }` is a zero-parameter lambda returning `Null`. It can implement
  `IO[Null]` by pure wrapping.
- `{ x => }` is `E-LAMBDA-EMPTY-ARROW`.
- Duplicate lambda parameters are `E-DUPLICATE-BINDING`.

Function values are first-class. A named function can be used as a value:

```subl
fun inc(x: Nat): Nat = x + 1
var g = inc
print(toStr(g(2)))
```

Contracts travel with function values: aliases, struct fields, return values
and forwarded parameters. See
[contracts](contracts.md#contract-propagation).

## Extensions and methods

An extension function declares its receiver before the method name:

```subl
struct User(name: Str)

fun User.greeting(): Str = stdlib::strConcat("hi ", self.name)

fun main(): IO[Null] = print(User("ada").greeting())
```

Inside the body, `self` is the receiver. The receiver is also parameter `$1`
in a contract.

Generic extensions may repeat the receiver's parameters:

```subl
fun List[T].filter[T](keep: (T) => Bool): List[T] = ...
fun Box[A].map[A, B](f: (A) => B): Box[B] = ...
```

Extensions may be top-level or local to a block. Resolution order for an
unqualified call is:

1. local bindings, parameters and free functions;
2. extensions visible in the current scope;
3. outer scopes;
4. globals.

Exact matches win over implicit upcasts; an ambiguous match is
`E-AMBIGUOUS-EXTENSION`.

### `with`, `run`, `apply`

These bind a receiver to `self`:

```subl
var u = User("ada")

print(with(u) { self.name })     // body value
print(u.run { self.name })       // body value
print(u.apply { self.name })     // returns the receiver, not the body value
```

`run` and `apply` are postfix forms; `with` takes the receiver in parentheses.
`apply` is useful for a side-effect-free “configure and return” style, though
values are immutable, so it is mostly a readability tool.

## Traits and witnesses

A trait is a structural interface. It only declares member signatures:

```subl
trait Area { fun area(): Nat }
```

A type satisfies the trait when the current scope has an extension for every
member:

```subl
struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

struct Rect(w: Nat, h: Nat)
fun Rect.area(): Nat = self.w * self.h

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

Upcasting to `Area` stores a witness dictionary:

```subl
var shape: Area = Rect(2, 5)
print(toStr(shape.area()))
```

Important properties:

- There is no `impl` block and no global instance table.
- Satisfaction is lexical: the extensions visible at the upcast/constraint
  site determine the witness.
- Trait values can be tested with `is Trait`; `when` can dispatch on trait
  unions such as `Show | Eq`.
- Trait inheritance forwards dictionaries:
  `trait NatEcho: Echo[Nat]`.
- Trait members may have pre/postconditions; dictionary calls verify
  preconditions and inject postconditions.
- A witness whose extension contracts are incompatible with the member
  contracts is rejected with `E-WITNESS-CONTRACT`.

Default behavior is written as an extension on the trait type:

```subl
fun Show.showTwice(): Str =
    stdlib::strConcat(self.show(), self.show())
```

`self.show()` dispatches through the witness. See
[`traits`](../../examples/traits/main.subl) for a runnable example.

## `main`

The entry point is:

```subl
fun main(): IO[Null] = ...
```

or, with a block:

```subl
fun main(): IO[Null] {
    print("hello")
}
```

`main` returns an IO action; the host awaits it. A `.subs` script does not need
an explicit `main`; top-level statements are wrapped automatically. See
[IO](io.md) and [modules](modules.md#script-mode-subs).