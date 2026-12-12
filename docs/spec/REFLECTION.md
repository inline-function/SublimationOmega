# Bool 反射层 / Bool reflection

## 问题 / Problem

同一件事有两种表示，之前没有桥：

| 写法 | 表示 |
|---|---|
| 表达式 `x != 0` | `Term::Cmp { op: Ne, lhs: x, rhs: 0 }`（项，类型 `Bool`） |
| 命题 `x ≠ 0` | `PropKind::Rel { op: Ne, … }` |
| 把表达式当命题 `(x != 0) = True` | `Rel { op: Eq, lhs: Cmp{…}, rhs: Bool(true) }` |

`prop_of_bool_ast` 只把**语法上直接是**比较/`&&`/`||` 的 lambda 体翻成命题；
其它形状（调用、`if`、`!`）退化成无含义的 `Atom("cond<位置>")`。
所以 lambda 的伴生后件在非比较体上是空的，`(x != 0) = True` 也推不出 `x ≠ 0`。

## 规则 / Rules

定义 `⟦e⟧`（`e` 的命题含义，`e : Bool`）：

```text
⟦e⟧ ≜ (e = True)

⟦a = b⟧ ↔ a = b        ⟦a ≠ b⟧ ↔ a ≠ b
⟦a < b⟧ ↔ a < b        ⟦a ≤ b⟧ ↔ a ≤ b
⟦a > b⟧ ↔ a > b        ⟦a ≥ b⟧ ↔ a ≥ b
⟦True⟧  ↔ True         ⟦False⟧ ↔ False
⟦if c then t else f⟧ ↔ (⟦c⟧ → ⟦t⟧) ∧ (¬⟦c⟧ → ⟦f⟧)
⟦f(a…)⟧ ↔ f<a…>        （Bool 函数：已有的 `p<args>` 桥）
```

`(e = False)` 反射为 `¬⟦e⟧`。

## 实现 / Implementation

### 1. 编译期生成伴生事实（推荐路径）

对每个 `fun f(...) : Bool = <bool 表达式>`，除定义等式 `∀…. f(…) = body` 之外，
再发布两条**编译器生成**的伴生事实：

```text
∀…. (f(…) = True) → ⟦body⟧
∀…. ⟦body⟧ → (f(…) = True)
```

于是 lambda / 谓词的后件在**证明时不需要搜索定义等式**：

```subl
fun nz(x: Nat): Bool = x != 0
// 生成: ∀x. nz(x) = True → x ≠ 0
@theorem fun t(x: Nat)<(x : Nat) ∧ (nz(x) = True)>: Null<(x ≠ 0)> { #inst[(x ≠ 0)] }
```

### 2. 降级：`prop_of_bool_ast`

- `!p` → `Not ⟦p⟧`；
- `if c then t else f` → 分支为字面量时化简（`if c then False else True` → `¬⟦c⟧`），
  否则 `(⟦c⟧ → ⟦t⟧) ∧ (¬⟦c⟧ → ⟦f⟧)`；
- 其它未知形状 → `Rel { Eq, term_of_ast(ast), Bool(true) }`（不再是 `cond<位置>` 原子）。

### 3. 证明器（只加不改）

- `reflect_bool_equality`：目标/事实的 `(t = True)` / `(t = False)` 反射成 `⟦t⟧` / `¬⟦t⟧`；
- 目标 `a ≠ b` 归一成 `¬(a = b)`（单向，避免来回振荡）；
- 事实 `a ≠ b` 额外补一份 `¬(a = b)` 副本；
- 目标 `¬P` 可以由"结论为 `¬P` 或 `P ≠ Q` 的量化事实"关闭（前提仍需证明）。

### 3. 纯增强保证 / Additive-only guarantee

```text
不重写已存的 facts / goals      （只追加匹配路径）
不删除任何事实                    （原形状继续可用）
不新增公理                        （反射是定义等价）
```

因此“以前能证的命题仍然能证”（性能可能变慢，由门禁兜底）。

## 验证 / Evidence

```text
target/reflect2   r1 nz(x) = True ⊢ x ≠ 0            （!= 体，#inst）
                  r2 x ≠ 0 ⊢ nz(x) = True            （反向）
                  r3 pos(x) = True ⊢ x ≠ 0           （if 体，#decide）
                  r4 nz2(x) = True ⊢ x ≠ 0           （! 体，#inst）
                  r5 同 r1，#decide
target/filter10   c ∈ xs.filter{ $ != 0 } ⊢ c ≠ 0    （回归）
target/comp1      伴生等价（回归）
```

回归语料：`tools/golden.ps1`（纯增强判据：exit code / 错误数 / 按文件归因都不增加）。

首轮结果（13 个工程，语义比较忽略耗时）：

```text
before: target\reflect2  exit=1 errors=9
after : target\reflect2  exit=0 errors=0
其余 12 个工程 exit / errors / 归因完全一致
```

即：**唯一的语义变化是新增能力**，没有任何已证命题失效。