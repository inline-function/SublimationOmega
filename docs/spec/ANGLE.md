# 角度命题 `p<a, b>` / Angle propositions

## 语法 / Syntax

```subl
foundations::myMem(x, a) = True      // 旧 / old
foundations::myMem<x, a>             // 新 / new（等价 / equivalent）
```

`p<args>` 是 `p(args) = True` 的简写，仅当 `p` 是：

- 单态（`type_params` 为空），
- 无前后件（`pre` / `post` 为空），
- 返回 `Bool`，
- 实参个数与形参一致。

否则仍按原语义处理（`def` 别名 → `Custom` 原子）。

## 实现 / Implementation

1. **解析**：`parser.rs::parse_custom_prop_inner` 解析 `name<args>`（要求名字与 `<` 相邻），
   生成 `PropAst::Custom`。
2. **降级（完整签名时）**：`lower.rs` 中 `PropAst::Custom` 分支把符合条件的
   自定义命题直接降级为 `Rel(Eq, App(f, args), True)`，因此证明器看到的是原始原子。
   函数名经 `resolve_term_name` 规范化（`::` 与 `.` 等价），保证跨模块书写的同一符号
   得到同一个常量名。
3. **降级（签名未就绪时）**：签名收集阶段先降级的命题会保留 `Custom`；
   `desugar_angle_prop` 会在所有检查点重新规范化：
   - 目标义务 `check_obligation`
   - 策略语句 `#inst/#apply/#decide/...`
   - 定理前件（作为事实安装时）
   - 调用点的前件检查
   - `when[...]` 条件与分支条件
   - `∃ x = v . ...` 见证体
   - `@theorem` 发布的事实（结论 + 前件）
   - 各函数的伴随事实（前后件）

## 验证 / Evidence

```text
target/ang1（zfc + 角度写法）：exit = 0
target/lib2（9 条常用集合定理，全角度写法）：exit = 0, 2235 ms
target/real1（真实 foundations/set/common.subl，14 条定理）：exit = 0

foundations/set/lemmas.subl 转换：45 处
  target/mini2：set/lemmas.subl = 0，set/common.subl = 0，recur.subl = 0
  假命题门禁 target/sprobe：exit = 1（假命题仍被拒绝）

foundations/recur.subl 转换：921 处
  验证在 target/recurdev 中进行（较慢，见下）
```

## 已知限制 / Known limits

- 转换工具 `tools/angle_convert.py` 只转换白名单谓词
  （`myMem`、`mySubset`、`myFunctional`、`myInductive` 等），其余 `p(...) = True`
  保持不变，可逐步扩充。
- `= False`、`p(...) = q(...)` 不在转换范围内。
- `Null<p<args> = False>` **不能**这样写：`Null<…>` 的类型实参位置在解析完
  `p<args>` 后直接要求 `>`，无法再接 `= False`。需要写成
  `Null<p(args) = False>`（即 `= False` 保持旧写法）。
- 若自定义命题的实参不是项（例如命题参数），仍会报 `E-CANNOT-PROVE`。

## 新增：`∈` 与 `¬<p>` / Membership and angle negation

### `¬<p>`

- 规范写法：`¬<p>`（命题用尖括号）。
- 兼容：`¬(p)`、`¬P` 仍然接受（同一个 `PropAst::Not`）。
- 解析：`parser.rs::parse_prop_not` 在 `¬` 之后遇到 `<` 时走 `parse_angle_prop`。

```subl
null<¬<(c = 0)>>      // 规范
```

### `∈`

- 语法：`x ∈ a`，两侧都是**项**（不是命题）。
- 按容器类型降级：
  - `List[T]` → `listMem(x, a) = True`
  - 其它（`Set` 等）→ `myMem(x, a) = True`
- 类型推断：局部变量或函数返回值。签名阶段成员函数可能还没登记，此时先降级为
  `∈list` / `∈set` 标记，等签名表完整后由 `desugar_angle_prop` 解析（与 `p<args>`
  是同一套“延迟解析”机制）。
- `stdlib/list.subl` 已补 `listMem`，`filter`/`map` 的成员关系后件因此重新可解析
  （此前整个 `stdlib/list.subl` 因 `∈` 报 `E-PARSE-EXPECTED-RPAREN`）。

### 限制 / Limits

- `≠`（`RelOp::Ne`）与 `¬(x = y)`（`Not(Rel(Eq))`）现在**互通**（`inst_prove` 双向归一化；
  实测 `target/opprobe2` exit 0）。
- `≠` 与表达式层的 `!=` 之间仍缺一步：`fun p(x: Nat): Bool = x != 0` 的谓词体在
  命题侧是 `Cmp{Ne}` 项，需要 `(a ≠ b) = True` 归一化后才能与 `Rel{Ne}` 直接对撞。
- **高阶替换缺口**：`filter` 的后件里 `keep<e>` 是伴生命题（`PropKind::Companion`），
  而 `subst_prop_with` 只替换参数项、不替换伴生命题的名字
  （`prove.rs:4396`）。所以在调用点把 `keep` 实参化成 lambda/named 函数后，
  `keep<e>` 仍然是原来的名字，`∀e. e ∈ $ → keep<e>` 无法推出 `c ≠ 0`。
  这就是 `∀c. c ∈ xs.filter { $ != 0 } → c ≠ 0` 目前证不出来的直接原因。

### 伴生命题与函数相等 / Companions and function equality

要求：**两个函数值相同，则它们的伴生命题等价。** 当前实现分三层：

1. **具名函数**：`f<args>` 直接降级为 `f(args) = True`（`lower.rs::PropAst::Custom`）。
   两个函数体相同的具名函数，经过 δ-展开后得到同一个原子，因此伴生命题互通。

   ```subl
   fun p(x: Nat): Bool = x != 0
   fun q(x: Nat): Bool = x != 0
   @theorem fun companionsAgree(x: Nat)<(x : Nat) ∧ p<x>>: Null<q<x>> { #decide[q<x>] }
   ```
   `target/comp1`：`exit = 0`（正反两个方向 + `def` 别名）。

2. **lambda 实参**：调用点把 `keep<e>` 重命名为合成的伴生命题 `$f`，并登记
   `∀x. $f<x> ↔ body(x)` 与 `∀x. $f(x) = body(x)`
   （`lower.rs::register_lambda_companion`、`rename_prop_callee`）。

3. **函数值别名**：`register_companion_alias` 登记 `new<x> ↔ old<x>`。

4. **高阶替换（P5）**：`subst_prop_with` 现在会替换 `Companion` 的名字：

   ```text
   f<x>  with f := λ it. body   →  body[it := x] = True   （β + 反射）
   f<x>  with f := 具名函数 g    →  g<x>                  （伴生改名）
   f<x>  with f := 隐式 `$` lambda → 保持原名，交给调用点重命名（`$filter`）
   ```

   实测（`target/p5probe`，exit=0）：

   ```subl
   fun requiresNonZero(f: (Nat) => Bool, x: Nat)
       <(x : Nat) ∧ f<x>>: Null<True> { #inst[True] }

   requiresNonZero({ it => it != 0 }, x)   // 显式 lambda → β → x ≠ 0
   requiresNonZero(nz, x)                  // 具名函数 → nz<x> → x ≠ 0
   ```

   隐式 lambda 不在这里替换，是为了保留 `filter10` 依赖的 `$filter` 重命名路径
   （首版替换曾让它回归，已加保护）。

调用点的后件事实现在也会把 `$` 替换成真实调用项（`subst_self(post, Some(&call_term))`），
因此后件事实说的是"这个调用结果"，而不是一个悬空的 `$`。

尚未打通：**命题里的调用**（`c ∈ xs.filter { … }`）走的是 `term_of_ast_with`，
不安装契约事实，所以拿不到 `filter` 的后件；需要让命题位置的调用复用表达式层的
调用降级（或在命题降级时补装契约事实）。

### 命题内调用（已支持）/ Calls inside propositions

现在有两处会补装契约事实：

1. **函数体里的命题**：`prop_from_ast` 先跑 `install_prop_call_facts`，把命题中的
   `Call`/`MethodCall` 按表达式降级一次（护栏：含 `$`/`self` 的命题跳过；不进入量词体；
   lambda 体内的 `$` 视为已绑定）。
2. **签名里的前件/后件**：`FunSig` 保存 `pre_ast`/`post_ast`，函数体开始、参数进入
   `locals` 之后再补跑同一次扫描（签名阶段的 `prop_of_ast` 没有 Lowerer，装不了事实）。

方法契约的伴生名也统一成**裸方法名**（`filter`，而不是 `stdlib::List::filter`），
因此事实里的 `$` 替换项与命题里的项是同一个原子。

实测：

```subl
@theorem
fun f(c: Nat, xs: List[Nat])
    <(c : Nat) ∧ (xs : List[Nat]) ∧ (c ∈ xs.filter({ $ != 0 }))>:
    Null<(c ≠ 0)> { #decide[(c ≠ 0)] }
```

```text
target/filter10 exit = 0      ← 用户的目标，已自动证明
target/filter7  exit = 1      ← 同一目标用 #inst 时仍失败（链太长，换 #decide）
```

``$` 后件形式（`List[Nat]<∀c. c ∈ $ → c ≠ 0>` + 函数体里 `xs.filter { … }`）仍失败：
命题里的 lambda 与表达式里的 lambda 在 `rename_term_with` 后可能不是同一个项，
导致后件事实与真实结果项对不上；需要把两处 lambda 的项表示统一（或在 `apply_contract`
里直接用 `term_of_ast_with` 的结果，而不是 `resolve_term`）。

为支持上述改造，`PropAst` 以及其引用的 AST 类型补了 `#[derive(Clone)]`（机械改动，
无行为变化）。

`parser.rs::parse_prop_primary` 现在接受 `{ ... }`，复用表达式层的 lambda 解析；
`term_of_ast_with` 早就有 `ExprKindAst::Lambda → Term::Lambda` 的降级。因此：

```subl
@theorem
fun lamRefl(c: Nat, xs: List[Nat])
    <(c ∈ stdlib::listFilter(xs, { $ != 0 }))>:
    Null<(c ∈ stdlib::listFilter(xs, { $ != 0 }))> { … }
```

可以解析、降级，且两处 lambda 作为 `Term::Lambda` 结构化相等（`target/filter8` exit 0）。
带命名参数的 `{ it => it != 0 }` 同样可以。