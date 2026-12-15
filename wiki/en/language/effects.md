# Effects & IO

[中文版](../../zh/language/effects.md) · [Basics](basics.md)

## The big idea: descriptions, not actions

Pure functions just compute values. Side effects (printing, reading a
file, waiting on a network) are wrapped in `IO[T]`: a *description* of an
action that will produce a `T` when run. Building an `IO[T]` has no
effect; running it does.

```subl
fun greetE(): IO[Str] = stdlib::readLine()
```

Nothing is read until something runs the action. Only two things run
actions for you:

1. `main` returning an `IO[Null]` as the program result, and
2. `<-` binding inside a `do` block (next section).

## `do` blocks and `<-`

Inside `do { ... }`, `var name <- action` runs `action` now and binds
its result to `name`. Bare `print(...)` lines run in order too:

```subl
fun main(): IO[Null] = do {
    print("name?")
    var name <- stdlib::readLine()
    print(stdlib::strConcat("hi ", name))
}
```

With input `Ada` on stdin:

```text
name?
hi Ada
```

`do { expr }` can also lift a pure expression into an IO context:
`var n <- do { 40 + 2 }` binds `42`.

Sequential `print` lines in a `do` block run top-to-bottom.

## Result-based IO

Host failures (missing file, network error) come back as values, not
exceptions: `Result[T, Str]` — `Ok(value)` or `Err(message)`.

```subl
fun main(): IO[Null] = do {
    var w <- stdlib::writeFileResult("note.txt", "saved")
    when(w) {
        is stdlib::Ok(_) -> print("wrote")
        is stdlib::Err(e) -> print(e)
    }
    var r <- stdlib::readFileResult("note.txt")
    when(r) {
        is stdlib::Ok(t) -> print(t)
        is stdlib::Err(e) -> print(e)
    }
    var p <- stdlib::ioPure(40 + 2)
    print(toStr(p))
}
```

```text
wrote
saved
42
```

## IO combinators in the standard library

The `@root` primitives in `stdlib/core.subl` (mounted as `stdlib::`)
include:

- Pure embedding: `ioPure`, `ioOk`, `ioFail`, `ioResultFail`
- Files & text: `readLine`, `readFile`, `writeFile`,
  `readFileResult`, `writeFileResult`
- Parallelism: `par2`, `par2Plain`, `par2Result`, `parAll`, `parMap`
  (run actions concurrently; results still come back as `Result`)
- Time & control: `ioDelay(ms, value)`, `ioTimeout`, `ioCancelAfter`,
  `race2`, `raceAll`, `ioScope`, `ioFinally`
- Clock/randomness: `now(): IO[Int]`, `rand(): IO[Rat]`
- Streams & servers: `openRead`, `openWrite`, `openStdin`,
  `openTcp`/`openTls`, `listenTcp`/`listenTls`, `acceptTcp`,
  `readChunk`, `writeChunk`, `closeStream`, `withStream`

Example — read two files in parallel:

```subl
var both <- stdlib::par2Result(
    stdlib::readFileResult("a.txt"),
    stdlib::readFileResult("b.txt")
)
when(both) {
    is stdlib::Ok(pair) -> print(pair.first)
    is stdlib::Err(e) -> print(e)
}
```

## Loops: `repeatIO`, `forever`, `whileIO`

Pure functions must terminate, so unbounded loops live in IO and carry
the `@diverges` marker (from `stdlib/io.subl`):

- `repeatIO(n, step)` — run `step` exactly `n` times (terminating).
- `forever(step)` — run forever. Marked `@diverges`.
- `whileIO(init, cond, step)` — while-loop over IO state. `@diverges`.

```subl
stdlib::forever(stdlib::writeFile("log.txt", "tick"))
```

Calling a `@diverges` function from a pure function is an error
(`E-DIVERGES-CALLED-FROM-PURE`) — divergence can never sneak into pure code.

## Pitfalls

- **Forgetting `<-`**: `var x = stdlib::readLine()` binds the *action*,
  not the line of text. You'd get `IO[Str]` where you wanted `Str` —
  a type mismatch points you at the fix.
- **Actions built but never run** do nothing. Only `<-` in `do` and
  `main`'s result execute.
- **IO contracts**: postconditions on `IO[...]`-returning functions are
  audited by `subl-frontend io-contracts` — see [CLI tools](../tools/cli.md).
- Errors are values: pattern-match `Result` instead of expecting throws.
