# Sublimation Omega

一门“把保证写进代码、由编译器检查”的语言。当前正在用 Rust 重写编译器：
前端产出一个二进制 IR 文件（`.sir`），后端读取它生成目标产物。

## 快速开始

```powershell
# 1. 编译源码 -> 二进制 IR
cargo run -p subl-frontend -- emit examples/hello.subl -o hello.sir --dump-ir hello.ir.txt

# 2. IR -> JavaScript
cargo run -p subl-backend-js -- build hello.sir -o dist

# 3. 运行
node dist/main.mjs
```

期望输出：

```text
hello
```

## 目录

```
crates/subl-ir/          # 前后端共享：IR 数据模型、容器、dump
crates/subl-frontend/    # 词法、语法、降级、打包 .sir
crates/subl-backend-js/  # .sir -> ES modules
docs/spec/               # 规范（P0）
docs/                    # 旧版文档，仅作参考
examples/                # 示例源码
```

## 当前状态

M0（管道打通）已完成：`hello.subl → .sir → .mjs → node`。
M1/M2/M3/M4 进行中：函数参数、`if`、算术、`struct`/`type` 联合、构造子、
`when`/`is` 穷尽性匹配、`var` 与多语句块、字段访问、扩展函数、
`trait` 与局部 witness 派发、泛型函数与 `[T: Show]` 字典传递、
lambda、`with/apply/run`、块内普通局部函数（捕获、结构递归检查、前件/后件、互递归 size-change 与别名契约传播）、契约随函数值穿过返回值/字段/直接转发参数、显式 `do { ... }` IO 串行与块末尾表达式语义、`axiom`/`∵∴`、前后件与
`$` 后件收窄、结构递归停机检查、`.settings` 模块挂载、限定名调用、
受信 `stdlib` 的 `@root` 与后端注册表、完整 stdlib v1（泛型 List/Option/Result/Set/Map、Eq/Ord、math/string）、泛型 struct、
trait 继承、set/map/axioms、JSON/IO/时间/随机根原语、
多态函数值显式单态实例化、`@root` 宿主原语一等值、元组与结构体/元组解构、隐式 `$` 单参 lambda、`is` 表达式与 if-is 智能转换、Rust 风格遮蔽、泛型 trait 类型实参替换、带类型实参的 trait 约束、泛型父 trait 契约映射、开放类型参数约束推断、联合与 trait 字典运行时、契约参数引用 `$n` 与契约函数类型、trait 成员级
类型参数、泛型扩展函数、以及
嵌套模块（`tool::deep::f`）、递归 `.settings` mount、模块作用域类型名、
模块级 axiom、限定构造子模式、`.subs` 脚本模式、顶层与语句级解析错误恢复、
量词与 Nat 归纳、多变量线性算术、IO bind/do 与真实 readLine/readFile、
泛型联合类型与泛型类型别名、别名前向依赖、Rat 运行时与有理证明、
变构（由字段推导协变/逆变/不变）、隐式上转（联合成员 / trait witness）、`when`/`is` 流敏感收窄、
泛型函数值隐式单态实例化、双向 lambda 参数推断、独立泛型 lambda、析取/多不等式 LP 证明、DNF 目标归一化与 Farkas 证书、多变量整数整除/有界枚举证书、析取分支证书、`@theorem`/完整 `∵`/单独 `∴`、`if[]`/`when[]` 证明语句、定理 alpha 匹配与命题参数、定理后件自由变量实例化、函数调用上下文注入、结构化伴生命题与后件推导、结构体构造上文、策略语句 `#simp`/`#linarith`/`#auto`、模式分支命题与顺序否定、守卫、`is T` 类型分支与运行时测试、`is T` 联合穷尽性、多分支类型覆盖、合取事实拆解、结构体字段解构上下文、伴生命题类型/值实参与类型替换、结构体字段级/泛型字段伴生命题、联合成员伴生命题类型实参实例化、自然定义等式与定义展开、`when`/`Match` 项与容器展开、比较项归约、项级名字解析与 stdlib 容器证明、ADT 结构归纳与符号化容器性质、模式匹配式等式实例化、联合归一化（展平/去重/子类型吸收/Any-Nothing）、期望类型驱动的泛型推断、参数位置 forall 实例化与联合成员实例化、按变构默认未约束参数、守卫分支与 `:>` 证明块的 Match 展开、模块限定自定义命题 `m::p<a>`、空 lambda / 无参 lambda 到 `IO[A]` 的自动包装、命题表达式调用/字段、`Any`/`Nothing` 上下界与子类型感知 `TypeOf`、自定义命题 `p<a,...>`/中缀 `a ∈ b`、尖括号命题分组、`: <p>` 后件、`Any` 顶层类型、穷尽分支联合返回、穷尽性析取注入、`↔` 双向证明、通配模式绑定、模式/绑定作用域诊断、
HKT / rank-N / impredicative 源码级拒绝（`E-HKT-UNSUPPORTED` / `E-RANK-N-UNSUPPORTED`）、
异步 IO、IO Result 错误通道、泛型并发 `par2[A, B]`、列表版 `parAll[A]`、
并发映射 `parMap[A, B]`、超时与取消 `ioTimeout` / `ioCancelAfter`、
流式文件 IO（`Stream` / `readChunk` / `writeChunk`）、stdin/网络流句柄、
TCP 服务端（`listenTcp` / `acceptTcp` / `localPort`）、多客户端 `acceptTcpMany`、
TLS（`listenTls` / `openTls`）与网络超时（`openTcpTimeout` / `openTlsTimeout` / `acceptTcpTimeout`）、`withStream` 自动关闭、
结构化并发（`race2` / `raceAll` / `ioScope` / `ioFinally`）、
泛型 `List[T]` 的 length/append/map/filter/reverse/range/fold、
索引/切片/排序（`listGet` / `listSlice` / `listSort`）、取消信号向子动作传播。
语言语义的完整设计见 [docs/spec/README.md](docs/spec/README.md)，
决策记录见 [docs/spec/decisions.md](docs/spec/decisions.md)。

## 开发

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

需要 Rust 1.87 与 Node 24（端到端测试会调用 `node`）。