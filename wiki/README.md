# Sublimation Omega Wiki

**中文** | [English](en/README.md)

Sublimation Omega 是一门“把保证写进代码，由编译器检查”的语言。源码先被编译成二进制 IR（`.sir`），再由后端生成可运行的 JavaScript。

Sublimation Omega is a language where guarantees live in the source and are checked by the compiler. Source is compiled to a binary IR (`.sir`), then a backend emits runnable JavaScript.

---

## 中文入口

- [中文 Wiki](zh/README.md)
- 第一次接触：从 [快速开始](zh/getting-started.md) 开始，然后读 [基本语法](zh/language/basics.md)。
- 想确认“某个特性到底能不能用”：看 [当前限制](zh/guides/limitations.md)。

## English entry

- [English Wiki](en/README.md)
- New to the language? Start with [Getting started](en/getting-started.md), then [Basics](en/language/basics.md).
- For measured unsupported features, see [Current limitations](en/guides/limitations.md).

---

## 目录结构 / Layout

```text
wiki/
├─ README.md                 # this page
├─ zh/                       # 中文
│  ├─ README.md
│  ├─ getting-started.md
│  ├─ language/
│  │  ├─ basics.md
│  │  ├─ functions.md
│  │  ├─ types.md
│  │  ├─ pattern-matching.md
│  │  ├─ traits.md
│  │  ├─ contracts.md
│  │  ├─ proofs.md
│  │  ├─ modules.md
│  │  └─ effects.md
│  ├─ guides/
│  │  ├─ standard-library.md
│  │  ├─ errors.md
│  │  └─ limitations.md
│  └─ tools/
│     ├─ cli.md
│     └─ examples.md
└─ en/                       # English, same structure
```

## 验证说明 / Verification

本 wiki 于 **2026-12-07** 在仓库当前代码上实测：

- 用 `cargo run -q -p subl-frontend -- check` 检查类型、契约、证明与诊断。
- 用 `cargo run -q -p subl-frontend -- emit` + `cargo run -q -p subl-backend-js -- build` + `node` 运行程序。
- 探针放在 `target/wiki-verify/`（已被 git 忽略）。

`docs/` 中的旧说明可能过时；发生冲突时，本 wiki 以当前编译器的实际行为为准。每页末尾都给出该页示例的探针和验证命令。

All complete examples were compiled and run against the current compiler on **2026-12-07**; inline fragments are excerpts from those probes. Where old `docs/` disagree with the compiler, this wiki follows the compiler.

## 发布到 GitHub Wiki / Publishing

`wiki/` 是唯一源文件。同步到 GitHub Wiki：

```powershell
git clone https://github.com/inline-function/SublimationOmega.wiki.git target/github-wiki  # 首次
node scripts/sync-github-wiki.js
git -C target/github-wiki add -A
git -C target/github-wiki commit -m "Sync wiki"
git -C target/github-wiki push
```

脚本把 `zh/...` / `en/...` 映射成 `zh-...` / `en-...` 页面，并生成 `Home.md`、`_Sidebar.md` 和 `_Footer.md`；页面内的相对链接会自动改写。

`wiki/` is the single source. To publish, run the commands above from the repository root. The script maps `zh/...` and `en/...` to `zh-...` / `en-...` pages, generates `Home.md`, `_Sidebar.md`, `_Footer.md`, and rewrites relative links.
