# conformance 用例

每个用例一个目录：

```
cases/<name>/
├─ main.subl
├─ expect/stdout.txt        # 期望 stdout（精确匹配，含结尾换行）
├─ expect/diagnostics.txt   # 期望的错误码，每行一个；空文件表示应编译通过
└─ out/                     # 测试运行时生成，已忽略
```

运行：

```powershell
cargo test -p subl-backend-js --test conformance
```

约定：

- `diagnostics.txt` 只比较 `Severity::Error` 的错误码，顺序按产生顺序
- 只要出现错误，就不执行后端，只比对诊断
- `stdout.txt` 必须与 `node` 的实际输出逐字节一致