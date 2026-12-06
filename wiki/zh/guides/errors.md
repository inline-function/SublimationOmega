# 常见错误与诊断

[返回中文 Wiki](../README.md) | [English](../../en/guides/errors.md)

> 本页错误码和消息来自 `target/wiki-verify/errors/` 与 `target/wiki-verify/limits/` 的实际输出。

## 诊断长什么样

```text
Error[E-TYPE-MISMATCH]: 类型不匹配：实际 `Nat`，期望 `Str`
  --> main.subl:1:24
```

- `Error[...]` 是错误；`Warning[...]` 是警告。
- `-->` 后面是文件、行、列。
- `check` 成功时输出 `ok: <path>`。
- 有 `Error` 时命令以非 0 退出。

## 高频错误

| 错误码 | 典型消息 | 常见原因 | 修复 |
|---|---|---|---|
| `E-TYPE-MISMATCH` | `类型不匹配：实际 Nat，期望 Str` | `print(1)` 传了非字符串 | `print(toStr(1))` |
| `E-UNBOUND-NAME` | `未绑定名字 nope` | 变量/函数没定义 | 定义它，或检查拼写 |
| `E-NAME-UNKNOWN` | `未知函数 tool.deep.triple` | 模块没挂载，或路径写错 | 用项目目录编译，检查 `mount` |
| `E-ARITY` | `期望 2 个实参，实际 1 个` | 调用参数个数不对 | 补齐参数 |
| `E-UNKNOWN-FIELD` | `类型没有字段 z` | 字段名写错 | 改成结构体真实字段 |
| `E-NOT-EXHAUSTIVE` | `when 没有覆盖所有可能分支` | 联合类型漏了构造子 | 补分支或 `else` |
| `E-TRAIT-NOT-SATISFIED` | `当前作用域内类型不满足 trait Show` | 没实现 trait 方法 | 补扩展函数，或加约束 |
| `E-CANNOT-PROVE` | `无法证明函数的前件` | 调用点缺少前置事实 | 加 `axiom`、改调用、补证明 |
| `E-CANNOT-PROVE` | `无法证明 ∴ 后的结论` | 上下文推不出结论 | 补 `axiom`、拆步骤、用策略 |
| `E-STRATEGY-FAIL` | `策略 #simp 未能证明命题` | 策略证不了这个目标 | 换策略或补中间事实 |
| `E-NOT-TERMINATING` | `递归调用没有在结构上递减的实参` | 递归没有递减 | 让参数结构上变小 |
| `E-PARSE-*` | `语句之间需要换行或 ;` 等 | 语法不合法 | 看位置，补分隔符/括号 |

## 几个完整例子

### 类型不匹配

```subl
fun main(): IO[Null] = print(1)
```

```text
Error[E-TYPE-MISMATCH]: 类型不匹配：实际 `Nat`，期望 `Str`
  --> main.subl:1:24
```

### 未绑定名字

```subl
fun main(): IO[Null] = print(nope)
```

```text
Error[E-UNBOUND-NAME]: 未绑定名字 `nope`
  --> main.subl:1:30
```

### 不穷尽

```subl
struct A
struct B
type AB = A | B

fun f(x: AB): Nat = when(x) {
    A -> 1
}
```

```text
Error[E-NOT-EXHAUSTIVE]: `when` 没有覆盖所有可能分支
  --> main.subl:5:21
```

### 前置条件

```subl
fun positive(n: Nat)<n > 0>: Nat = n

fun main(): IO[Null] = print(toStr(positive(0)))
```

```text
Error[E-CANNOT-PROVE]: 无法证明函数的前件
  --> main.subl:3:36
```

### 证明失败

```subl
fun main(): IO[Null] {
    ∴ 1 = 2
    print("x")
}
```

```text
Error[E-CANNOT-PROVE]: 无法证明 `∴` 后的结论
  --> main.subl:2:5
```

### 策略失败

```subl
fun main(): IO[Null] {
    #simp[1 + 1 = 3]
    print("x")
}
```

```text
Error[E-STRATEGY-FAIL]: 策略 `#simp` 未能证明命题
  --> main.subl:2:5
```

### 非停机递归

```subl
fun loop(n: Nat): Nat = loop(n)
```

```text
Error[E-NOT-TERMINATING]: 递归调用没有在结构上递减的实参：调用 `loop(n)`；...
```

## 警告：`W-UNUSED-IO`

```subl
fun main(): IO[Null] {
    print("a")
    print("b")
}
```

输出只有 `b`，并警告：

```text
Warning[W-UNUSED-IO]: 该 `IO` 动作没有连接到块的结果，不会被执行；如需顺序执行请使用 `do { ... }`
```

修复：改成 `fun main(): IO[Null] = do { ... }`。

## 已验证

- 探针：`target/wiki-verify/errors/`、`target/wiki-verify/limits/`
- 命令：

```powershell
cargo run -q -p subl-frontend -- check target/wiki-verify/errors/type-mismatch
cargo run -q -p subl-frontend -- check target/wiki-verify/limits/termination
```

把路径换成对应子目录即可复现。
