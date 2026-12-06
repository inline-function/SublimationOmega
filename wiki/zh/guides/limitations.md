# 当前限制

[返回中文 Wiki](../README.md) | [English](../../en/guides/limitations.md)

> 本页只列**实测失败或行为不同**的写法。旧文档可能描述过它们；请以本页和编译器输出为准。

## 语法与表达式

| 写法 | 实测结果 | 替代写法 |
|---|---|---|
| `x = 2` 重新赋值 | `E-PARSE-EXPECTED-SEPARATOR` | 新建 `var`，或把变化写成递归 |
| `return x` | `E-PARSE-EXPECTED-EXPR` | 把 `x` 放在块的最后一行 |
| `-7` 一元负号 | `E-PARSE-EXPECTED-EXPR` | `0 - 7` |
| `a % b` | `E-PARSE-EXPECTED-RPAREN` | `a - (a / b) * b`（整除上下文） |
| `"hello $name"` 插值 | 不报错，但原样输出 `$name` | `stdlib::strConcat` / `strJoin` |
| `{ _ * 2 }` | `E-WILDCARD-MISUSE` 或 `E-PARSE-EXPECTED-RPAREN` | `{ x => x * 2 }` 或 `{ $ * 2 }` |
| `fun f(x: Nat = 1)` 默认参数 | `E-PARSE-EXPECTED-RPAREN` | 显式传参 |
| `f(name = "x")` 命名实参 | `E-PARSE-EXPECTED-RPAREN` | 按位置传参 |
| `while (...) { ... }` | `E-NAME-UNKNOWN`（把 `while` 当函数） | 递归，或标准库 `List` 函数 |
| `for (...) { ... }` | `E-PARSE-EXPECTED-RPAREN` | 递归，或 `listMap` / `listFold` |

## 类型系统

| 写法 | 实测结果 | 替代写法 |
|---|---|---|
| `forall [T] (T) => T` 作为值类型 | `E-RANK-N-UNSUPPORTED` | 用单态函数类型，或泛型函数 |
| `F[_]` / `F[A]` 高阶类型 | `E-HKT-UNSUPPORTED` | 为具体类型写函数 |
| `when(t) { (a, b) -> ... }` 元组模式 | `E-PARSE-EXPECTED-PATTERN` | `var (a, b) = t` 或 `if (t is (a: Nat, b: Nat))` |

## trait 与效果

| 写法 | 实测结果 | 替代写法 |
|---|---|---|
| `@impure` | `E-PARSE-EXPECTED-ROOT` | 用 `IO[T]` 表达副作用 |
| `show(u)` 自由调用扩展方法 | `E-NAME-UNKNOWN` | `u.show()` |
| `do { var a = print("x"); ... }` 保存 IO 动作 | 运行期 `TypeError: Cannot read properties of null` | 用 `var a <- action` 取结果，或直接写 `print("x")` |

## 停机检查

```subl
fun loop(n: Nat): Nat = loop(n)
```

```text
Error[E-NOT-TERMINATING]: 递归调用没有在结构上递减的实参：调用 `loop(n)`；...
```

递归必须在结构上递减，例如：

```subl
fun countdown(n: Nat): Nat = if (n == 0) 0 else countdown(n - 1)
```

## 不要依赖的行为

- 旧 `docs/` 里的示例、命令和“可变变量/默认参数/字符串插值”等描述不保证与当前编译器一致。
- 本 Wiki 未列出的特性，不等于一定支持；请先写一个最小探针，用 `check` / `emit` / `node` 验证。

## 已验证

- 探针：`target/wiki-verify/limits/assignment/`、`return/`、`unary-minus/`、`modulo/`、`underscore-lambda/`、`default-args/`、`while/`、`for/`、`rankn/`、`hkt/`、`tuple-pattern/`、`impure/`、`free-extension-call/`、`termination/`、`termination-ok/`、`target/wiki-verify/io-bind-value/`
- 命令示例：

```powershell
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/assignment
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/hkt
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/termination
```
