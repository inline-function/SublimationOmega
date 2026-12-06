# Omega Mini Language

A multi-module interpreter written in Sublimation Omega. It is the large
example that exercises the compiler end to end: lexer, recursive-descent
parser, precedence-aware pretty printer, evaluator, generic containers,
traits, contracts and proofs.

## Run

```powershell
cargo run -p subl-frontend -- check examples/large-interpreter
cargo run -p subl-frontend -- emit examples/large-interpreter -o demo.sir
cargo run -p subl-backend-js -- build demo.sir -o dist
node dist/main.mjs
```

`scripts/run-examples.ps1` runs this project automatically and compares the
output with [`expected.txt`](expected.txt).

## Modules

| Module | Responsibility |
|---|---|
| `syntax` | token unions, expression AST, names and precedence |
| `lexer` | character scanner over a JSON-encoded source string |
| `parser` | recursive descent with precedence climbing and `Result` errors |
| `eval` | `Int` evaluator, environment, builtins, `Result` propagation |
| `pretty` | precedence-aware deterministic renderer |
| `data` | generic `Stack[T]`, `Queue[T]`, nat-list utilities, `Render` trait |
| `laws` | postconditions, a `#ring` proof, a precondition, a list contract |
| `main` | program suite, stack/queue/nat-list demos, proof outputs |

The dependency direction is acyclic:

```text
syntax -> lexer -> parser -> pretty -> main
                    \-> eval  /
data ----------------------/
laws ----------------------/
```

## Supported mini-language

```text
expr ::= number | true | false | ident
       | expr (+|-|*|/|==|!=|<|<=|>|>=|&&|||) expr
       | -expr | (expr)
       | if (expr) then expr else expr
       | let ident = expr in expr
       | ident ( expr, ... )
```

Builtins: `abs`, `min`, `max`, `pow`, `sign`, `mod`, `gcd`, `clamp`,
`between`, `even`, `odd`.

## Feature coverage

- multi-module project via `.settings` and root sub-directories
- recursive ADTs (`Expr`), generic structs (`Stack[T]`, `Queue[T]`), aliases
  (`Env`, parser result aliases)
- `when`/`is` patterns, nested patterns, guards, tuple/struct destructuring
- trait declaration plus extension methods and witness upcasting (`Render`)
- stdlib `List`, `Map`, `Option`, `Result`, `Pair`, `strConcat`, `strJoin`
- preconditions (`safeDiv`), postconditions (`$`), `#ring`, list-length
  contracts
- structural recursion and fuel-based termination for lexer/parser/evaluator
- `IO`, `do`, `print`

## Design notes

- **Source strings are JSON-encoded.** `subl-frontend` exposes no character
  primitive, so the lexer indexes a JSON string with the trusted
  `stdlib::jsonAt("…", i)` helper. The outer `\"` pairs in the driver are part
  of the string passed to the lexer.
- **Fuel-based termination.** Precedence levels and the evaluator pass a
  decreasing `Nat` fuel through every recursive edge; the termination checker
  accepts the resulting mutually recursive groups.
- **Errors are values.** Lexer/parser/evaluator failures travel through
  `Result[..., Str]`; the driver prints `parse error: …` and
  `error: …` lines.

## Compiler findings

This example originally overflowed the stack in two places:

1. JavaScript emission of a long `do` block (`Then` chain) and long `<-` bind
   chains.
2. Frontend lowering of a long `<-` bind chain.

The emitter now flattens `Then`/`Bind` chains iteratively, and both lowering
and emission run on a 64 MiB stack. The conformance cases
`deep-do-block` and `deep-bind-chain` are regression tests for this.

## Limitations

- No user-defined functions or closures inside the mini language (builtins
  only).
- No string literals or variable assignment (the language is immutable).
- The lexer is ASCII-oriented; Unicode identifiers are not supported.
- Proofs are limited to what the v1 prover can discharge.