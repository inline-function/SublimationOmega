# 错误码解释

[English](../../en/guides/errors.md) · [CLI 工具](../tools/cli.md)

诊断信息长这样：

```text
Error[E-NOT-EXHAUSTIVE]: `when` 没有覆盖所有可能分支
  --> main.subl:4:21
```

即：严重级别 + 方括号错误码 + 人读消息（当前编译器为中文）+
`文件:行:列`。这一页解释你最可能遇到的错误码，按「你当时在干什么」分组。
解析器家族（`E-PARSE-EXPECTED-*`、`E-PARSE-UNEXPECTED-TOP-LEVEL`、
`E-PARSE-EXTRA-PIPE`）后缀字面就是期望的 token：`EXPR`、`IDENT`、
`COLON`、`FATARROW`、`LPAREN`……

## 名字找不到

| 错误码 | 含义 | 修复 |
|---|---|---|
| `E-NAME-UNKNOWN` | 未知函数/类型（常见于 stdlib 没挂载、或 emit 了单个文件） | 编译项目目录；检查 `.settings` 的 mount |
| `E-UNBOUND-NAME` | 名字没有绑定（`missing`、`true`） | 拼写正确；`True`/`False` 首字母大写 |
| `E-UNKNOWN-FIELD` | 结构体没有这个字段 | 核对结构体字段名 |
| `E-UNKNOWN-METHOD` | 没有同名扩展方法 | 写好扩展，或检查接收者类型 |
| `E-TYPE-UNKNOWN` | 未知类型名 | 检查拼写/引入 |
| `E-TRAIT-UNKNOWN` | 未知 trait 名 | 定义/引入该 trait |

## 类型

| 错误码 | 含义 | 修复 |
|---|---|---|
| `E-TYPE-MISMATCH` | 类型对不上（实参、`if` 分支、运算符） | 看「实际 X，期望 Y」；加转换或改类型 |
| `E-CANNOT-INFER` | 泛型/类型推断失败 | 给变量、参数加注解，或显式写 `Box[Nat]` |
| `E-GENERIC-ARITY` | 类型实参个数不对 | 对照 `[T, U]` 声明 |
| `E-TUPLE-ARITY` | 元组模式元数不匹配 | 对齐元组大小 |
| `E-PATTERN-TYPE` / `E-PATTERN-ARITY` | 模式类型不对 / 字段数不对 | 核对联合成员的字段 |
| `E-NOT-EXHAUSTIVE` | `when` 少了分支 | 补缺失分支或 `_` |
| `E-UNION-MEMBER` | 值不是该联合的成员 | 检查 `type X = ...` 声明 |
| `E-ALIAS-CYCLE` | 类型别名循环 | 打断循环 |
| `E-DESTRUCTURE-TYPE` / `E-DESTRUCTURE-ARITY` / `E-DESTRUCTURE-BIND` | 解构问题（解构里的显式类型、元数） | 去掉逐绑定人的类型注解；对齐形状 |
| `E-DUPLICATE-DEF` | 顶层定义同名重复 | 改名其一 |
| `E-DEF-NAME-CLASH` | `def` 名字和内置/已有定义冲突 | 改名 |
| `E-DEFSET-NO-MEMBERSHIP` | `defset` 没有成员谓词 | 给集合一个成员函数 |
| `E-KIND-MISMATCH` | 类型层面的误用 | 如对非泛型类型用类型实参 |

## Lambda 与函数

| 错误码 | 含义 | 修复 |
|---|---|---|
| `E-LAMBDA-PARAM-TYPE` | lambda 参数类型推不出 | 注解 `{ x: Nat => ... }` 或给集合加类型 |
| `E-LAMBDA-EMPTY-ARROW` | `{ => 函数体 }` | 给参数起名，或只写 `{ 函数体 }` |
| `E-DUPLICATE-BINDING` | lambda 参数重名 | 改名 |
| `E-DUPLICATE-PATTERN-BINDING` | 同一模式里绑定两次 | 改名其一 |
| `E-ARITY` | 调用实参个数不对 | 核对签名 |
| `E-NOT-CALLABLE` | 调用了非函数 | 检查被调者的类型 |
| `E-IS-BINDINGS-OUTSIDE-IF` | `is` 绑定在 `if` 外使用 | 把逻辑搬进 `if` 分支 |
| `E-WILDCARD-MISUSE` | `_` 用在不该出现的地方 | 只在模式/丢弃位置用 |
| `E-QUALIFIED-DOT` | `stdlib.listLength` 用了点号 | 模块限定用 `::` |
| `E-AMBIGUOUS-EXTENSION` | 扩展定义重复 | 去掉其一 |
| `E-SELF-OUTSIDE-EXTENSION` | 扩展/接收者块外用 `self` | 在 `.apply`/`.run` 块或扩展里用 |

## Trait

| 错误码 | 含义 | 修复 |
|---|---|---|
| `E-TRAIT-NOT-SATISFIED` | 调用点不满足约束 | 用扩展实现成员；核对约束 |
| `E-TRAIT-MEMBER` | 扩展缺成员/形状不对 | 实现 trait 的所有成员 |
| `E-WITNESS-CONTRACT` | 扩展契约与 trait 成员契约不兼容 | 对齐前/后置条件 |

## 契约与证明

| 错误码 | 含义 | 修复 |
|---|---|---|
| `E-CANNOT-PROVE` | `∴`、前置或后置条件证不出 | 加事实（`axiom`）、加策略、或放弱目标——见[证明](../language/proofs.md) |
| `E-STRATEGY-FAIL` | 指定策略在本目标上失败 | 试 `#auto` 或别的策略 |
| `E-STRATEGY-UNKNOWN` | 未知 `#名字` | 用已注册的名字（共 16 个——见证明页） |
| `E-STRATEGY-NOT-IN-PROFILE` | 策略被当前 profile 禁用（kernel） | 把 `#auto`/`#blast` 换成具体策略 |
| `E-PARAM-REF-INDEX` | 用了 `$0` | 参数是 `$1..$n` |
| `E-PARAM-REF-ARITY` | 参数没那么多却用了 `$9` | 核对参数个数 |
| `E-PARAM-REF-OUTSIDE-CONTRACT` | lambda 体里用了 `$1` 等 | `$n` 只进契约 |
| `E-DOLLAR-OUTSIDE-POST` | `$` 不在后件/隐式 lambda 里 | 见[函数](../language/functions.md) |
| `E-QUANTIFIER-TYPE` / `E-QUANTIFIER-UNIQUE` | 量词命题不合法 | 给量词变量写类型；核对 ∃! 形状 |
| `E-OBTAIN-NOT-EXISTS` / `E-OBTAIN-UNPROVEN` / `E-OBTAIN-TARGET-WITNESS` / `E-OBTAIN-UNPROVEN-TARGET` | 存在消去问题 | 先证存在命题；对齐形状 |
| `E-THEOREM-NOT-FOUND` / `E-THEOREM-CONCLUSION` | 定理找不到/结论不匹配 | 核对 `@theorem` 名与 `Null<...>` 类型 |
| `E-IS-PROP-BINDING` | 证明代码里 `is` 绑定误用 | 看 `is` 用在命题上的 conformance 用例 |

## 停机、IO、信任

| 错误码 | 含义 | 修复 |
|---|---|---|
| `E-NOT-TERMINATING` | 递归实参没有结构递减 | 对着更小的部分递归（`n - 1`、尾部）——消息里指明哪个实参没递减 |
| `E-DIVERGES-CALLED-FROM-PURE` | 纯代码调用了 `@diverges` 函数 | 把循环挪到 IO / IO 组合子 |
| `E-ROOT-NOT-TRUSTED` | 在受信 `stdlib` 挂载外声明 `@root` | 以 `stdlib` 名挂载，或去掉 `@root` |
| `E-IO-EXPECTED` | 期望 IO 动作（如 `do` 里裸放的表达式） | 用 `<-` 绑，或以 `IO[...]` 传递 |
| `E-MISSING-CONTEXT-RECEIVER` | 缺少 `self` 上下文接收者 | 从 `.apply`/`.run` 块进入 |

## 结构类 / 其他

| 错误码 | 含义 |
|---|---|
| `E-OPAQUE-NO-CONSTRUCTOR` | 直接构造 `@opaque` 类型 |
| `E-OPAQUE-NO-PATTERN` | 对不透明类型用模式 |
| `E-HKT-UNSUPPORTED` | 高阶类型 `F[_]`——不支持 |
| `E-RANK-N-UNSUPPORTED` | 显式 `forall` 类型多态——不支持 |
| `E-LEX-BAD-NUMBER`、`E-LEX-UNTERMINATED-STRING`、`E-LEX-UNTERMINATED-COMMENT` | 词法错误：修字面量/注释 |
| `E-TYPE-CODE-COMPLEX` | `e : #T` 位置类型码太复杂 |
| `E-PROP-PARAM-APPLIED` | 命题参数应用方式不对 |
| `E-IN-UNSUPPORTED` | `∈` 降级不可用的位置 |

## 怎么读一条诊断

1. **错误码**告诉你家族（看本页），消息告诉你具体
   （「实际 X，期望 Y」、哪个实参没递减）。
2. `-->` 给出 `文件:行:列`——先去那里。
3. `E-CANNOT-PROVE` 时消息里带*目标*。加事实或缩小目标
   （见[证明](../language/proofs.md)清单）。
4. `tests/conformance/cases/<名字>/` 下每个用例都是一个错误码的最小
   复现——失败程序的期望错误码在 `expect/diagnostics.txt` 里。
