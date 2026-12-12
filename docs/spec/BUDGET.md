# 预算、进度流与 `@diverges`

## 1. 证明预算是可配置的

优先级（高 → 低）：

```text
check --budget-ms <ms> --steps <n>     # 命令行（只锁定给出的字段）
SUBL_PROOF_BUDGET_MS / SUBL_PROOF_STEPS # 环境变量
.settings: budget <ms> / steps <n>      # 工程级
默认: 8000 ms / 200000 步
```

实测：

```text
target/budget1/.settings  budget 20000 / steps 500000
  check --progress        → budget=20000ms steps=500000
  check --progress --budget-ms 3000
                          → budget=3000ms  steps=500000   （只覆盖给出的字段）
```

注意：**预算不是"5 步前向链"失败的原因**。实测一个 5 步链
（`p1→p2→p3→p4→p5→q`）在默认 8 秒预算下 207ms 就通过；真正失败的是
(a) 需要特定匹配形状的目标（如子集消去）、(b) 病态递归（`¬` 目标来回归一）。
放大预算只能救 (a) 里"差一点"的情况。

## 2. 进度流（`--progress`）

行协议，stderr，一行一个事件，供 TUI/GUI 消费：

```text
[progress] start        budget=8000ms steps=200000
[progress] project      2 files budget=8000ms steps=200000
[progress] fn           foundations.set.subsetRefl
[progress] obligation   Postcondition custom
[progress] fn-done      foundations.set.subsetRefl 262ms errors=0
[progress] obligation-fail Postcondition 8001ms rel
[progress] diverges     stdlib.io.forever
```

字段固定为 `tag \t detail`，标签目前有：
`start project fn fn-done obligation obligation-ok obligation-fail diverges`。

## 3. 实时视图（TUI v0）

```powershell
powershell -File tools/watch.ps1 target\mini2
powershell -File tools/watch.ps1 foundations --budget-ms 60000 --steps 2000000
```

它消费上面的流，在同一行显示当前函数与耗时，完成的函数滚动成日志，
失败义务标红，最后给出汇总。换成 ratatui/web GUI 只需换渲染器，事件协议不变。

## 4. `@diverges`（非终止函数）

```subl
@diverges
fun loopIO(n: Nat): IO[Null] = if (n == 0) loopIO(n) else loopIO(n)

fun countdown(n: Nat): Nat = if (n == 0) 0 else countdown(n - 1)  // 仍然要求结构递减
```

规则：

- 标了 `@diverges` 的函数**跳过结构递归检查**（可以写无限循环）；
- 纯函数（未标注）**调用** `@diverges` 函数会报
  `E-DIVERGES-CALLED-FROM-PURE`，需要给调用方也加标注或把循环移到 IO 层；
- 审计：`subl-frontend diverges <project>` 列出所有非终止函数。

实测：

```text
target/div1  exit=0，diverges: 1（loopIO）
target/div2  exit=1，E-DIVERGES-CALLED-FROM-PURE（callIt → loopIO）
```

设计意图：**命题只对 total 的纯函数负责**；可能不终止的代码必须显式标注、可枚举、可审计。

## 5. IO 循环组合子（`stdlib/io.subl`）

```subl
fun repeatIO(n: Nat, step: IO[Null]): IO[Null]          // 结构递归，total
@diverges fun forever(step: IO[Null]): IO[Null]          // 无限
@diverges fun whileIO[A](init: A, cond: (A) => Bool, step: (A) => IO[A]): IO[A]
```

用 `var unit <- step` 而不是 `do { step; … }` 的顺序写法，保证每次迭代由 `bind`
惰性构造下一步（否则严格求值会在构造阶段无限递归）。

```text
subl-frontend diverges stdlib   →  stdlib/io.subl:diverges#forever
                                   stdlib/io.subl:diverges#whileIO
```

## 6. IO 契约策略（T3，不做强制）

约定：**`IO[A]` 只写前置条件 `<pre>`，不写后件**。
原因：后件里的 `$` 目前绑定的是 IO 值本身，而不是“正常返回时的结果”，
写后件会给出虚假的安全感。

不做强制限制（避免破坏已有程序）；用一次性审计命令检查：

```powershell
subl-frontend io-contracts <project>   # 列出带后件的 IO 函数
```

当前实测：`io-postconditions: 0`（probe 与 `foundations` 都是 0），
即这条策略今天对现有代码是 no-op。