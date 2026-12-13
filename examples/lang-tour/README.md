# lang-tour

语言现状速览（single-expression 语法）。一条链路验证：
`check` → `emit` → `subl-backend-js build` → `node`。

```sh
../../target/release/subl-frontend check .
../../target/release/subl-frontend emit -o /tmp/pkg.sir .
../../target/release/subl-backend-js build /tmp/pkg.sir --out /tmp/out
node /tmp/out/main.mjs
```

覆盖：前置/后置契约、定义等式、受约束结构体、联合类型 + `is` 窄化、
类型级联合注解（`Nat | Str`）、绑定块（`{ a = .., b = .. => .. }`）、
容器契约桥（filter 成员资格）、`@theorem` 注册、三段式 `∵ F | 证据 ∴ 结论`、
trait 见证分发、存在消去块（`{ ∃x. P => Q }`）、`do` IO 块。
