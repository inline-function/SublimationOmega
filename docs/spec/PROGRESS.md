# 实现进度

> 每个任务完成时勾选，并在 commit 信息里引用任务编号。

## P0 规范汇编

- [x] 目录与 git 初始化
- [x] `grammar.ebnf` 初稿
- [x] 决策日志 D-001–D-020
- [x] 规范总览 `README.md`
- [ ] 各章正文：01 词法、02 声明、03 类型、04 函数、05 命题、06 IO、07 trait、08 stdlib、09 模块、11 杂项
- [x] conformance 用例格式与首批 3 个用例（hello / multiple-functions / unknown-function）
- [ ] 未决项 G-01–G-12 清零或标记暂缓

## M0 管道打通

- [x] workspace、toolchain、`.gitignore`
- [x] `subl-ir`：ID、Span、Sources、Header
- [x] `subl-ir`：容器（magic/format/schema/目录/CRC）
- [x] `subl-ir`：IR v0 schema（CST/HIR/types/symbols/proofs/modules/scopes/resolutions/diag）
- [x] `subl-ir`：确定性 `dump`
- [x] `subl-frontend`：CLI（check/emit/dump）
- [x] `subl-frontend`：最小 lexer/parser/lower
- [x] `subl-backend-js`：CLI、容器校验、JS 发射、IO runtime
- [x] `hello.subl` 端到端跑通
- [x] 两次 emit 字节一致（单元测试）
- [x] schema 篡改 / 截断文件友好报错
- [x] CI（fmt/clippy/test + node e2e）

## M1 词法 / 语法 / CST

- [x] 完整 token 集与语句终止规则（token 集完成，语句终止待 M1 后半）
- [x] 无损 CST 与 pretty-printer 往返（M0 子集）
- [x] 表达式：字面量、变量、调用、`if`、算术/比较、块、字段访问、方法调用
- [x] 声明：`struct`、`type` 联合、构造子
- [x] `when` / `is` 模式匹配 + 穷尽性检查
- [x] 模式分支命题：字面量相等、构造子类型、守卫合取
- [x] 顺序分支否定：后分支继承前分支命题的否定
- [x] 穷尽 `when` 注入分支析取事实
- [x] `↔` 语法与双向蕴含证明
- [x] `is T` 类型分支与运行时类型测试
- [x] `is T` 类型覆盖穷尽性（`is AB` 覆盖联合）
- [x] 多分支类型覆盖（`is A` + `is B` 覆盖 Union scrutinee）
- [x] 合取事实拆解（分支守卫 `模式 ∧ 守卫` 可分别使用）
- [x] 结构体字段解构上下文（`is Positive(n)` 注入 `n > 0`）
- [x] 伴生命题记录类型/值实参，类型实参参与前件/后件替换与规则匹配
- [x] 结构体字段级伴生命题：构造/解构生成伴生命题 + 上文规则
- [x] 泛型结构体字段伴生命题：`Box.value<[T](v)> → v : T`
- [x] 泛型联合成员伴生命题按成员自身类型参数实例化（`Mix[A,B]` 中的 `Right[B]`）
- [x] 自然定义等式：`var x = e → x = e`，单表达式 `= body` 函数 → `∀ 参数. f(参数) = body`，块体不产生
- [x] 定义展开：自然等式进入全局上下文，配合等式重写与地面算术折叠
- [x] 命题表达式支持调用/字段/方法调用（`f(x)`、`a.n`、`a.m(y)`）
- [x] `Nothing` 底类型：`Nothing <: T`，与 `Any` 一起补齐有界类型格
- [x] 参数与 `var` 注入自然类型事实（`n : Nat`）
- [x] 子类型感知的 `TypeOf` 证明：`n : Nat ⊢ n : Int / Rat / Any`
- [x] 结构化 `Match` 项：`when` 的单表达式分支进入项语言，构造子/字面量/通配/绑定模式
- [x] `when` 定义展开：构造子头被选择、模式绑定代入、`if`/比较项归约
- [x] 比较项 `Term::Cmp`：`h == n` 等布尔条件可进入项并被地面归约
- [x] 泛型单表达式函数也生成自然等式（类型参数暂不进入项）
- [x] 容器用例：`myLength` / `myContains` 的地面长度与成员判断自动证明
- [x] 项级名字解析：调用/构造子/模式按当前模块解析为限定名，局部变量优先于全局名
- [x] stdlib 模块函数自然等式：`stdlib.listLength` / `stdlib.setContains` 等可展开
- [x] 等式实例化按目标符号过滤，避免全局等式库造成的组合爆炸
- [x] 真实 stdlib 容器证明用例：`stdlib::listLength` / `stdlib::setContains`
- [x] ADT 结构归纳：按联合构造子分情况，递归字段注入归纳假设
- [x] 归纳支持符号化容器目标：`∀ xs ys. listLength(append(xs, ys)) = listLength(xs) + listLength(ys)`
- [x] 等式实例化改为按左端模式匹配，避免笛卡尔实例化
- [x] 仅当 `Match`/`If` 的判别项可归约时才展开定义，防止符号变量无限展开
- [x] 加法项规范化（常量合并、结合/交换排序、`0 + x = x`）
- [x] 联合归一化：展平嵌套 `Type::Union`、去重、按稳定子类型吸收（`Nat | Int = Int`）
- [x] `Any` / `Nothing` 单位元：`Any | T = Any`、`Nothing | T = T`、空联合 = `Nothing`
- [x] 联合归一化接入类型替换与 `when` 分支返回联合构造
- [x] 归一化单元测试与嵌套联合 conformance 用例
- [x] 期望类型驱动泛型推断：返回类型先与期望类型统一
- [x] 联合成员参数推断：`rightOf(Right("hi"))` 从 `Mix[A,B]` 的 `Right[B]` 成员推出 `B = Str`
- [x] 未约束类型参数按变构默认：协变/中性 → `Nothing`，逆变 → `Any`，不变 → `E-CANNOT-INFER`
- [x] builtin 调用的实参也接收期望类型；`toStr` 参数改为 `Any` 避免错误的数值期望
- [x] 带守卫的 `when` 分支进入 `Match` 项（`MatchArm.guard`）
- [x] `:>` 分支仅含证明语句 + 末尾表达式时作为项展开，证明语句被擦除
- [x] 守卫归约：真则选分支、假则跳过、未知则 `Match` 卡住
- [x] 守卫/`:>` 分支的自然定义等式与证明器展开正负用例
- [x] 模块限定自定义命题：`m::p<a>` 解析为内部 `m.p`，可跨模块声明与证明
- [x] `() => A` 可实现 `IO[A]`：空 lambda `{}` 与无参 lambda 可自动包装为 IO 动作
- [x] `fun main(): IO[Null] = {}` 与块体 `fun main(): IO[Null] {}` 均可用
- [x] 自定义命题直接用 `p<a, ...>` 书写（无声明关键字），作为不透明原子命题，事实由 `axiom` 提供
- [x] 二元自定义命题中缀写法 `a ∈ b`
- [x] 尖括号命题分组 `<p>` 与 `: <p>`（无返回类型时返回 `Null` 的后件）
- [x] `Any` 顶层类型：任意值可赋给 `Any`，不提供任何操作
- [x] 穷尽 `when` 返回分支类型归一化联合
- [x] 通配模式绑定 `_`（`is P(x, _, _)`）
- [x] 模式重复绑定诊断 `E-DUPLICATE-PATTERN-BINDING`
- [x] lambda 重复参数诊断 `E-DUPLICATE-BINDING`
- [x] 未绑定名字诊断 `E-UNBOUND-NAME`
- [x] 通配符误用诊断 `E-WILDCARD-MISUSE`
- [x] `var` 与多语句块（换行 / `;` 分隔）
- [x] 扩展函数 `fun T.m()` 与 `trait` 声明
- [x] 泛型函数与约束 `[T: Show]`
- [x] lambda 与函数类型、`with` / `apply` / `run`
- [x] 普通块的值 = 末尾表达式；无表达式时为 `Null`；不支持提前 `return`
- [x] 普通块中末尾之前的裸 `IO` 表达式不执行，并警告 `W-UNUSED-IO`
- [x] `do { ... }` 显式 IO 串行作用域（`then` / `pure`，嵌套分支块继承）
- [x] `var x <- action` IO bind 显式串行
- [x] 错误恢复：顶层错误跳到下一个声明，CST 保留 `Error` 节点
- [x] 语句级恢复：块内坏语句跳到下一个语句，保留同一函数其余语句
- [x] 含恢复错误的函数跳过降级，避免级联类型错误
- [x] 同文件多次语法错误不会级联成 `E-PARSE-UNEXPECTED-TOP-LEVEL`

## M2 解析 / 类型 / 子类型

- [x] 模块载入与 `.settings` mount
- [x] 根目录子目录自动成为模块
- [x] 模块目录内 `.settings` 递归 mount（`app` → `app::core` → `app::core::deep`）
- [x] 嵌套模块 `tool::deep`（mount 内子目录 / 根子目录递归）
- [x] 模块作用域类型名：`a::User` / `b::User` 互不冲突
- [x] 模块内非限定类型解析（当前模块 → 父模块 → 根）
- [x] 限定类型注解 `a::User`、限定构造子 `a::User(...)`
- [x] 模块级顶层 `axiom`（按声明模块解析类型）
- [x] 限定构造子模式 `is a::User(...)`
- [x] 嵌套限定名调用 `tool::deep::f(...)` 与模块函数值 `tool::f`
- [x] `.subs` 脚本模式：顶层声明 + 顶层语句自动包成 `main`
- [x] 限定名调用 `tool::f(...)` 与模块内非限定调用
- [x] `::` 作为唯一模块限定符；`stdlib.List` / `Optional.Some` 报 `E-QUALIFIED-DOT`
- [x] 删除 `unchecked` 关键字与相关语法
- [x] `when` 分支只接受 `->`；`=>` 保留给函数类型
- [x] 受信 `stdlib` 模块的 `@root` 声明与后端注册表
- [x] 非受信模块 `@root` 拒绝（`E-ROOT-NOT-TRUSTED`）
- [x] 局部作用域与变量绑定（块级）
- [x] 块内普通局部函数：捕获外层变量、作为函数值传递、非递归调用
- [x] 局部直接递归的结构递减检查（构造子字段 / `n - k` / 分支收窄），失败报 `E-NOT-TERMINATING`
- [x] 局部函数前件/后件：调用点验证前件、注入后件，函数体检查后件
- [x] 函数值别名 `var g = f`：前件/后件契约随别名传播（局部与顶层函数）
- [x] 局部函数互递归 size-change 检查：同一块内提升局部函数名，按调用图 SCC 分组，每条互递归边需有结构递减实参
- [x] 基础类型检查：`Nat`/`Str`/`Bool`/`Null`、`if`、算术/比较、函数调用、struct/union
- [x] 基础子类型：数值放宽 + 联合成员
- [x] trait 上转与 witness 构造（作用域内扩展 → `__dict`）
- [x] 类型参数、简单推断与替换
- [x] 约束字典构造与向被调函数转发
- [x] 函数类型与 lambda 类型检查
- [x] 泛型 struct 与类型参数实例化
- [x] 泛型联合类型 `type Option[T] = Some[T] | None`
- [x] 泛型联合的实例化、模式绑定与穷尽性检查
- [x] 泛型类型别名 `type Pair[T] = Box[T]` 与透明展开
- [x] 别名依赖拓扑排序，支持前向 / 链式别名引用
- [x] 别名循环依赖诊断 `E-ALIAS-CYCLE`
- [x] 别名到联合 / 函数类型的解析
- [x] 多态函数值显式单态实例化 `identity[Nat]`
- [x] 双向 lambda 参数推断；无期望类型时报 `E-LAMBDA-PARAM-TYPE`
- [x] 参数位置的 `forall` 函数值按期望参数类型实例化（如 `parMap(xs, ioOk)` 推断 A/B）
- [x] 独立 rank-1 泛型 lambda `{ [T] (x: T) => x }`
- [x] 负例诊断 `E-CANNOT-INFER`
- [x] 源码级移除 HKT/rank-N/impredicative：`E-HKT-UNSUPPORTED` / `E-RANK-N-UNSUPPORTED`
- [x] 每个文件每类不支持特性只报一次
- [ ] 联合归一化
- [x] 变构：由字段/成员推导协变、逆变、不变，`Box[Nat] <: Box[Int]`、`Consumer[Int] <: Consumer[Nat]`
- [ ] 类型检查与穷尽性（trait 部分）

## M3 证明 / refinement / 停机

- [x] 命题语法：`axiom`、`∵∴`、前后件、`$`
- [x] `@theorem` 声明、定理自然形式注册与按形式查找
- [x] 完整 `∵ 形式, 前提... ∴ 结论`、单独 `∴`
- [x] `if[命题]` / `when[命题]` 编译期证明语句与共同命题合并
- [x] 普通函数与 `@theorem` 均必须证明后件；`axiom` 为唯一逃生口
- [x] 定理形式 alpha 等价匹配（绑定变量可重命名）
- [x] 命题参数 `[p]` 与 `∀@p` / `∃@p`
- [x] 函数调用上下文注入：验证前件、注入后件与伴生命题
- [x] 结构化伴生命题 `PropKind::Companion` 与蕴含事实上的 modus ponens 推导
- [x] 定理后件自由变量实例化（形式绑定名 → 定理后件重命名）
- [x] 结构体构造上文：`struct A(n: Nat)<n > 0>` 验证与上下文注入
- [x] 策略语句 `#simp[命题]` / `#linarith[命题]` / `#auto[命题]`
- [x] 策略失败 `E-STRATEGY-FAIL` 与未知策略 `E-STRATEGY-UNKNOWN`
- [x] 逻辑项与线性算术证明器
- [x] 有理数项与有理线性算术（分母归一化 / LCM 缩放）
- [x] 有理系数多变量/严格不等式证明用例
- [x] 从矛盾线性事实证明 `False`（LP 爆炸）
- [x] 由双向不等式证明等式（`x <= y ∧ y <= x ⇒ x = y`）
- [x] 析取事实分情况证明（`P ∨ Q` 两支均证明目标）
- [x] 单边界证明不等（`x < 0` 或 `x > c` ⇒ `x ≠ 0`）
- [x] 多不等式组合矛盾（Farkas 风格线性组合）
- [x] DNF 归一化目标（析取之下的合取子句）
- [x] 显式 Farkas 乘子证书（`factN` / `goal` 系数 + 矛盾常数）
- [x] 整数整除矛盾证书（`2 * n = 1` 不可满足，标记 `integer`）
- [x] 多变量丢番图矛盾（`gcd(a_i) ∤ b`，如 `2*x + 4*y = 1`）
- [x] 有界整数分支枚举证书（`bounds:x=..,y=..`，覆盖多变量系统）
- [x] 等式/不等目标证书（`Eq` 分解为 `Le` + `Ge`，`Ne` 尝试两侧）
- [x] 析取分情况证书（每个分支独立乘子 + `case=factN.left/right` 标签）
- [x] 多变量线性算术（Fourier–Motzkin 消元）
- [x] 量词语法 `∀ x : T. P` / `∃ x : T. P`
- [x] forall 目标直接证明、forall 事实实例化
- [x] exists 目标的有界 witness 搜索、exists 事实 skolem 化
- [x] Nat 归纳法（base + step，自动尝试）
- [x] 前件检查（调用点代入实参）
- [x] 后件检查（`if` 分支事实 + `$ = 表达式`）
- [x] 后件驱动的 Int → Nat 收窄
- [x] 结构递归停机检查（Nat 前驱 / 构造子字段）
- [x] 互递归拒绝（`E-MUTUAL-RECURSION`）
- [x] 流敏感收窄（`when`/`is`）：分支内 scrutinee 收窄到构造子类型
- [ ] 互递归 size-change 分析

## M4 trait / 见证 / 变构

- [x] 结构化满足（一阶、单词、作用域内）
- [x] witness 与字典传递（trait 值携带 `__dict`）
- [x] 局部扩展函数
- [x] 歧义诊断 `E-AMBIGUOUS-EXTENSION`
- [x] 泛型约束字典传递 `[T: Show]`
- [x] trait 继承（父链成员与父链字典）
- [x] trait 成员级类型参数 `fun map[A, B](...)`
- [x] 泛型扩展函数 `fun Box[A].map[A, B](...)`
- [x] 扩展函数前件/后件：声明、调用点验证前件、注入后件事实并收窄返回类型
- [x] 局部扩展函数同样支持前件/后件
- [x] 多 witness 与首个匹配
- [x] trait 成员前件/后件：字典分发（`DictCall`）与具体 trait 接收者调用均验证前件、注入后件并收窄返回类型
- [x] 泛型 trait 类型 `Container[T]`：成员参数/返回与 witness 契约按 trait 类型实参替换
- [x] 带类型实参的 trait 约束 `[T: Container[Nat]]`：约束实参代入字典分发、witness 契约与签名检查
- [x] 泛型父 trait 契约映射：父 trait 类型实参代入继承成员签名、前件/后件与 witness 检查
- [x] 开放类型参数约束推断 `[U: Container[T]]`：从实参类型、witness 成员签名与调用方约束反推 `T`
- [x] 非泛型调用携带类型实参报 `E-ARITY`（内建与局部函数）
- [x] trait witness 与实现扩展契约的兼容性检查（成员前件 ⇒ 扩展前件，扩展后件 ⇒ 成员后件），失败报 `E-WITNESS-CONTRACT`
- [x] HKT 类型构造子与 `trait T[F[_]]` 已从源码层移除（报 `E-HKT-UNSUPPORTED`）
- [x] 隐式上转：函数实参、赋值、返回值、`if`/`when` 分支与 `var x <- action` 绑定按子类型/联合成员/trait witness 自动上转
- [x] `@root` 信任边界（仅受信 `stdlib` 模块）
- [ ] 完整 stdlib

## M5 stdlib / 后端

- [x] 基础 stdlib 模块：core / math / list / optional / result / string / traits
- [x] set / map / axioms 模块
- [x] 顶层 `axiom` 与全局事实
- [x] 更多 `@root` 原语：字符串/数学/JSON/IO/时间/随机
- [x] 真实 `readLine` / `readFile` / `writeFile` 根原语
- [x] `@root` 原语可按裸名或模块限定名调用（`readLine()` / `stdlib::readLine()`）
- [x] `@root` 宿主原语作为一等值：泛型根原语包装为多态函数值，显式 `f[T]` 生成单态包装
- [x] IO bind/do 与消费 IO 结果的 conformance 用例
- [ ] 更完整的 stdlib（更多容器与公理）
- [x] Rat 运行时：精确分数对象、四则运算、比较与 `toStr`
- [ ] 联合与字典运行时
- [ ] conformance 套件

## M6–M8

- [x] M6 异步 IO 运行时（Promise thunk + top-level await）
- [x] M6 IO Result 错误通道 `readFileResult` / `writeFileResult`
- [x] M6 泛型 `Result[T, E]` 与失败读写传播
- [x] M6 并发 IO 组合子 `par2Result`（并行读取 + Result 聚合）
- [x] M6 泛型 `par2[A, B]`：输入 `IO[Result[A, Str]]`，自动解包并聚合 `Pair[A, B]`
- [x] M6 列表并发 `parAll[A]`：`List[IO[Result[A, Str]]]` → `Result[List[A], Str]`
- [x] M6 并发映射 `parMap[A, B]`：`List[A]` + `(A) => IO[Result[B, Str]]` → `Result[List[B], Str]`
- [x] M6 超时与取消 `ioTimeout[A]` / `ioCancelAfter[A]` / `ioDelay[A]`
- [x] M6 取消信号通过 `bind` / `then` / `map` / `par2` / `parAll` / `parMap` 传播
- [x] M6 组合并发取消 conformance（子动作不再延迟打印）
- [x] M6 泛型递归 `List[T]` / `Cons[T]` / `Nil`
- [x] M6 `par2Plain[A, B]` 保留普通 `IO[A]` 并发
- [x] M6 泛型 `@root`（`ioPure[A]` / `ioOk[A]`）与 `ioFail` / `ioResultFail`
- [x] M6 bind/do 与真实 stdin/文件读写
- [x] M6 流式 IO：`Stream` / `Chunk`、`openRead` / `openWrite` / `readChunk` / `writeChunk` / `closeStream`
- [x] M6 stdin/网络流句柄：`openStdin` / `openTcp`
- [x] M6 TCP 服务端：`listenTcp` / `acceptTcp` / `localPort` / `closeServer`
- [x] M6 TLS：`listenTls` / `openTls`（CA 校验）与自签名证书正/负例
- [x] M6 网络超时：`openTcpTimeout` / `openTlsTimeout` / `acceptTcpTimeout`
- [x] M6 多客户端 server：`acceptTcpMany` 与多连接 echo 用例
- [x] M6 stdlib `List[T]` 容器操作：length/append/map/filter/reverse/range/fold
- [x] M6 `List[T]` 索引/切片/排序：`listGet`（越界 `Err`）/ `listTake` / `listDrop` / `listSlice` / `listSort`
- [x] M6 `withStream` 自动关闭句柄（正常结束、失败、取消均关闭）
- [x] M6 结构化并发：`race2` / `raceAll`（胜者取消其余）与 `ioFinally` 清理
- [x] M6 `ioScope` 层级取消：作用域结束时取消所有子动作
- [x] M7 kind + HKT（类型层；源码层已移除，报 `E-HKT-UNSUPPORTED`）
- [x] M8 一等多态：保留 prenex 泛型与显式单态实例化；`forall` / rank-N 源码层报 `E-RANK-N-UNSUPPORTED`
- [x] M8 成员级类型参数与泛型扩展函数
- [x] M9 嵌套模块与 `.subs` 脚本入口（脚本顶层语句按 `do` 串行）