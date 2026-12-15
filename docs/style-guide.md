# Style Guide

> Status: normative (2026-12-15).
> Scope: every hand-written `.subl` file in this repository (`stdlib/`, `examples/`,
> `foundations/`, `tests/conformance/cases/`, inline test sources), plus `.settings`
> and `.subs` scripts.
> A machine formatter does not yet enforce these rules: the LSP formatter only trims
> trailing whitespace and normalizes the final newline. This document is therefore
> the single source of truth for layout; code review enforces it.

## 1. Guiding principles

1. **Readable on a phone.** Most development happens on a narrow screen: keep lines
   short (100 columns max) and one idea per line.
2. **Diff-friendly.** Prefer layouts where adding or removing an element touches one
   line: trailing commas, one element per line in multi-line lists.
3. **Consistent with the existing library.** The rules below codify how `stdlib/`
   is already written; new code should look like it was written by the same author.
4. **Prove the intent, not the layout.** Proof statements get one line each so a
   proof can be read top to bottom like a mathematical argument.

## 2. Files and encoding

- Encoding: UTF-8, no BOM. The language source may contain Unicode identifiers and
  operators (∀, ∃, ∧, ∨, →, ↔, ¬, ∴, ∵, ∈).
- Line endings: LF (`\n`). Every file ends with exactly one final newline.
- No trailing whitespace on any line (the LSP formatter trims it).
- File names: `lowercase-with-dashes.subl` for examples and tests;
  library module files use lowercase names (`list.subl`, `optional.subl`).
  The project configuration file is exactly `.settings`.
- The entry file of a project is `main.subl` by convention; library modules may be
  named after the data structure or topic they contain.
- Do not put tabs in source files; a tab is always an error in review.

## 3. Indentation and line width

- Indent with **4 spaces** per level.
- Maximum line width: **100 columns** (count columns, not bytes; CJK characters
  count double in comments).
- Continuation lines are indented one level (4 spaces) deeper than the line they
  continue.
- Nested blocks (`when` arm bodies, `if` branches, `do` blocks) add one level each.

```subl
// good: 4 spaces per level
fun classify(xs: List[Nat]): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> if (h == 0) {
        classify(t)
    } else {
        h + classify(t)
    }
}
```

## 4. Whitespace and punctuation

| Token | Before | After | Example |
|---|---|---|---|
| `,` | none | one space | `f(a, b)` |
| `:` (type annotation) | none | one space | `n: Nat` |
| `:` (return / contract) | none | one space | `fun f(): Nat` |
| `::` (module path) | none | none | `stdlib::List` |
| `->` (when arm) | one space | one space | `Nil -> 0` |
| `=>` (function type / lambda) | one space | one space | `(A) => B` |
| `=` (definition) | one space | one space | `fun f() = 0` |
| binary `+ - * / == != < <= > >= ∧ ∨ → ↔` | one space | one space | `a + b`, `p ∧ q` |
| unary `!` `-` | none | none | `!p`, `-x` |
| `(` `)` `[` `]` | none inside | none inside | `f(x)`, `List[Nat]` |
| `{` `}` | see §7 | see §7 | `{ 1 + 2 }` |
| `.` (field / method) | none | none | `xs.length()`, `p.x` |
| `$` / `$n` / `$0` | none | none | `$ = 0`, `$1 > 0` |
| `..` (range) | none | none | `1..10` |

- Keywords and `(`: no space for `when(xs)`, `is Cons(h, t)`, `do {`, `with(x)`,
  `apply {`, `run {`. Exception: `if (cond)` keeps exactly one space, matching
  control-flow convention.
- A single space separates a declaration keyword from its name:
  `fun f`, `struct Point`, `type List[T]`, `trait Show`, `axiom p`.
- Generic brackets: `List[Nat]`, never `List<Nat>` (angle brackets are reserved for
  propositions).

## 5. Line breaking

- Break a line when it would exceed 100 columns, at the outermost operator that
  still reads well.
- Binary expressions: break after the operator, indent one level.

```subl
fun total(xs: List[Nat]): Nat =
    listLength(xs) + listLength(xs)
        + listLength(xs)
```

- Long function signatures: keep `fun name(` on the first line, one parameter per
  line when the list does not fit, closing `)` with the return type on its own line.

```subl
fun build(
    name: Str,
    count: Nat,
    enabled: Bool,
): Config = Config(name, count, enabled)
```

- Chained calls: one call per line, `.` at the start of the continuation line.

```subl
var result = items
    .filter { $ > 0 }
    .map { $ * 2 }
```

## 6. Trailing commas

- **Multi-line** parameter lists, field lists, tuple elements, type arguments and
  call arguments end with a trailing comma on the last element.
- **Single-line** lists never have a trailing comma.
- Rationale: adding an element touches one line, and the diff stays clean.

```subl
// good (multi-line: trailing comma)
fun f(
    a: Nat,
    b: Str,
): Nat = a

// good (single-line: no trailing comma)
fun g(a: Nat, b: Str): Nat = a

// bad (multi-line without the trailing comma)
fun h(
    a: Nat,
    b: Str
): Nat = a
```

## 7. Braces and blocks

- Opening brace stays on the same line as the header: `when(xs) {`,
  `if (cond) {`, `fun f() {`, `trait Show {`.
- Closing brace goes on its own line, aligned with the header.
- Single-expression bodies on the same line use `= { expr }` exactly as written;
  a block body is a `{ ... }` after the header.
- Never put a bare newline immediately after `->` or after `if (cond)`: give the
  expression on the same line, or open a block with `{`.
- `:>` arms are deprecated for new code; prefer inline expressions in `when` arms
  or a block function body.

```subl
fun sign(n: Int): Str = if (n < 0) {
    "negative"
} else if (n == 0) {
    "zero"
} else {
    "positive"
}
```

## 8. Blank lines and declaration order

- One blank line between top-level declarations.
- Consecutive short declarations of the same kind (e.g. a group of `@root fun`s)
  may be packed without blank lines.
- Inside a struct/union member group, group related members and separate groups
  with one blank line.
- Inside a function, separate logical sections (setup, main computation, IO) with
  one blank line.
- Declaration order in a file: imports/mounts (`.settings`), then types
  (`struct`, `type`, `trait`), then `@root`/`@opaque` declarations, then functions,
  then `@theorem`s and axioms used by them, then `main`.
- No more than one consecutive blank line anywhere.

## 9. Naming

| Entity | Convention | Example |
|---|---|---|
| struct / union / trait | PascalCase | `Point`, `List`, `Show` |
| union constructor | PascalCase | `Cons`, `Some`, `Left` |
| function / variable / parameter / field | camelCase | `listLength`, `xs`, `head` |
| type parameter | single uppercase letter | `T`, `U`, `A`, `B` |
| module / directory | lowercase, dashes allowed | `stdlib`, `large-interpreter` |
| theorem / proof function | camelCase, descriptive law name | `listAppendLength`, `addComm` |
| proposition alias (`def`) | camelCase | `isPositive` |
| `$`-indexed parameters | `$1`, `$2`, … (no space) | `$2 > 0` |

- Names are English words; no abbreviations shorter than three letters except
  well-known ones (`xs`, `ys`, `n`, `m`, `k`, `f`).
- Booleans read as predicates (`isEven`, `hasNext`); lists end in `s`
  (`items`) or are named by content (`queue`, `stack`).
- Do not shadow a parameter with a different-typed variable of the same name.

## 10. Comments and documentation

Three comment forms:

```subl
// single-line comment

/* multi-line comment
   second line */

/** Documentation comment: rendered for the declaration below. */
```

- `//` is the default for inline notes, and for the file header.
- `/* ... */` for multi-line explanations; never nest block comments
  (the language does not support nesting).
- `/** ... */` is a documentation comment and is placed **directly above** the
  declaration it documents.
- Keep comments on their own line above the code they explain; a short trailing
  `// note` is acceptable when it fits within the line width.
- `TODO` markers must name an owner or a reason:
  `// TODO(alice): replace the axiom with a real proof` or
  `// TODO: blocked on prover limitation (see issue #123)`.
- Do not comment out code; delete it (git remembers).
- File headers: a short `//` block naming the module and its purpose.

## 11. Proof-code style

- One proof statement per line, read top to bottom like a mathematical argument.
- Premises of `∵` are indented one level, each on its own line; the formula after
  `∵` stays on the `∵` line and the conclusion after `∴` on the `∴` line.

```subl
fun main(): IO[Null] = do {
    axiom p
    axiom p → q
    ∵ p → q,
      p
    ∴ q
    print("ok")
}
```

- Strategy statements `#name[prop]` occupy one line.
- `if[P] { ... } else { ... }` and `when[P] { ... }` follow the normal `if`/`when`
  block layout.
- `@theorem` declarations are laid out like normal `fun`s, with their induction
  formulas as ordinary (possibly broken) proposition lines.
- Witness statements `∃ x = t . P` stay on one line unless over the width limit;
  then the `.` conclusion breaks to the next line indented 4.
- Do not mix layout and proof: a `:>` arm holding only proof statements plus a
  final expression is formatted like a block.

## 12. Project files

`.settings`:

```text
// one directive per line, lowercase keyword + space + value
mount stdlib ../../stdlib
profile kernel
budget 300000
steps 4000000
```

- One directive per line; keyword lowercase; exactly one space before the value.
- Blank lines and `//` comments are allowed and encouraged to group directives.
- Relative mount paths are resolved against the project root.

`.subs` scripts: top-level statements are written like a `do` block body,
one statement per line, ending with the final expression. Declarations come
first, statements after.

## 13. Before / after example

Before (bad):

```subl
struct Point(x:Nat,y: Nat)
fun add( a:Nat,b:Nat ):Nat=a+b
fun main():IO[Null]=do{
  print(toStr(add(1,2)))
}
```

After (good):

```subl
struct Point(x: Nat, y: Nat)

fun add(a: Nat, b: Nat): Nat = a + b

fun main(): IO[Null] = do {
    print(toStr(add(1, 2)))
}
```

Changes: space after `:`, no space inside `( )`, space around `=`, return type after
`):`, no space between keyword and `(` for `do {`, 4-space indentation, blank line
between declarations, and no space between `IO[Null]` and `=` other than the single
required one.

## 14. Checklist for review

- [ ] 4-space indentation, no tabs.
- [ ] No line longer than 100 columns.
- [ ] Comma followed by one space; colon followed by one space; `::` tight.
- [ ] Binary operators surrounded by spaces; unary operators tight.
- [ ] Multi-line lists end with a trailing comma.
- [ ] One blank line between declarations; at most one consecutive blank line.
- [ ] Braces on the header line; closing brace aligned.
- [ ] Names follow the table in §9.
- [ ] Comments use `//`, `/* */`, `/** */` correctly; TODOs carry an owner or reason.
- [ ] Proof statements one per line; `∵` premises indented.
- [ ] File ends with exactly one newline and no trailing whitespace.
