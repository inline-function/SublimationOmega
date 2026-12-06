// Generate GitHub wiki pages from wiki/ (run with Node).
//
// Usage (from the repository root):
//   git clone https://github.com/inline-function/SublimationOmega.wiki.git target/github-wiki
//   node scripts/sync-github-wiki.js
//   git -C target/github-wiki add -A
//   git -C target/github-wiki commit -m "Sync wiki"
//   git -C target/github-wiki push
//
// Page names are derived by joining the path under wiki/ with hyphens, so
// `zh/language/basics.md` becomes `zh-language-basics`; `README.md` becomes
// `Home`, and `zh/README.md` becomes `zh`. Links are rewritten accordingly.
const fs = require('fs');
const path = require('path');

const root = process.cwd();
const wikiDir = path.join(root, 'wiki');
const outDir = path.join(root, 'target', 'github-wiki');
const repoBase = 'https://github.com/inline-function/SublimationOmega';

function walk(dir) {
  let files = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files = files.concat(walk(full));
    else if (entry.name.endsWith('.md')) files.push(full);
  }
  return files;
}

function toPosix(p) {
  return p.split(path.sep).join('/');
}

function pageName(rel) {
  let key = rel.replace(/\.md$/, '');
  if (key === 'README') return 'Home';
  if (key.endsWith('/README')) key = key.slice(0, -'/README'.length);
  return key.split('/').join('-');
}

const sourceFiles = walk(wikiDir);
const pages = new Map();
for (const full of sourceFiles) {
  const rel = toPosix(path.relative(wikiDir, full));
  pages.set(rel, pageName(rel));
}

const validKeys = new Set(['']);
for (const rel of pages.keys()) {
  let key = rel.replace(/\.md$/, '');
  if (key === 'README') key = '';
  else if (key.endsWith('/README')) key = key.slice(0, -'/README'.length);
  validKeys.add(key);
}

function repoUrl(repoRel, fragment) {
  const clean = repoRel.replace(/\/+$/, '');
  const isTree = repoRel.endsWith('/') || !/\.[A-Za-z0-9]+$/.test(clean);
  const kind = isTree ? 'tree' : 'blob';
  return `${repoBase}/${kind}/master/${clean}${fragment}`;
}

function rewriteLinks(content, rel) {
  const srcDir = path.posix.dirname(rel);
  const lines = content.split(/\r?\n/);
  let inFence = false;
  const unresolved = [];
  const result = lines.map((line) => {
    if (/^\s*(```|~~~)/.test(line)) {
      inFence = !inFence;
      return line;
    }
    if (inFence) return line;
    return line.replace(/\]\(([^)\s]+)\)/g, (whole, target) => {
      if (/^(https?:|mailto:|#)/.test(target)) return whole;
      const hashIndex = target.indexOf('#');
      const rawPath = hashIndex >= 0 ? target.slice(0, hashIndex) : target;
      const fragment = hashIndex >= 0 ? target.slice(hashIndex) : '';
      if (!rawPath) return whole;
      let resolved = path.posix.normalize(path.posix.join(srcDir, rawPath));
      if (resolved === '..' || resolved.startsWith('../')) {
        const repoRel = resolved.replace(/^(\.\.\/)+/, '');
        return `](${repoUrl(repoRel, fragment)})`;
      }
      if (resolved.endsWith('/')) resolved = resolved.slice(0, -1);
      let key = resolved.replace(/\.md$/, '');
      if (key === 'README' || key === '') key = '';
      else if (key.endsWith('/README')) key = key.slice(0, -'/README'.length);
      const name = key === '' ? 'Home' : key.split('/').join('-');
      if (!validKeys.has(key)) unresolved.push(target);
      return `](${name}${fragment})`;
    });
  });
  return { content: result.join('\n'), unresolved };
}

fs.mkdirSync(outDir, { recursive: true });
for (const entry of fs.readdirSync(outDir)) {
  if (entry !== '.git' && entry.endsWith('.md')) {
    fs.unlinkSync(path.join(outDir, entry));
  }
}

const allUnresolved = [];
for (const full of sourceFiles) {
  const rel = toPosix(path.relative(wikiDir, full));
  const source = fs.readFileSync(full, 'utf8');
  const { content, unresolved } = rewriteLinks(source, rel);
  for (const target of unresolved) allUnresolved.push(`${rel}: ${target}`);
  fs.writeFileSync(path.join(outDir, `${pages.get(rel)}.md`), content, 'utf8');
}

const sidebar = `## 中文

- [首页](zh)
- [快速开始](zh-getting-started)
- [基本语法](zh-language-basics)
- [函数](zh-language-functions)
- [类型](zh-language-types)
- [模式匹配](zh-language-pattern-matching)
- [trait 与扩展函数](zh-language-traits)
- [契约](zh-language-contracts)
- [证明语句](zh-language-proofs)
- [模块](zh-language-modules)
- [IO 与 do](zh-language-effects)
- [标准库](zh-guides-standard-library)
- [常见错误](zh-guides-errors)
- [当前限制](zh-guides-limitations)
- [命令行工具](zh-tools-cli)
- [示例](zh-tools-examples)

## English

- [Home](en)
- [Getting started](en-getting-started)
- [Basics](en-language-basics)
- [Functions](en-language-functions)
- [Types](en-language-types)
- [Pattern matching](en-language-pattern-matching)
- [Traits and extensions](en-language-traits)
- [Contracts](en-language-contracts)
- [Proof statements](en-language-proofs)
- [Modules](en-language-modules)
- [IO and do](en-language-effects)
- [Standard library](en-guides-standard-library)
- [Common errors](en-guides-errors)
- [Current limitations](en-guides-limitations)
- [Command-line tools](en-tools-cli)
- [Examples](en-tools-examples)

---

- [Repository](https://github.com/inline-function/SublimationOmega)
`;
fs.writeFileSync(path.join(outDir, '_Sidebar.md'), sidebar, 'utf8');

const footer = `---\n\nGenerated from [\`wiki/\`](${repoBase}/tree/master/wiki) in the repository. Edit the Markdown there and re-sync.`;
fs.writeFileSync(path.join(outDir, '_Footer.md'), footer, 'utf8');

if (allUnresolved.length > 0) {
  console.error('Unresolved links:');
  for (const line of allUnresolved) console.error('  ' + line);
  process.exitCode = 1;
} else {
  console.log(`Generated ${sourceFiles.length} pages in ${outDir}`);
}