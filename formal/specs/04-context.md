# 上下文系统

## 1. 前置条件与后置条件

函数契约：

```text
f : (T*)<pre> => U<post>
```

- `pre`：调用前必须成立。
- `post`：调用后成立，其中 `$` 是返回值。
- `$n` 是第 n 个参数的内联引用。

调用规则：

```text
Γ ⊢ pre[arg*]
Γ ⊢ f(arg*) : U<post>
--------------------------------
Γ ⊢ f(arg*) : U
```

并把 `post[arg*, $ := f(arg*)]` 加入上下文。

## 2. 伴生命题

对函数值 `f`：

```text
f<args>
```

表示 `f(args)` 满足其契约。

已声明函数：

```text
f<args> -> post[args, $ := f(args)]
```

函数值/参数/lambda 也携带伴生命题。

## 3. 匿名函数伴生名

直接传给容器方法的 lambda 生成：

```text
$<method>
```

例如：

```subl
xs.filter({ $ != 0 })
```

生成：

```text
$filter<e> ↔ (e != 0)
$filter(e) = (e != 0)
```

## 4. 谓词桥

Bool 返回值函数值：

```text
f<args> ↔ (f(args) = True)
```

仅对无后件的 Bool 函数成立。

## 5. 别名

```text
var g = f
```

生成：

```text
g<x> ↔ f<x>
```

## 6. lambda 定义等式

```text
$filter(e) = body(e)
```

用于 beta/等式替换。

## 7. 可证关系

```text
Derives Ax Γ φ
```

规则包括：

- 假设与精确事实
- 蕴含消去
- 合取/析取
- `∀` 实例化（保留域前提）
- `∃` witness
- `↔` 双向
- 等式重写/定义展开
- Nat 归纳
- ADT 归纳
- `if` 条件分情况
- 线性算术原子
- 受信公理

## 8. 受信公理

```text
axiom φ
```

把 `φ` 加入 `Ax`。可证关系中的公理规则：

```text
φ ∈ Ax
--------------
Derives Ax Γ φ
```

## 9. 证明系统健全性

```text
Sound Ax -> Derives Ax Γ φ -> Valid Ax Γ φ
```

`Sound Ax` 表示 `Ax` 中的命题在语义上成立。

## 10. 容器后件

- `filter`：成员关系、谓词满足、长度不增。
- `map`：正向成员关系、长度不变；反向存在性作为可选扩展。
- `append`：两侧成员关系、长度相加。
- `reverse`：成员关系、长度不变。
- `take` / `drop`：成员关系、长度约束。

成员关系 `∈` 的语义由 stdlib 受信公理给出；长度类后件可由证明关系证明。