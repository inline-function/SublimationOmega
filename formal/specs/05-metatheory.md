# 元理论与例子

## 1. 类型健全性

### 进度

```text
Γ ⊢ e : T  =>  e 是值 或 ∃ e'. e -> e'
```

### 保持

```text
Γ ⊢ e : T  ∧  e -> e'  =>  Γ ⊢ e' : T
```

### 多步求值

```text
Γ ⊢ e : T  ∧  e ⇓ v  =>  v : T
```

v1 形式化优先完成核心语言（基础类型、函数、元组、ADT、if/when/var/lambda）。  
trait/泛型/子类型的规则完整给出；其完整类型健全性作为扩展目标，不使用 `sorry` 隐藏。

## 2. 证明系统健全性

```text
Sound Ax -> Derives Ax Γ φ -> Valid Ax Γ φ
```

`Valid Ax Γ φ` 定义为：在满足 `Γ` 和 `Ax` 的语义模型中，`φ` 成立。

证明按 `Derives` 的最后一条规则归纳。

## 3. 算术 oracle

线性算术作为 oracle：

```text
ArithSound : forall Γ φ. Arithmetic φ -> Valid Γ φ
```

证明系统健全性定理以 `ArithSound` 为前提，不尝试在 v1 内形式化完整 Farkas 算法。

## 4. 代表例子

- `$filter` 伴生链
- `map` 长度不变
- `append` 长度
- `reverse` 累加器长度引理
- `nlist3/nlistSum` 符号展开

这些例子在 Lean 中作为 `Derives` 的实例或可证明定理给出。

## 5. 明确不做

- 证明器搜索算法完备性
- 内核级 proof term
- 真实 IO/并发运行时
- ZFC

## 6. 验收

- `lake build` 成功
- 静态语义/动态语义/上下文系统定义完整
- 核心类型健全性无 `sorry`
- 证明系统健全性无 `sorry`
- 代表例子通过
- 受信公理显式参数化