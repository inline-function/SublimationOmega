# 示例

[返回中文 Wiki](../README.md) | [English](../../en/tools/examples.md)

> 本页命令实际执行过；`./scripts/run-examples.ps1` 在验证时报告所有发现的示例 PASS。

## 目录约定

每个示例目录通常包含：

```text
example/
├─ main.subl
├─ expected.txt
└─ .settings      # 可选；通常用来 mount stdlib
```

单文件示例（如 `examples/hello.subl`）没有 `.settings`。

## 示例导览

| 示例 | 内容 |
|---|---|
| `examples/hello.subl` | 最小程序：打印 `hello` |
| `examples/calculator/` | ADT、递归求值、`Result`、`$n` 契约、调用点证明 |
| `examples/inventory/` | 记录、`List`、高阶函数、`Show` witness |
| `examples/sorting/` | 比较器作为值、排序/过滤/映射 |
| `examples/traits/` | trait 值、witness 派发、隐式上转 |
| `examples/mutual/` | 互递归与停机检查 |
| `examples/text-io/` | `IO`、`do`、`<-`、文件 |
| `examples/proofs/propositional/` | `∵ ∴`、合取消去、策略 |
| `examples/proofs/quantifiers/` | `∀` 实例化、`∃` 见证 |
| `examples/proofs/linear-arithmetic/` | `Int` / `Rat` 线性算术 |
| `examples/proofs/nat-induction/` | Nat 自动归纳 |
| `examples/proofs/adt-induction/` | `List` 结构归纳 |
| `examples/proofs/theorem-library/` | `@theorem` 注册与复用 |
| `examples/proofs/proof-if/` | 证明级 `if` |
| `examples/proofs/case-analysis/` | 证明级 `when` 分类讨论 |
| `examples/proofs/strategies/` | `#simp` / `#linarith` / `#auto` |
| `examples/proofs/context-filter/` | 分支上下文与过滤后件 |
| `examples/proofs/context-tour/` | 契约、上下文、伴生命题、分支、策略综合 |
| `examples/proofs/irrational-power/` | 存在无理数 x、y 使 x^y 为有理数 |
| `examples/large-interpreter/` | 多模块解释器（lexer / parser / eval / pretty） |

## 运行单个示例

单文件：

```powershell
cargo run -q -p subl-frontend -- emit examples/hello.subl -o hello.sir
cargo run -q -p subl-backend-js -- build hello.sir -o hello-dist
node hello-dist/main.mjs
```

项目目录：

```powershell
cargo run -q -p subl-frontend -- check examples/calculator
cargo run -q -p subl-frontend -- emit examples/calculator -o calc.sir
cargo run -q -p subl-backend-js -- build calc.sir -o calc-dist
node calc-dist/main.mjs
```

`calculator` 预期输出（见 `examples/calculator/expected.txt`）：

```text
13
error
5
```

## 运行全部

```powershell
./scripts/run-examples.ps1
```

脚本会在临时目录编译、构建并运行每个示例，对 `expected.txt` 做精确比较。验证时输出：

```text
PASS .\examples\calculator
PASS .\examples\inventory
PASS .\examples\large-interpreter
PASS .\examples\mutual
PASS .\examples\proofs\adt-induction
PASS .\examples\proofs\context-filter
PASS .\examples\proofs\context-tour
PASS .\examples\proofs\irrational-power
PASS .\examples\proofs\linear-arithmetic
PASS .\examples\proofs\nat-induction
PASS .\examples\sorting
PASS .\examples\text-io
PASS .\examples\traits
all examples passed
```

## 已验证

- 命令：`./scripts/run-examples.ps1`
- 结果：`all examples passed`
- 参考：[examples/README.md](../../../examples/README.md)
