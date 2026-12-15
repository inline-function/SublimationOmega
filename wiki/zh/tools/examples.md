# 示例导览

[English](../../en/tools/examples.md) · [快速入门](../getting-started.md)

仓库里最诚实的「示例程序」是 conformance 用例：
`tests/conformance/cases/<名字>/` 里各放着一个小程序（`main.subl`），
有时还有 `.settings` mount 和 stdin 文件，结果在
`expect/stdout.txt`（精确输出）和 `expect/diagnostics.txt`
（期望错误码；空表示「必须编译通过」）里。下面每个用例都能手动跑：

```sh
cargo run -p subl-frontend -- emit tests/conformance/cases/hello -o /tmp/hello.sir
cargo run -p subl-backend-js -- build /tmp/hello.sir -o /tmp/hello-out
node /tmp/hello-out/main.mjs     # hello
```

## 从这里开始（基础）

| 用例 | 展示什么 | 输出 |
|---|---|---|
| `hello` | 入口、`print` | `hello` |
| `params` | 普通函数 + `toStr` | `5` |
| `fib` | 递归 | `55` |
| `fact` | if 表达式递归 | `120` |
| `range-basic` | `1..10` 包含两端范围、标准库 | `10 55 0 1 5 14 1`（每行一个） |
| `rat-ops` | `Rat` 算术与比较 | `2 1 3/4 3 3/2 gt eq` |
| `bool-surface` | `Bool = True \| False` 表面形式、`is True` | `true` |
| `field-access` | 结构体字段 | `小明` |

## 类型与函数

| 用例 | 展示什么 |
|---|---|
| `generic-identity` | `identity[T]` 推断 |
| `generic-struct` | `Box[T]`、显式 `Box[Nat]` 与推断 |
| `tuple-type-v1` | 元组类型、解构、元组 `is` 模式 |
| `var-destructure-v1` | `var (a, b) = p` |
| `shadowing-v1` | `var` 遮蔽；内层块作用域 |
| `numeric-is-narrowing` | `Rat` 上 `is Nat`/`is Int`；上下文敏感的 `/` |
| `lambda-syntax-v1` | 各种 lambda 写法 |
| `lambda-implicit-dollar` | `{ $ * 2 }` |
| `lambda-zero` | 零参 lambda `{ 1 }` |
| `apply-receiver` / `run-receiver` | 带 `self` 的接收者块 |
| `local-function-recursion` | `do` 里可递归的局部函数 |
| `if-is-v1` | `if` 中用 `is` 绑定构造子、元组、trait、类型 |

## 模式匹配与流式收窄

| 用例 | 展示什么 |
|---|---|
| `flow-narrowing` | `is Circle(r)` 收窄后的字段访问 |
| `bool-when-exhaustive` | 对 `Bool` 和 `x == 0` 的 `when` |
| `qualified-pattern` | 跨模块的 `a::User(n)` 模式 |

## Trait 与泛型

| 用例 | 展示什么 |
|---|---|
| `generic-show` | `[T: Show]` 约束 + 扩展方法 |
| `extension-top` | 普通扩展方法调用 |
| `extension-pre-post` | 扩展方法上的契约 |

## 契约与证明

| 用例 | 展示什么 |
|---|---|
| `precondition` | `<b ≠ 0>` 前置条件由 `axiom` 兑现 |
| `contract-param-refs` | `$1` 参数引用、伴生命题事实 |
| `refine-nat` | `Int<$ >= 0>` 用在期望 `Nat` 处 |
| `proof-basic` | `axiom p`、`axiom p → q`、`∴ q` |
| `prove-farkas` | 自相矛盾的算术假设 → `False` |
| `prove-induction` | `∀ n. (n:Nat) → …` 目标 + 平凡函数体 |
| `prove-quantifiers` | `∀`/`∃` 命题 |
| `assert-therefore` | `do` 里 `axiom` + `∴` |
| `natural-definition-eq` | `∴ inc(2) = 3`——定义也可当事实 |
| `defset-basic` | 带不透明成员谓词的 `defset` 集合定义 |

## IO

| 用例 | 展示什么 |
|---|---|
| `io-sequence` | `do` 里有序 `print` |
| `io-do-readline` | 提示 + `readLine()`（由 `stdin.txt` 喂输入） |
| `io-bind` | `<-` 绑定；写/读文件；`do {}` 抬升 |
| `io-parallel` | 文件上的 `par2Result`、`Ok`/`Err` 处理 |
| `io-result` | 返回 `Result` 的 IO |

## 模块与标准库

| 用例 | 展示什么 |
|---|---|
| `modules` | `mount tool`、限定名 `tool::six(2)` → `12` |
| `nested-modules` | `tool::deep::triple(3)`；函数当值 |
| `root-stdlib` | 项目本地 `stdlib/`（一个 `@root`）按名挂载 → `8` |
| `stdlib-collections` | `setAdd`/`setSize`、`mapPut`/`mapGet` |
| `stdlib-list-index-slice-sort` | 手工列表上的 `listGet`、`listSlice`、`listSort` |
| `match-container-length` | 关于自建列表类型的可证事实 |

## 故意弄坏（负例）

每个的 `expect/diagnostics.txt` 都非空：

| 用例 | 期望错误码 |
|---|---|
| `not-exhaustive` | `E-NOT-EXHAUSTIVE` |
| `proof-failing` | `E-CANNOT-PROVE` |
| `precondition-failing` | `E-CANNOT-PROVE` |
| `local-function-loop-fail` | `E-NOT-TERMINATING` |
| `unbound-name` | `E-UNBOUND-NAME` |
| `kernel-profile-strategy` | `E-STRATEGY-NOT-IN-PROFILE`（kernel 里用 `#auto`） |
| `root-untrusted` | `E-ROOT-NOT-TRUSTED` |
| `extension-ambiguous` | `E-AMBIGUOUS-EXTENSION` |

## 怎么用这份导览

1. 挑一个用例，读 `main.subl`（一般不到 30 行）。
2. 读 `expect/stdout.txt`——那是承诺；用上面的流水线跑出来核对。
3. 失败用例先读 `expect/diagnostics.txt`，再看[错误码](../guides/errors.md)
   里的修复办法。
4. 把形状抄进自己的项目——记得编译目录，别编译单文件。
