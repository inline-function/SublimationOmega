[中文](../zh/io.md) | English

# IO and effects

Sublimation Omega is pure: functions return values, and effects are described
by `IO[T]` values. An `IO[T]` is an action that, when run, produces a `T` or
fails. The host runs the action returned by `main`.

## The `IO` type

```subl
IO[Null]
IO[Str]
IO[Result[Str, Str]]
```

`IO[T]` is covariant. The host runtime represents an IO action as an async
thunk (`{ run: async () => value }`). The language itself has no `async`
keyword; asynchrony is an execution detail of the runtime.

The entry point is:

```subl
fun main(): IO[Null] = print("hello")
```

The host awaits `main`'s action. A program with no `main` and no script wrapper
has no entry point.

## `print` and `toStr`

These are compiler builtins, not `stdlib` functions:

```subl
print: (Str) => IO[Null]
toStr: (Any) => Str
```

`print` writes a line to stdout. `toStr` converts any value to a string; for
`Rat` it prints `3/2` for non-integral values and `2` for integral values.

```subl
print(toStr(1 + 2))
```

## `do` and sequencing

`do { ... }` is the explicit IO sequencing scope. Bare IO expressions before
the final expression are run in order:

```subl
fun main(): IO[Null] = do {
    print("first")
    print("second")
}
```

Without `do`, an ordinary block does **not** run bare IO statements before the
last expression. They are discarded and the checker emits `W-UNUSED-IO`:

```subl
fun main(): IO[Null] {
    print("not run")   // W-UNUSED-IO
    print("run")       // block value, executed by the host
}
```

Rules:

- The value of a `do` block is its final expression, which must be an `IO`.
- Nested blocks inside a `do` inherit its sequencing behaviour, including
  `if`/`when` branches.
- An ordinary block outside `do` returns its final expression; earlier bare IO
  expressions are not executed.
- `do` can appear wherever an expression is expected, as long as the expected
  type is an IO action.

## Binding with `<-`

`var x <- action` runs an IO action and binds its result inline:

```subl
fun main(): IO[Null] = do {
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

- The right-hand side must have type `IO[T]`; otherwise `E-IO-EXPECTED`.
- `x` has type `T`.
- The binding sequences the action before the rest of the block.
- Destructuring in `<-` is not supported; `E-DESTRUCTURE-BIND` is reported.

The canonical file example is
[`examples/text-io/main.subl`](../../examples/text-io/main.subl):

```subl
fun main(): IO[Null] = do {
    stdlib::writeFile("note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

## Pure and empty actions

A zero-argument lambda can be used as an `IO[A]` by pure wrapping:

```subl
fun main(): IO[Null] = {}

fun answer(): IO[Nat] = { 42 }
```

`{}` has type `Null`; the checker inserts `IO.pure`. The same applies to
`() => A` when `IO[A]` is expected.

Explicit constructors are available as roots:

```subl
stdlib::ioPure(42)        // IO[Nat]
stdlib::ioOk(42)          // IO[Result[Nat, Str]]
stdlib::ioFail("boom")    // IO[Null]
stdlib::ioResultFail("x") // IO[Result[Null, Str]]
```

## Roots

Host primitives are declared in `stdlib/core.subl` with `@root` and implemented
by the JavaScript backend. They are trusted: user code cannot declare
`@root` (`E-ROOT-NOT-TRUSTED`).

Basic roots:

| Root | Type |
|---|---|
| `strConcat` | `(Str, Str) => Str` |
| `strLength` | `(Str) => Nat` |
| `strUpper` | `(Str) => Str` |
| `readLine` | `() => IO[Str]` |
| `readFile` | `(Str) => IO[Str]` |
| `writeFile` | `(Str, Str) => IO[Null]` |
| `readFileResult` | `(Str) => IO[Result[Str, Str]]` |
| `writeFileResult` | `(Str, Str) => IO[Result[Null, Str]]` |
| `now` | `() => IO[Int]` |
| `rand` | `() => IO[Rat]` |
| `absInt` | `(Int) => Nat` |
| `powNat`, `minNat`, `maxNat` | `(Nat, Nat) => Nat` |
| `hostDouble` | `(Nat) => Nat` |
| `jsonGet`, `jsonAt`, `jsonToStr` | string/JSON helpers |

Roots can be called by bare name or by qualified name:

```subl
fun main(): IO[Null] = do {
    var line <- readLine()
    var line2 <- stdlib::readLine()
    print(line)
    print(line2)
}
```

A root can be used as a function value. Generic roots are polymorphic and can
be explicitly instantiated:

```subl
var pureNat = stdlib::ioPure[Nat]
```

A `@root` declaration may carry a trait constraint; the call site checks it and
reports `E-TRAIT-NOT-SATISFIED` when it is not met. Native primitives do not
need dictionary arguments.

Paths passed to `readFile`/`writeFile` are host paths resolved relative to the
process working directory.

## Errors as values

There is no `panic`. Recoverable failures use `Result[T, E]`:

```subl
fun main(): IO[Null] = do {
    var r <- stdlib::readFileResult("missing.txt")
    print(when(r) {
        is stdlib::Ok(text) -> text
        is stdlib::Err(message) -> message
    })
}
```

The error channel is a `Str` for the standard roots. `Result` is a normal
library type; see [stdlib](stdlib.md#result).

## Concurrency

The runtime provides combinators for IO actions:

| Root | Behaviour |
|---|---|
| `par2Plain[A, B](IO[A], IO[B])` | Run two plain actions in parallel; `Result[Pair[A, B], Str]` |
| `par2[A, B](IO[Result[A, Str]], IO[Result[B, Str]])` | Run two fallible actions in parallel and aggregate |
| `par2Result(IO[Result[Str, Str]], IO[Result[Str, Str]])` | String-specialized parallel result |
| `parAll[A](List[IO[Result[A, Str]]])` | Run a list of fallible actions; `Result[List[A], Str]` |
| `parMap[A, B](List[A], (A) => IO[Result[B, Str]])` | Run a fallible action for each element; `Result[List[B], Str]` |
| `race2[A](IO[A], IO[B])` | First success wins, cancel the other |
| `raceAll[A](List[IO[A]])` | First success wins, cancel the rest |
| `ioScope[A](IO[A])` | Hierarchical cancellation scope for child actions |
| `ioFinally[A](IO[A], IO[Null])` | Run cleanup whether the action succeeds or fails |
| `ioTimeout[A](Nat, IO[A])` | Timeout; `Err("timeout")` |
| `ioCancelAfter[A](Nat, IO[A])` | Cancel after a delay |
| `ioDelay[A](Nat, A)` | Delay then produce a value |

Cancellation propagates through `bind`, `then`, `map`, `par2`, `parAll` and
`parMap`. A cancellation is not an exception in the language; it is handled by
the runtime and surfaces through the relevant result or scope.

## Streams, TCP and TLS

Streams are handles declared in `stdlib/core.subl`:

```subl
struct Stream(handle: Nat)
struct Chunk(data: Str, eof: Bool)
struct Server(handle: Nat)
```

| Root | Purpose |
|---|---|
| `openRead`, `openWrite` | File streams |
| `openStdin` | Standard input stream |
| `readChunk(stream, maxBytes)` | `IO[Result[Chunk, Str]]` |
| `writeChunk(stream, text)` | `IO[Result[Null, Str]]` |
| `closeStream(stream)` | `IO[Null]` |
| `withStream(stream, body)` | Run a body and close the stream on success, failure or cancellation |
| `openTcp(host, port)` | TCP client |
| `openTcpTimeout(host, port, ms)` | TCP client with timeout |
| `openTls(host, port, ca)` | TLS client with optional CA validation |
| `openTlsTimeout(host, port, ca, ms)` | TLS client with timeout |
| `listenTcp(host, port)` | TCP server |
| `listenTls(host, port, cert, key)` | TLS server (PEM certificate and key) |
| `acceptTcp(server)` | Accept one connection |
| `acceptTcpTimeout(server, ms)` | Accept with timeout |
| `acceptTcpMany(server, count)` | Accept a bounded number of connections |
| `localPort(server)` | Query the bound port |
| `closeServer(server)` | Close the server |

Directory examples in `tests/conformance/cases/` cover plain streams, stdin,
TCP echo, multiple clients, TLS verification and timeouts:
`io-stream`, `io-stdin-stream`, `io-tcp-echo`, `io-tcp-multi`, `io-tls-echo`,
`io-tls-verify`, `io-net-timeout`.

## Practical IO advice

- Put multi-step effects in `do { ... }`; use `<-` when you need a result.
- Remember that `print` returns `IO[Null]`; a bare `print` in an ordinary block
  before the last expression is discarded.
- Prefer `readFileResult`/`writeFileResult` when a failure should be handled.
- Use `withStream` instead of manual `closeStream` when possible.
- Use `ioScope` / `ioFinally` for structured cleanup rather than ad-hoc
  cancellation.
- `main` must return `IO[Null]`; a script `.subs` gets the wrapper
  automatically.