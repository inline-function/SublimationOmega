# Sublimation Omega — 规范

> 状态：P0 草案（2026-12-05）
> 本目录是规范性文档。与 `docs/` 下的旧三份文档冲突时，以本目录为准。

## 优先级

1. `docs/spec/`（本目录）
2. `docs/spec/decisions.md`
3. `docs/语言宪法-v2.md`（仅第 3–5 节的增量，且不与本目录冲突时）
4. `docs/语言宪法-v1.md`
5. `docs/新手入门.md`（仅作行为参考）

## 阅读顺序

1. [grammar.ebnf](grammar.ebnf) — 词法与语法骨架
2. [decisions.md](decisions.md) — 已锁定决策与理由
3. 本文件 — 类型、证明、IO、trait 的整体模型
4. [CONTEXT.md](CONTEXT.md) — 伴生命题与函数值上下文系统（`$filter` 例子）
5. [PROVER.md](PROVER.md) — 证明器能力与边界（实测）
6. [STRATEGIES.md](STRATEGIES.md) — 策略目标面与迁移计划
7. [FOUNDATIONS.md](FOUNDATIONS.md) — `@opaque type`、ZFC 与类型码基础库
8. [LSP.md](LSP.md) — 语言服务器能力、proof state 与增量分析
9. [PROGRESS.md](PROGRESS.md) — 实现进度
10. [HANDOFF.md](HANDOFF.md) — **交接快照**：未验证清单、已知 70× 性能回归、代码地图

## 术语

| 术语 | 含义 |
|---|---|
| 纯 / pure | 求值不产生宿主副作用；效果只能装进 `IO` |
| 总 / total | 所有函数必须通过结构递归停机检查 |
| 不可变 | 绑定只出现一次，没有赋值语句 |
| 稳定子类型 | `Nat <: Int <: Rat`、名义类型、联合成员，与作用域无关 |
| trait | 结构化接口；满足关系由可见扩展函数决定 |
| witness | 值上转进 trait 类型时固化的成员函数集合 |
| 字典 / dictionary | 泛型约束在调用点构造的 witness 记录 |
| refinement | 由后件与分支条件推出的更精确类型 |
| 稳定类型 | 基础类型、名义类型、它们的联合；不含局部 trait 满足 |
| root | 由宿主实现、在受信 stdlib 中用 `@root` 声明的原语 |

## 整体模型

```
纯 + 总 + 不可变
   └─ IO 承载效果
        └─ 联合 + 子类型 + 变构
             └─ trait = 结构化 + 词法 + 见证
                  └─ 约束 → 字典传递
                       └─ refinement 只作用于稳定类型
```

### 类型

- 基础类型：`Nat`、`Int`、`Rat`、`Str`、`Bool`、`Null`
- 名义类型：`struct`、`type`（联合）、泛型参数
- 子类型：
  - `Nat <: Int <: Rat`
  - `S <: T` 当 `S` 在当前作用域结构上满足 trait `T`
  - `A <: (A | B)`
- 联合归一化：展平、去重、按稳定子类型吸收
- 变构：函数参数逆变、返回协变；名义泛型从字段/成员推导协变、逆变或不变；`IO[T]` 协变
- 隐式上转：函数实参、赋值、返回值、`if`/`when` 分支与 `var x <- action` 绑定按子类型自动上转，包括联合成员与 trait witness
- `when` 的 `is Ctor(...)` 分支内，scrutinee 自动收窄到该构造子类型
- `when` 分支命题包含字面量相等、构造子类型、`if` 守卫；后续分支继承前序分支的否定
- 穷尽 `when` 会把所有分支命题的析取注入上下文；`↔` 通过双向蕴含证明
- `is T` 类型分支做运行时类型测试并注入 `subject : T`；`is AB` 可覆盖整个联合；分支内 scrutinee 收窄到 `T`，trait 分支可直接调用成员（`is Show -> x.show()`）
- 元组类型 `(T, U)`（至少二元）与元组值 `(e1, e2)`；结构体和元组都可解构
- `var (a, b) = e`、`{ (a, b) => ... }`：按字段/元组位置解构；解构组件不能写类型注解（`E-DESTRUCTURE-TYPE`），类型注解只允许出现在 `x is (a: T, b: U)` 元组模式中
- `x is (T, U)` 是元组类型测试；`x is (a: T, b: U)` 是解构模式
- `if (x is Ctor(a, b)) { ... }`：then 分支绑定 `a`、`b` 并把 `x` 智能转换到 `Ctor`；`if (x is Trait)` 同样收窄；绑定只允许出现在 `if` 条件里
- 声明式联合成员可为原始类型（`type Value = Nat | Str`）、struct、trait 或其他联合；`is Nat`/`is Str` 在运行时按值测试，穷尽性同时统计构造子分支与类型分支
- 穷尽 `when` 的返回类型是分支类型的稳定归一化联合
- 合取事实可拆解为独立事实参与证明
- 多个类型分支可联合覆盖 Union scrutinee；结构体解构注入字段上下文（字段上文按绑定名替换）
- 伴生命题记录函数调用的类型实参与值实参；类型实参参与前件/后件替换
- 结构体构造与字段解构生成结构体伴生命题，并通过其规则注入字段上文
- 泛型结构体字段生成 `Type.field<[T](v)> → v : T` 形式的伴生命题
- 泛型联合成员的伴生命题按成员自身声明实例化类型实参，而不是复用联合的类型实参
- 自然定义等式：变量绑定产生 `x = e`；单表达式 `=` 体函数产生 `∀ 参数. f(参数) = body`，块体不产生
- 证明器用自然等式做定义展开与重写，并对地面算术项做常量折叠
- 命题表达式支持调用、字段与方法调用
- `Any` 是顶类型、`Nothing` 是底类型；参数与 `var` 注入 `x : T` 自然事实
- `/` 在无整数期望时默认 `Rat`（`3 / 2 = 3/2`），在期望 `Int`/`Nat` 的上下文中保留整除；整数值的 `Rat` 运行时为 `BigInt`
- `1..10` 是包含两端的 `Nat` 范围，等价于 `stdlib::range(1, 10)`，返回 `List[Nat]`
- `TypeOf` 目标按子类型证明：`x : Nat ⊢ x : Int / Rat / Any`
- 单表达式 `when` 体生成结构化 `Match` 项；构造子头会归约，模式绑定代入分支体
- 比较表达式 `h == n` 等作为 `Term::Cmp` 进入项，并可在地面情形归约为 `Bool`
- 泛型单表达式函数同样生成自然等式；容器长度/成员判断可自动展开
- 项内调用/构造子/模式按当前模块解析为限定名，局部变量遮蔽全局定义
- stdlib 模块函数（如 `stdlib.listLength`、`stdlib.setContains`）也生成自然等式
- 证明器按目标中出现的函数符号过滤等式实例化，避免全局等式库爆炸
- ADT 结构归纳：按构造子分情况，递归字段注入归纳假设，可证明符号化容器性质
- 等式实例化按左端模式匹配；`Match`/`If` 仅在判别项可归约时展开
- 加法项做常量合并、结合/交换规范化与单位元化简
- 联合归一化：展平嵌套联合、去重、按稳定子类型吸收，并处理 `Any`/`Nothing` 单位元
- 类型替换与 `when` 分支返回联合都经过统一归一化
- 泛型调用先按期望返回类型实例化，再从实参联合成员反推剩余类型参数
- 泛型函数值作为实参时按期望参数类型实例化 `forall` 参数；`parMap(xs, ioOk)` 可推断元素与结果类型
- 未约束类型参数按变构默认：协变/中性 `Nothing`、逆变 `Any`、不变报错
- builtin 实参也参与期望类型传播；`toStr` 接收 `Any`
- `when` 分支守卫进入 `MatchArm.guard`；守卫可归约时选择/跳过分支，未知时保持卡住
- `:>` 分支只含证明语句与末尾表达式时参与定义展开，证明语句不影响项
- 自定义命题支持模块限定名：`m::p<a>` 统一解析为内部点号名 `m.p`
- 空 lambda `{}` 与无参 lambda 可赋给 `IO[A]`：`() => A <: IO[A]`，由 `IO.pure` 包装
- `fun main(): IO[Null] = {}`、块体写法与 `= do { ... }` 都支持
- 块的值是最后一条表达式；没有表达式时为 `Null`；不支持提前 `return`
- 普通块中末尾之前的裸 `IO` 表达式不会执行，并产生 `W-UNUSED-IO`
- `do { ... }` 是显式 IO 串行作用域：其中（含嵌套分支块）末尾之前的 `IO` 表达式按顺序 `then`
- `var x <- action` 显式绑定并串行，不受普通块规则影响
- `forall` / `∀` 类型语法、rank-N 与 impredicative 一等多态类型被移除；解析期报 `E-RANK-N-UNSUPPORTED`
- HKT 类型构造子 `F[_]` / `F[A]` 被移除；解析期报 `E-HKT-UNSUPPORTED`
- 保留 prenex 泛型、显式单态实例化 `identity[Nat]` 与独立泛型 lambda `{ [T] (x: T) => x }`
- 自定义命题直接写作 `p<a, ...>`，无需声明；事实由 `axiom` 提供，属于不透明原子命题
- 二元自定义命题可中缀写作 `a ∈ b`；`<p>` 用于命题分组，`: <p>` 表示返回 `Null` 的后件
- `Any` 是顶层类型，任意值都能赋给 `Any`，但不提供任何操作

### 函数与调用

- 所有函数纯且总
- lambda：`{ x => e }`、`{ x, y => e }`、`{ (a, b) => e }`（单参解构）、`{ expr }`（零参；若期望类型是一元函数则 `$` 为隐式单参）、`{ }`（零参返回 `Null`）
- `$` 在隐式单参 lambda 内是参数名（类似 Kotlin 的 `it`）；普通契约中仍是返回值
- `_` 可以声明为绑定（丢弃），但任何表达式位置的 `_` 都不可使用
- `var` 与 lambda 参数支持 Rust 风格遮蔽；同名绑定生成唯一内部名，事实与后端变量不会串
- `fun f[T: Show](x: T): R`：约束在调用点用可见扩展构造字典
- 受约束泛型函数作为值：`f[User]` 或标注期望函数类型 `(User) => R` 时自动实例化并构造字典，生成包装 lambda；两者都缺失时报 `E-CANNOT-INFER`
- 扩展函数 `fun T.m(...)`；接收者函数类型 `T.(A) => B` 等价 `(T, A) => B`
- 块内可声明普通局部函数；局部函数可捕获外层变量、作为值传递，直接自递归需要结构递减实参
- 局部函数名在整个块内提升可见；同块互递归按调用图 SCC 检查，每条互递归调用需有结构递减实参
- 顶层函数同样支持互递归：按全局调用图 SCC 分组，逐条递归/互递归边检查结构递减实参（含构造子字段投影 `n.next`），失败报 `E-NOT-TERMINATING`
- 局部函数支持前件/后件：调用点验证前件、注入后件，函数体检查后件
- 函数值别名 `var g = f` 继承 `f` 的前件/后件；调用 `g(...)` 同样验证前件并注入后件
- 契约随函数值穿过返回值、结构体字段与直接转发参数：`make()` / `holder.f` / `applyFn(f, k) = f(k)`
- 扩展函数同样支持前件/后件：调用点验证前件、注入后件事实，并按 `$` 收窄返回类型
- 契约中 `$` 表示返回值；`$1`、`$2`… 按位置引用第 n 个参数（方法中 `$1` 即接收者），普通函数与函数类型一致；`$0` 报 `E-PARAM-REF-INDEX`，越界报 `E-PARAM-REF-ARITY`
- 函数类型可携带契约 `(Nat)<$1 > 0> => Nat<$ > 0>`：带契约的函数值可赋给同契约函数类型，契约前置/后置按位置比较，不匹配报 `E-TYPE-MISMATCH`；调用契约类型的值同样验证前件并注入后件
- 无接收者调用的解析顺序：局部/形参/自由函数 → 当前作用域扩展 → 外层作用域 → 全局 → 歧义报错
- 扩展解析允许隐式上转；精确匹配优先

### trait 与见证

- `trait Show[T] { fun show(): Str }`
- 不写 `impl`；可见扩展覆盖全部成员即满足
- 无默认实现；默认行为写成 trait 类型上的全局扩展：`fun Show.showTwice(): Str`
- trait 值携带 witness；`Show | Eq` 上转时收集所有满足成员的 witness
- witness 构造时检查扩展契约与成员契约的兼容性：成员前件蕴含扩展前件，扩展后件蕴含成员后件；失败报 `E-WITNESS-CONTRACT`
- 运行时 `is Trait` 检查 trait 值的 witness 字典成员
- 子 trait 值可赋给父 trait；字典可直接转发，父 trait 约束调用子 trait 字典
- 标称联合与联合别名在运行时按构造子标签/联合成员展开分派
- trait 成员可声明前件/后件；通过类型参数字典分发或具体 witness 调用时验证前件、注入后件并收窄返回类型
- 泛型 trait 类型可写作 `Container[T]`，成员参数/返回类型与 witness 契约按 trait 类型实参替换
- 类型参数约束可带类型实参：`[T: Container[Nat]]`；约束实参参与字典分发与 witness 签名检查
- 父 trait 可带类型实参：`trait Child: Parent[Nat]`；继承成员的签名与前件/后件按父实参替换
- 开放约束实参可从 witness 成员签名、实参类型与调用方约束反推：`[U: Container[T]]`
- 非泛型函数与内建函数不接受类型实参，报 `E-ARITY`
- `when` 按声明顺序首个匹配；`is Show` 检查 witness 集合
- 联合类型没有成员方法，必须先 `when` / `if (v is T)` 收窄

### 命题、证明与 refinement

- 命题：`∧ ∨ → ↔ ¬ ∀ ∃`、关系 `= ≠ < ≤ > ≥`、类型归属 `e : T`、自定义命题 `p<a, ...>` / 中缀 `a ∈ b`、`Any` 顶层类型
- 事实来源：`axiom`、前件/后件、分支条件、调用点后件实例化
- 证明器：MP、等式链、线性 `Nat/Int` 算术、全称实例化、简单 `Rat` 规范化
- 后件失败 = 编译错误；调用点收窄失败 = 退回联合类型，不报错
- 证明片段保持一阶；trait 满足不进入命题

### IO

```subl
type IO[T]
pure : (T) => IO[T]
then : IO[T].(IO[U]) => IO[U]
bind : IO[T].((T) => IO[U]) => IO[U]
map  : IO[T].((T) => U) => IO[U]
```

- `print`、`toStr` 是编译器内建；`readLine`、`readFile`、`writeFile`、`now`、`rand` 是 `@root`，返回 `IO[...]`
- `@root` 宿主原语可按裸名调用（如 `readLine()`），也可写模块限定名（如 `stdlib::readLine()`）
- `@root` 原语可作为函数值传递：泛型根原语自动包装为多态函数值，`ioPure[Nat]` 生成单态包装
- `@root` 声明可带 trait 约束；调用点仍验证约束是否满足（原生原语不需要字典实参），不满足报 `E-TRAIT-NOT-SATISFIED`
- `var x <- action` 绑定 IO 结果；`do { ... }` 把块内的 IO 动作按顺序串行
- 普通块的值为末尾表达式；末尾之前的裸 IO 动作被丢弃并警告 `W-UNUSED-IO`
- 推荐的入口写法：`fun main(): IO[Null] = do { ... }`
- IO 是异步 Promise thunk；宿主用 top-level `await` 执行 `main`
- `readLine` 读取 stdin，`readFile`/`writeFile` 走真实文件系统
- `readFileResult` / `writeFileResult` 返回 `Result[T, Str]` 错误通道
- `par2Result` 并行执行两个 Result 动作，聚合为 `Result[StrPair, Str]`
- 泛型 `par2[A, B]` 输入 `IO[Result[A, Str]]`，自动解包为 `Result[Pair[A, B], Str]`
- `par2Plain[A, B]` 并行普通 `IO[A]` / `IO[B]`；`ioPure[A]` / `ioOk[A]` / `ioFail` / `ioResultFail` 提供可控动作
- 列表并发 `parAll[A]` 接受 `List[IO[Result[A, Str]]]`，聚合为 `Result[List[A], Str]`
- 并发映射 `parMap[A, B]` 接受 `List[A]` 与 `(A) => IO[Result[B, Str]]`，聚合为 `Result[List[B], Str]`
- `ioTimeout[A]` 超时返回 `Err("timeout")`；`ioCancelAfter[A]` 取消可取消动作；`ioDelay[A]` 提供可延迟/可取消动作
- 取消信号经 `bind` / `then` / `map` 与 `par2` / `parAll` / `parMap` 传递给子动作
- 流式 IO：`Stream` 句柄、`Chunk(data, eof)`、`openRead` / `openWrite` / `readChunk` / `writeChunk` / `closeStream`
- stdin 与 TCP 流句柄：`openStdin` / `openTcp`；`withStream` 在正常结束、失败或取消时自动关闭
- TCP 服务端：`listenTcp` / `acceptTcp` / `localPort` / `closeServer`；`acceptTcpMany` 批量接受连接
- TLS：`listenTls`（PEM 证书/私钥）与 `openTls`（可选 CA 校验）；握手失败使 accept 返回 `Err`
- 网络超时：`openTcpTimeout` / `openTlsTimeout` / `acceptTcpTimeout`，超时错误为 `"timeout"`
- stdlib `List[T]`：`listLength` / `listAppend` / `listMap` / `listFilter` / `listReverse` / `listRange` / `listFold`
- `List[T]` 索引/切片/排序：`listGet`（越界返回 `Err`）/ `listTake` / `listDrop` / `listSlice` / `listSort`
- `List[T]` 组合与查询：`listHead` / `listLast` / `listTail` / `listConcat` / `listFlatMap` / `listAny` / `listAll` / `listElem` / `listSum` / `listRepeat` / `listZip` / `listUpdateAt`
- `Option[T]`：`some` / `none` / `optionGetOr` / `optionIsSome` / `optionIsNone` / `optionMap` / `optionAndThen` / `optionToList`
- `Result[T, E]`：`resultGetOr` / `resultIsOk` / `resultIsErr` / `resultMap` / `resultMapErr` / `resultAndThen`
- 泛型集合 `Set[T]`：`setNew` / `setInsert` / `setHas` / `setCount` / `setDelete` / `setToList` / `setFromList` / `setMerge` / `setIntersect` / `setDifference`；相等性由 `(T, T) => Bool` 传入
- 泛型映射 `Map[K, V]`：`mapNew` / `mapInsert` / `mapLookup` / `mapHas` / `mapCount` / `mapDelete` / `mapKeys` / `mapValues` / `mapToList` / `mapFromList`
- `math`：`isEven` / `isOdd` / `modNat` / `gcd` / `natAbsDiff` / `clampNat` / `square` / `cube` / `triangle`
- `string`：`strRepeat` / `strConcatAll` / `strJoin` / `strIsEmpty` / `strSurround`
- `traits`：`Show` / `Eq[T]` / `Ord[T]`
- 结构化并发：`race2[A]` / `raceAll[A]` 返回首个成功并取消其余；`ioFinally[A]` 保证清理动作执行
- `ioScope[A]` 建立子任务作用域：作用域结束或被取消时，层级取消所有已注册子动作
- `main(): IO[Null]`；宿主执行 `main` 返回的 thunk
- 没有 `panic`；失败用 `Result`
- async 不是语言特性：M6 只让运行时异步执行 IO

### 模块与入口

- 目录即模块；`.settings` 的 `mount` 挂载子目录；没有 `import`
- 嵌套模块用 `::`：`tool::deep::triple(4)`；模块函数也可作为值 `tool::triple`
- 模块目录内的 `.settings` 可继续 `mount` 子模块，形成递归模块树
- 类型名按模块作用域：`a::User` 与 `b::User` 可同时存在；模块内可用非限定名
- 顶层 `axiom` 属于声明它的模块，类型按该模块解析
- 构造子模式可限定：`is a::User(n)`、`is b::User(n, age)`
- 限定名 `tool::triple(4)`、`list.size(xs)`、`a::User("x")`
- 泛型联合 `type Option[T] = Some[T] | None` 与泛型别名 `type Pair[T] = Box[T]`
- 别名按依赖拓扑展开，可前向引用；循环依赖报 `E-ALIAS-CYCLE`
- 显式单态实例化 `identity[Nat]` 与独立泛型 lambda `{ [T] (x: T) => x }` 保留
- lambda 参数可省略类型，由期望类型双向推断；无期望类型时报 `E-LAMBDA-PARAM-TYPE`
- 显式 `forall` / `∀` 类型、rank-N 与 impredicative 实例化被拒绝：`E-RANK-N-UNSUPPORTED`
- HKT 类型构造子 `F[_]` / `F[A]` 被拒绝：`E-HKT-UNSUPPORTED`
- 析取事实通过分情况证明参与 LP；多不等式可做 Farkas 风格线性组合
- 目标先做 DNF 归一化；线性矛盾会记录显式 Farkas 乘子证书
- 整数整除矛盾（如 `2*n = 1`）单独标记为 `integer` 证书
- 多变量方程用系数 gcd 判定不可满足；有界整数系统生成逐赋值 `bounds:...` 证书
- 等式/不等目标生成方向证书；析取事实按分支生成带 `case` 标签的证书
- `@theorem` 必须证明后件；定理按自然形式注册并可通过 `∵ 形式, 前提... ∴ 结论` 调用
- 定理形式支持 alpha 等价；`[p]` 声明命题参数，`∀@p` / `∃@p` 量化命题
- 函数调用自动验证前件，并把后件与伴生命题 `f<args>` 注入上下文
- 伴生命题是结构化 `PropKind::Companion`；证明器通过 `f<args> → post` 做 modus ponens 推导后件；直接传给容器方法的 lambda 生成 `$<method>` 伴生命题
- 定理匹配会把形式绑定名应用到定理后件；结构体 `struct A(n: Nat)<n > 0>` 构造时验证并注入上文
- 策略语句：`#simp` 做字面计算并展开可见函数定义，`#ring` 做半环等式归一化，`#linarith` 要求线性证书，`#auto` 使用完整自动证明器，`#peano` 支持内置 `Nat` 与自定义 ADT 归纳，`#cases` 对 ADT / 结构体分情况，`#induct` 应用用户声明的 `∀@P` 归纳公理
- 基础算术定理库在 `stdlib/theorems.subl`；容器后件与 `$filter` 组合见 `docs/spec/CONTEXT.md`
- 单独 `∴ p` 验证当前上下文；`if[p]` / `when[p]` 在分支上下文中证明并合并共同命题
- 模式绑定支持 `_`；重复绑定、lambda 重复参数、未绑定名字、通配符误用都有专门诊断
- `Rat` 用精确分数表示；字面量、四则运算、比较与 `toStr` 都走有理运行时
- 命题支持 `∀ a, b. P` / `∃ a, b. P`；带域形式写 `∀ n. (n : Nat) → P`，`∀ n : Nat. P` 报 `E-QUANTIFIER-TYPE`；证明器做量词实例化、witness 搜索、Nat 归纳与有理线性算术
- 语法错误后解析器跳到下一个顶层声明或块内下一条语句；被跳过区间在 CST 中是 `Error` 节点
- 块内恢复后，同一函数中后续合法语句仍会被解析和检查
- 入口 `fun main(): IO[Null]`；`.subs` 脚本把顶层语句包装成 `main`

## 当前实现状态

| 里程碑 | 状态 |
|---|---|
| P0 规范汇编 | 进行中 |
| M0 管道打通 | 进行中：`hello.subl → .sir → .mjs → node` |
| M1–M8 | 已落地：见 PROGRESS.md 的勾选项 |
| 证明器：ADT 归纳/分类 | **未实现**（`induct_prove` 只认 `∀@P` schema；见 [HANDOFF.md](HANDOFF.md) §5） |
| 定理库：容器契约 | **未验证**（`stdlib/list.subl` 16 条体内 `axiom`；见 HANDOFF §4.1） |

实现细节见 [PROGRESS.md](PROGRESS.md)；上下文系统见 [CONTEXT.md](CONTEXT.md)；定理库与策略见 [THEOREMS.md](THEOREMS.md)；编译性能见 [PERF.md](PERF.md)。