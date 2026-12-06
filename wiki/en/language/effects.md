# IO and `do`

[Back to English Wiki](../README.md) | [中文](../../zh/language/effects.md)

> The code on this page was run from `target/wiki-verify/io/` (with the standard library mounted).

## IO is a type

```subl
fun main(): IO[Null] = print("hello")
```

- `print(s)` has type `IO[Null]`.
- `readFile(path)` has type `IO[Str]`.
- `IO[T]` is an action that produces a `T` when run; the action itself is a value.

`toStr`, `strConcat`, `strUpper`, etc. are pure functions, not `IO`.

## `do` sequences actions

```subl
fun main(): IO[Null] = do {
    print("a")
    print("b")
}
```

Output:

```text
a
b
```

Without `do`:

```subl
fun main(): IO[Null] {
    print("a")
    print("b")
}
```

only the last `IO` runs, output is just `b`, and the compiler emits `W-UNUSED-IO`.

## `<-` binds the result of an IO action

```subl
fun main(): IO[Null] = do {
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

- `var x <- action`: run `action` and bind its result to `x`.

To use the result of an IO action, use `<-`.

## Files and standard input

Mount the standard library first:

```text
mount stdlib ../../../stdlib
```

```subl
fun main(): IO[Null] = do {
    print("start")
    stdlib::writeFile("wiki-io-note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("wiki-io-note.txt")
    print(text)
    var name <- stdlib::readLine()
    print(stdlib::strConcat("hi, ", name))
    print("done")
}
```

Run:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/io -o io.sir
cargo run -q -p subl-backend-js -- build io.sir -o io-dist
"Omega" | node io-dist/main.mjs
```

Expected output:

```text
start
HELLO OMEGA
hi, Omega
done
```

File paths are relative to the working directory of `node`.

## There is no `@impure`

`@` accepts only `@root` and `@theorem`. Do not write `@impure`; effects are expressed by the `IO[T]` type.

## Complete example

```subl
// IO actions are values; `do { ... }` sequences them.
fun main(): IO[Null] = do {
    print("start")
    stdlib::writeFile("wiki-io-note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("wiki-io-note.txt")
    print(text)
    var name <- stdlib::readLine()
    print(stdlib::strConcat("hi, ", name))
    print("done")
}
```

`.settings`:

```text
mount stdlib ../../../stdlib
```

Expected output:

```text
start
HELLO OMEGA
hi, Omega
done
```

## Verified

- Probe: `target/wiki-verify/io/` (with `.settings`)
- Commands:

```powershell
cargo run -q -p subl-frontend -- emit target/wiki-verify/io -o target/wiki-verify/io-run/io.sir
cargo run -q -p subl-backend-js -- build target/wiki-verify/io-run/io.sir -o target/wiki-verify/io-run/dist
cmd /c "echo Omega|node target/wiki-verify/io-run/dist/main.mjs"
```
