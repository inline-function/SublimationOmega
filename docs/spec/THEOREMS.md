# 定理库与策略

## 1. 基础算术

挂载 `stdlib` 后可用 `stdlib/theorems.subl` 中的定理。它们是真正的
`@theorem` 声明，后件由内建算术归一化自动证明：

- `addComm(a, b)`：`a + b = b + a`
- `addAssoc(a, b, c)`：`a + b + c = a + (b + c)`
- `addZero(a)`：`a + 0 = a`
- `mulOne(a)`：`a * 1 = a`
- `mulZero(a)`：`a * 0 = 0`

使用形式：

```subl
∵ ∀ a. (a : Nat) → ∀ b. (b : Nat) → a + b = b + a,
  a : Nat, b : Nat
∴ a + b = b + a
```

乘法的交换律与结合律目前不保证由算术归一化自动证明；需要时在具体文件中
用 `axiom` 或补证明器支持。

## 2. 容器定理

容器函数本身携带后件，可直接在证明中使用：

- `List.filter`：结果元素属于原列表；结果元素满足谓词；长度不增加。
- `List.map`：原列表元素映射后仍在结果中；长度不变。
- `List.append`：两侧元素都在结果中；长度相加。
- `List.reverse`：成员关系不变。
- `List.take` / `List.drop`：结果元素属于原列表；长度不增加。

部分后件目前在函数体内用 `axiom` 断言，接口已经稳定。完整例子见
[CONTEXT.md](CONTEXT.md) 与 `examples/proofs/context-filter`。

## 3. 策略

- `#simp[p]`：封闭项化简。
- `#ring[p]`：快速半环等式归一化。
- `#linarith[p]`：线性算术证书。
- `#auto[p]`：完整自动证明器。
- `#peano[p]`：薄封装，复用自动证明器与 Nat 归纳。

## 4. 暂缓项

ZFC 形式化暂缓；当前只维护与实现直接相关的基础算术和容器定理。