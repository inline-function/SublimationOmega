# 示例导览

[English](../en/12-examples.md) | 中文

仓库里的 `examples/` 是学习语法和验证编译器的最好材料。每个例子都有一个明确主题，不是随便堆功能。

运行带 `main.subl` 的全部项目：

```powershell
.\scripts\run-examples.ps1
```

它会编译、发射、运行，并和每个目录里的 `expected.txt` 比较。`hello.subl` 是单文件例子，手动编译即可。

## 1. `hello.subl`

最小完整管道：

```subl
fun main(): IO[Null] = print("hello")
```

输出：

```text
hello
```

学习点：`main`、`IO[Null]`、内建 `print`。

## 2. `calculator/`

用联合和递归写一个表达式求值器。核心类型：

```subl
struct Lit(value: Int)
struct Add(lhs: Expr, rhs: Expr)
struct Sub(lhs: Expr, rhs: Expr)
struct Mul(lhs: Expr, rhs: Expr)
struct Div(lhs: Expr, rhs: Expr)
type Expr = Lit | Add | Sub | Mul | Div
```

求值返回 `Result[Int, Str]`，除零是错误值，不是崩溃：

```subl
fun eval(e: Expr): stdlib::Result[Int, Str] = when(e) {
    is Lit(v) -> stdlib::Ok(v)
    is Add(a, b) -> ...
    is Div(a, b) -> ...
}
```

学习点：

- 联合 + 递归
- `Result` 传播
- `when` 穷尽性
- 前置条件 `<$2 != 0>`
- 多模块 `.settings`

输出：

```text
13
error
5
```

## 3. `inventory/`

一个不可变库存报表：

```subl
struct Item(sku: Str, price: Nat, qty: Nat)

fun Item.show(): Str = self.sku

fun itemTotal(it: Item): Nat = it.price * it.qty
```

主程序用 `listMap`、`listFilter`、`listSort`、`listFold` 和 `Show` witness。

学习点：

- struct 字段
- 高阶函数
- 列表 API
- trait 上转
- lambda 参数推断

输出：

```text
25
2
kiwi;apple;pear;
apple
```

## 4. `sorting/`

函数作为值：

```subl
var byAge = stdlib::listSort(people, { a, b => a.age < b.age })
```

学习点：

- 比较器作为参数
- `listSort`、`listFilter`、`listMap`
- `listFold` 拼接字符串

输出：

```text
alice,bob,carol
bob,carol
90
```

## 5. `traits/`

结构化接口：

```subl
trait Area { fun area(): Nat }

struct Circle(r: Nat)
fun Circle.area(): Nat = 3 * self.r * self.r

fun total(a: Area, b: Area): Nat = a.area() + b.area()
```

学习点：

- trait 声明
- 扩展函数实现
- 隐式上转
- witness 派发

输出：

```text
24
10
```

## 6. `text-io/`

效果是值：

```subl
fun main(): IO[Null] = do {
    stdlib::writeFile("note.txt", stdlib::strUpper("hello omega"))
    var text <- stdlib::readFile("note.txt")
    print(text)
}
```

学习点：

- `IO`
- `do`
- `<-`
- 文件读写

输出：

```text
HELLO OMEGA
```

## 7. `mutual/`

互递归和 size-change：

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

学习点：

- 递归联合
- 互递归
- 结构递减

输出：

```text
3
odd
even
```

## 8. `proofs/`

这一组是证明器能力的目录：

| 目录 | 主题 |
|---|---|
| `nat-induction` | Nat 归纳和线性算术 |
| `adt-induction` | 列表 append 长度的结构归纳 |
| `case-analysis` | `when [P]` 分情况 |
| `context-filter` | filter/lambda 伴生命题 |
| `irrational-power` | 非构造性存在证明 |
| `linear-arithmetic` | 整数/有理数线性算术 |
| `proof-if` | `if [P]` 分情况 |
| `propositional` | 命题逻辑链 |
| `quantifiers` | 全称/存在量词 |
| `strategies` | 显式策略 |
| `theorem-library` | `@theorem` 声明和使用 |

先从 `propositional` 和 `linear-arithmetic` 看，再看 `context-filter`。

## 9. `large-interpreter/`

这是仓库里最大的例子：用 Sublimation Omega 写一个小语言的解释器。

模块：

```text
syntax/     Token、Expr、Name、优先级
lexer/      字符扫描
parser/     递归下降 + 优先级
eval/       Int 求值、环境、内建函数
pretty/     按优先级打印
data/       Stack[T]、Queue[T]、NatList、Render trait
laws/       前后件、#ring、列表契约
main/       测试套件和演示
```

它演示：

- 多模块的目录组织（7 个目录模块 + 根模块）
- 递归 ADT 和泛型容器
- `Result` 传播
- trait 和 witness
- contract 与 `#ring`
- fuel-based 停机
- `do`/IO

输出分为：

```text
== programs ==
== errors ==
== tokens ==
== generic stack ==
== generic queue ==
== traits ==
== nat lists ==
== laws ==
```

学习建议：

1. 先看 `syntax/ast.subl`，理解被解释语言的 AST。
2. 再看 `lexer/` 和 `parser/`。
3. 看 `eval/` 如何用环境求值。
4. 最后看 `laws/`，把契约和实现对上。

## 10. 怎么用这些例子

不要一次读完。选一个主题：

- 学模式匹配：`calculator`
- 学列表：`inventory`、`sorting`
- 学 trait：`traits`
- 学 IO：`text-io`
- 学证明：`proofs/propositional` → `proofs/linear-arithmetic`
- 学项目组织：`large-interpreter`

改一改代码，重新跑：

```powershell
target/debug/subl-frontend.exe check examples/calculator
```

看看哪一步先报错。报错本身就是最好的教程。