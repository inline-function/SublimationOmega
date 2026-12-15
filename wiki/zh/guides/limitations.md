# 限制

[English](../../en/guides/limitations.md) · [错误码](errors.md)

这一页刻意把当前编译器做不到的事说清楚。下面每条都对照
过源码，能实跑的都实跑验证过。

## 语言层面

- **JavaScript 是唯一后端目标。** `.sir` → ES 模块 → Node。
  没有原生二进制输出。
- **不支持高阶类型**（`F[_]`、`F[A]` 作为类型构造子）：
  `E-HKT-UNSUPPORTED`。对类型构造子做 Functor 式抽象今天没戏。
- **不支持显式 `forall` / rank-N 类型多态**：
  `E-RANK-N-UNSUPPORTED`。泛型是 prenex 形式（声明在函数或类型上），
  日常代码基本够用。
- **没有可变状态 / 赋值。** `var` 绑定不可变；遮蔽是唯一的重绑定。
  循环里的状态要靠递归或 IO 组合子把新状态传下去。
- **纯函数必须停机。** 递归调用必须结构递减；否则必须进 IO 并标
  `@diverges`。累加器风格的递归有时要换一种参数形状才过得了检查。
- **`@opaque` 类型/函数是密封的**：没有构造子、没有模式，函数体是
  运行时抛错桩（硬构造会报 `E-OPAQUE-NO-CONSTRUCTOR`）。

## 证明器层面

- **非线性算术够不着**（变量×变量的目标）。线性目标能拿到 Farkas
  证书；再往上只能得到 `E-CANNOT-PROVE` / `E-STRATEGY-FAIL`。
- **归纳是部分的**：Nat 归纳和某些 ADT/容器目标能过；对任意用户递归
  的任意归纳、需要辅助累加器引理的目标，可能过不了。`stdlib/list.subl`
  写得很明白：map/append/take/drop 的方法后件目前靠体内 `axiom`
  （filter/reverse 已证明），`first`/`last`/`get` 有意还没契约。
- **没有证明项。** 证明器只回答是/否；没有小内核复查，也不发证明。
  `formal/` 里的 Lean 开发形式化的是核心语言语义（语法、类型、
  关系层面的契约健全性），并且明说没有覆盖 Rust 的证明搜索本身。
- **预算是真的。** 每条义务有墙钟和步数预算（默认 8 秒 / 20 万步）。
  重目标可能超时；`check --fast` 会把超时变错误，`--unlimited` 去掉预算。
- **`axioms` 审计只数顶层 `axiom` 声明。** 体内 `axiom`
  （如上面的 List 那几条）今天 `subl-frontend axioms` 列不出来——
  这是已知审计缺口，标准库文件自己写明了。读标准库契约时留个心。

## 后端 / 运行时层面

- JS 后端的 `--sourcemap` 是预留参数：接受，但还没真正生成 sourcemap。
- `@root` 函数若没有 JS 运行时实现，构建会失败
  （`后端缺少 @root 实现`），而不是跑错。
- 数字：`Nat`/`Int` 任意精度（JS 里是 BigInt）；`Rat` 是精确的
  归一化分数。没有浮点数——`1.5` 就是有理数 `3/2`。
- 程序按 Node 24 语义运行（ES 模块，main 的 IO 动作顶层 await 执行）。

## 工具层面

- LSP 服务器（`subl-lsp`）走 stdio JSON-RPC，常规功能齐全——诊断、
  补全、hover、跳转定义、引用、rename、code action、inlay hint、
  code lens、调用层级、格式化、折叠、语义高亮——外加自定义的
  `subl/proofState`（交互式证明目标）。分析保留整单元 IR 缓存；
  义务级增量失效还没接上。
- 解析器有错误恢复（跳到下一声明/语句继续），所以可能一次看到多个
  错误；先修最早的那条。

## *不是*限制的东西

多模块、嵌套模块、互递归、泛型、带 witness 的 trait、扩展方法、
带伴生命题的契约、结构化 IO（并行/超时/取消/作用域）、TCP/TLS 流
与服务端、带 profile 的证明策略——今天都能用，`tests/conformance/cases/`
里的 conformance 套件（380+ 用例）覆盖了它们。
