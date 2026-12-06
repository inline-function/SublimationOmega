# 错误与限制

[English](../en/13-errors-and-limits.md) | 中文

这一页把常见报错、语言边界和排查顺序放在一起。遇到问题时先从这里找。

## 1. 诊断格式

```text
Error[E-CODE]: 消息
  --> path:line:col
  note: 补充信息
```

先看错误码，再看位置。错误码比消息稳定。

## 2. 常见错误速查

| 错误 | 典型原因 | 先试什么 |
|---|---|---|
| `E-NAME-UNKNOWN` | 名字不存在、模块没挂载、忘了 `::` | 检查拼写、`.settings`、模块限定 |
| `E-UNBOUND-NAME` | 变量不在作用域 | 检查绑定位置、解构是否成功 |
| `E-TYPE-MISMATCH` | 参数/返回值/分支类型不一致 | 打印中间类型，补最小标注 |
| `E-CANNOT-INFER` | 泛型没有信息 | 写类型实参或变量类型 |
| `E-NOT-EXHAUSTIVE` | `when` 少分支 | 补构造子或 `_`/`else` |
| `E-PATTERN-TYPE` | 构造子不属于被匹配联合 | 检查 union 成员 |
| `E-PATTERN-ARITY` | 构造子字段数不对 | 对照 `struct` 声明 |
| `E-DESTRUCTURE-TYPE` | 解构组件写了类型 | 去掉组件类型，或改用 `is (a: T, b: U)` |
| `E-QUALIFIED-DOT` | 模块用了 `.` | 改成 `::` |
| `E-NOT-TERMINATING` | 递归没有递减 | 让参数结构变小，或加 fuel |
| `E-TRAIT-NOT-SATISFIED` | 类型没有实现 trait | 补扩展函数，检查约束 |
| `E-AMBIGUOUS-EXTENSION` | 多个同名扩展候选 | 显式写类型或限定调用 |
| `E-ROOT-NOT-TRUSTED` | 普通模块声明 `@root` | 只在受信 stdlib 里声明 |
| `E-CANNOT-PROVE` | 前件/后件/定理证不出来 | 补事实、拆引理、检查命题 |
| `E-STRATEGY-FAIL` | 显式策略失败 | 换策略或改写目标 |
| `E-IO-EXPECTED` | 需要 IO 的位置给了纯值 | 用 `do` 或 `ioPure` |
| `W-UNUSED-IO` | 裸 IO 没连接 | 加 `do` 或用 `<-` |
| `W-ARROW-BLOCK` | `-> { ... }` 当块用 | 改成 `:>` |
| `E-PARSE-EXPECTED-EXPR` | `-7`、`->` 后换行等 | 改成 `0 - 7` 或 `:>` |
| `E-PARSE-EXPECTED-RPAREN` | `%` 等不支持的运算符 | 用标准库函数 |
| `E-HKT-UNSUPPORTED` | 写了 `F[_]` | 语言表面不支持高阶类型构造子 |
| `E-RANK-N-UNSUPPORTED` | 类型里写了 `forall` | 用普通泛型或值级证明 |

## 3. 语言边界

### 没有一元负号

```subl
-7          // 语法错误
0 - 7       // 可以
```

### 没有 `%`

```subl
7 % 2                    // 语法错误
stdlib::modNat(7, 2)     // 可以
```

### 没有循环和赋值

没有 `for`、`while`、`break`、`continue`，也没有 `x = x + 1`。

用递归和不变数据替代：

```subl
fun sumTo(n: Nat): Nat =
    if (n == 0) 0 else n + sumTo(n - 1)
```

### 没有 `import`

模块来自项目目录和 `.settings` 挂载。全部 `.subl` 文件会被收集，不需要导入声明。

### 没有重载、具名参数、默认参数

调用按位置匹配。字段和参数默认值没有实现。

### 解构组件的类型标注

只允许在元组 `is` 模式里写组件类型：

```subl
is (a: Nat, b: Str) -> ...
```

`var (a: Nat, b: Str) = ...` 和 lambda 解构里的组件类型会报 `E-DESTRUCTURE-TYPE`。

### 没有高阶类型和 rank-N

类型里的 `F[_]`、`forall [T] ...` 会被拒绝。

### 没有异常

普通函数没有 `throw`。可恢复错误用 `Result`，IO 里的错误用 `Result` 或根原语的约定表达。

### 没有惰性序列

`1..10` 是 `List[Nat]`，会立刻构造。没有 generator、stream 语法或惰性求值。

### `Nat` 不是运行时断言

`Nat` 是静态类型。`n - 1` 在 `n = 0` 时仍可能得到 `-1`。边界条件要自己保证，最好写进前件。

### `toStr` 不是 pretty-printer

```subl
print(toStr(stdlib::Cons(1, stdlib::Nil)))  // [object Object]
```

列表、struct、联合要自己写展示函数，或者实现 `Show` 后调用 `.show()`。

## 4. 标准库边界

- `range` / `1..10` 只接受 `Nat` 端点。
- 范围需要挂载 `stdlib`。
- `listGet`、`listHead`、`listLast` 返回 `Result`。
- 泛型 Set/Map 需要显式相等函数。
- `modNat(a, 0)` 返回 `a`，不是错误。
- 标准库容器的某些后件由 `axiom` 支撑，不是完整形式化证明。

## 5. 证明器边界

证明器是健全但不完备的：

- 线性算术、命题逻辑、Nat 归纳、部分结构归纳通常可以。
- 非线性算术、复杂存在量词、需要自定义不变式的算法经常不行。
- `axiom` 可以引入假设，但它不是证明。

证不出来时的顺序：

1. 把目标拆小。
2. 补中间 `∴`。
3. 换更合适的策略。
4. 检查量词域是否写对。
5. 最后才考虑 `axiom`，并明确它是假设。

## 6. 排查清单

### 名字相关

- 拼写对吗？
- 是不是 `stdlib::` 而不是 `stdlib.`？
- `.settings` 挂载了吗？
- 编译的是目录还是单文件？
- 类型名是否在另一个模块，需要 `mod::Type`？

### 类型相关

- 返回类型写了吗？
- 泛型参数有信息吗？
- 空容器写类型了吗？
- 分支类型一致吗？
- 是否需要显式类型实参？

### 模式相关

- `when` 覆盖所有构造子了吗？
- 构造子字段数量对吗？
- 守卫是否让覆盖不完整？
- 是不是把 `-> { ... }` 当块用了？

### 契约相关

- 前件写对了吗？
- 调用点能证明前件吗？
- 后件真的由函数体保证吗？
- `$n` 编号对吗？
- 扩展函数的 `self` 是 `$1`，是否算错位置？

### 递归相关

- 递归参数是否结构变小？
- 互递归的每条边都递减吗？
- 是否需要 fuel？
- 是否在递归前做了不必要的包装，让递减关系丢失？

### IO 相关

- 是否用了 `do`？
- 裸 IO 是否被丢弃？
- `main` 是否是 `IO[Null]`？
- 文件错误是否用 `Result` 版本处理？

## 7. 最小复现

遇到奇怪问题时，做一个最小程序：

```subl
fun main(): IO[Null] = print("ok")
```

然后一次加一个特性：

1. 加 `stdlib` 挂载。
2. 加一个函数。
3. 加一个类型。
4. 加契约。
5. 加证明。

哪一步开始报错，问题就在哪一步。

## 8. 最后的原则

- 让非法状态无法构造。
- 让契约表达真正的假设，而不是事后补 `axiom`。
- 让递归结构清晰。
- 让模块边界简单。
- 让错误值走 `Result`，不要依赖异常。

语言很小，但这些原则能覆盖大多数实际代码。