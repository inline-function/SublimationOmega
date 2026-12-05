# 上下文与伴生命题

> 本页用一个完整例子说明本语言的“上下文系统”：函数、函数值、lambda 都有伴生命题，后件通过伴生命题组合。

## 1. 基本约定

- `f()` 是函数调用表达式。
- `f<...>` 是命题；如果 `f` 是已声明函数或函数值，它就是 `f` 的伴生命题。
- 函数类型、函数参数、lambda 也携带伴生命题。
- lambda 的后件由编译器根据函数体自动推导。
- `Bool` 定义为 `True | False`，因此 `x == True` 与 `x is True` 都可用于判断。
- 量词绑定不写类型：`∀ a, b. P` / `∃ a, b. P`。带域的形式写成
  `∀ n. (n : Nat) → P`；`∀ n : Nat. P` 报 `E-QUANTIFIER-TYPE`。
- 存在见证写成 `∃a = 1, b = 1 . a = b`，在上下文中引入对应的存在命题。

## 2. `$filter` 例子

```subl
xs.filter({ $ != 0 })
```

这个 lambda 的隐式参数是 `$`（内部可视为 `e`）：

```text
$filter(e) = (e != 0)
```

### 2.1 `!=` 的后件

```text
(a != b) is True → a ≠ b
```

### 2.2 lambda 的后件

编译器从 `!=` 的后件推导出 `$filter` 的后件：

```text
($filter(e) is True) → (e ≠ 0)
```

也就是：

```text
((e != 0) is True) → (e ≠ 0)
```

同时生成 `$filter` 的伴生命题 `$filter<e>` 和自然命题：

```text
∀ e. $filter<e> → (((e != 0) is True) → (e ≠ 0))
```

### 2.3 filter 的后件

```text
∀ e. (e ∈ $) ↔ f<e>
∀ e. (e ∈ $) ↔ (f(e) is True)
```

调用 `list.filter($filter, xs)` 时，`f = $filter`。

### 2.4 推导

```text
e ∈ $                                  // 假设 e 在 filter 结果里
⇒ f<e>                                 // filter 后件
⇒ $filter<e>                           // f = $filter
⇒ ((e != 0) is True) → (e ≠ 0)         // $filter 的自然伴生命题

e ∈ $
⇒ f(e) is True                         // filter 的另一条后件
⇒ $filter(e) is True                   // f = $filter
⇒ (e != 0) is True                     // $filter(e) = (e != 0)

⇒ e ≠ 0                                // modus ponens
```

结论：`filter` 结果中的每个元素都满足谓词，且可以继续使用 lambda 的后件。

## 3. 一般规则

对函数值 `f`：

```text
伴生命题：f<args>
自然命题：∀ args. f<args> → post_f(args, f(args))
```

对 Bool 返回值的函数值，还有桥接：

```text
f<args> ↔ (f(args) is True)
```

对已声明函数，伴生命题在定义处注册；对参数和 lambda，伴生命题由类型/调用点/lambda 推导生成。

## 4. 容器后件

容器函数应该尽量携带成员关系后件：

```subl
fun List[T].filter(p: (T) => Bool): List[T]<
    ∀ e. (e ∈ $) → (e ∈ self),
    ∀ e. (e ∈ self) → ((e ∈ $) ↔ (p(e) is True)),
    ∀ e. (e ∈ $) ↔ p<e>
>

fun List[T].map[U](f: (T) => U): List[U]<
    ∀ x. (x ∈ self) → (f(x) ∈ $),
    ∀ y. (y ∈ $) → (∃ x. (x ∈ self) ∧ (f(x) = y)),
    ∀ y. (y ∈ $) ↔ (∃ x. (x ∈ self) ∧ (f(x) = y))
>

fun List[T].append(other: List[T]): List[T]<
    ∀ e. (e ∈ $) ↔ ((e ∈ self) ∨ (e ∈ other))
>

fun List[T].reverse(): List[T]<
    ∀ e. (e ∈ $) ↔ (e ∈ self)
>
```

这些后件中，部分目前难以自动证明；实现里可以先在函数体用 `axiom` 断言，等证明器增强后再替换为真正的证明。

## 5. 当前实现状态

- 已声明函数/扩展函数的 `Companion` 与调用点后件注入已存在；表达式函数体的
  后件检查可以看到调用点注入的事实。
- 容器函数已经携带成员关系/长度后件，函数体内用 `axiom` 断言暂时不可自动证明
  的条目。
- 无类型量词、带域前件的 `∀ n. (n : Nat) → P`、存在见证语句和 `Bool = True | False`
  的接口都已落地。
- 直接传给容器方法的 lambda 会自动命名为 `$<method>`（如 `$filter`），并生成
  形如 `∀ x. $filter<x> → body(x)` 的伴生命题；实现示例见
  `examples/proofs/context-filter`。
- 更一般的谓词桥接、任意 lambda 的自动命名与完整后件推导仍是后续增强项。