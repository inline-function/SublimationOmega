'use strict';

const fs = require('fs');
const path = require('path');
const { renderMarkdown, codeBlock } = require('./lib/markdown');
const { highlightCode } = require('./lib/highlight');
const { loadWiki } = require('./lib/wiki');
const { loadExamples } = require('./lib/examples');
const { icon } = require('./lib/icons');
const layout = require('./lib/site-layout');

const { esc, window: pixelWindow, tag, cartIcon } = layout;

const ROOT = process.cwd();
const OUT = path.join(ROOT, 'site', 'dist');
const ORIGIN = process.env.SITE_ORIGIN || 'https://inline-function.github.io';
const BASE = (() => {
  let value = process.env.SITE_BASE || '/';
  if (!value.startsWith('/')) value = `/${value}`;
  if (!value.endsWith('/')) value = `${value}/`;
  return value;
})();

function write(rel, content) {
  const file = path.join(OUT, rel);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content, 'utf8');
}

function codeLines(code, lang = 'subl') {
  return highlightCode(code, lang)
    .split('\n')
    .map((line) => `<span class="line">${line || '&#8203;'}</span>`)
    .join('');
}

function bi(tagName, zh, en, className = '') {
  const cls = className ? ` ${className}` : '';
  return `<${tagName} class="lang lang-zh${cls}">${zh}</${tagName}><${tagName} class="lang lang-en${cls}">${en}</${tagName}>`;
}

function biSection(kicker, titleZh, titleEn, leadZh, leadEn) {
  return `<div class="section-head">
<div class="section-kicker">${kicker}</div>
${bi('h2', titleZh, titleEn, 'section-title')}
${bi('p', leadZh, leadEn, 'section-lead')}
</div>`;
}

function terminal(lines, title = 'terminal') {
  const body = lines
    .map((line, index) => {
      const kind = line.startsWith('$') ? 'cmd' : line.startsWith('✓') ? 'ok' : line.startsWith('!') ? 'err' : 'out';
      return `<div class="term-line term-${kind}" style="--i:${index}">${esc(line)}</div>`;
    })
    .join('');
  return pixelWindow(title, `<div class="terminal">${body}<div class="term-line term-cursor" style="--i:${lines.length}"><span class="prompt">$</span><span class="cursor" aria-hidden="true"></span></div></div>`);
}

function proofPanel() {
  return pixelWindow(
    'proof state',
    `<div class="proof-panel">
<div class="proof-row"><span class="proof-key">function</span><span class="proof-val">inc</span></div>
<div class="proof-row"><span class="proof-key">goal</span><span class="proof-val goal">n + 1 &gt; n</span><span class="badge badge-ok">✓ PROVED</span></div>
<div class="proof-row"><span class="proof-key">context</span><span class="proof-val">n : Nat</span></div>
<div class="proof-row"><span class="proof-key">locals</span><span class="proof-val">n : Nat</span></div>
<div class="proof-foot"><span class="status-dot"></span> LSP v2 · interactive proof context</div>
</div>`,
  );
}

function callSitePanel() {
  return pixelWindow(
    'contract check',
    `<div class="proof-panel">
<div class="proof-row"><span class="proof-key">function</span><span class="proof-val">main</span></div>
<div class="proof-row"><span class="proof-key">goal</span><span class="proof-val goal">2 != 0</span><span class="badge badge-ok">✓ PROVED</span></div>
<div class="proof-row"><span class="proof-key">call</span><span class="proof-val">safeDiv(10, 2)</span></div>
<div class="proof-row"><span class="proof-key">context</span><span class="proof-val">stdlib mounted</span></div>
<div class="proof-foot"><span class="status-dot"></span> compiler · call-site precondition discharged</div>
</div>`,
  );
}

function featureCard(iconName, titleZh, titleEn, bodyZh, bodyEn) {
  return `<article class="feature-card">
<span class="feature-icon">${icon(iconName, 32)}</span>
${bi('h3', titleZh, titleEn, 'feature-title')}
${bi('p', bodyZh, bodyEn, 'feature-body')}
</article>`;
}

function exampleCard(item) {
  const descriptionZh = esc(item.descriptionZh.replace(/`/g, ''));
  const descriptionEn = esc(item.description.replace(/`/g, ''));
  return `<a class="cartridge" href="${item.route}" data-tags="${item.tags.join(' ')}">
<div class="cart-top"><span class="cart-notch" aria-hidden="true"></span><span class="cart-label">${item.rich ? 'RICH' : 'DEMO'}</span></div>
${cartIcon(item.icon, 56)}
<h3 class="cart-title">${esc(item.name)}</h3>
<p class="cart-desc lang lang-zh">${descriptionZh}</p>
<p class="cart-desc lang lang-en">${descriptionEn}</p>
<div class="cart-tags">${item.tags.map(tag).join('')}</div>
<span class="cart-open">OPEN →</span>
</a>`;
}

function landing(wiki, examples) {
  const heroCode = `fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun main(): IO[Null] = do {
    print(toStr(safeDiv(10, 2)))
}`;
  const featured = examples.filter((item) => item.featured).slice(0, 3);
  const tabs = [
    {
      id: 'contract',
      label: 'CONTRACT',
      code: `fun safeDiv(a: Int, b: Int)<b != 0>: Int = a / b

fun main(): IO[Null] = do {
    print(toStr(safeDiv(10, 2)))
}`,
      output: ['$ subl-frontend check examples/calculator', 'ok: examples/calculator', '$ node dist/main.mjs', '5'],
      note: '完整项目挂载 stdlib；调用点自动证明 <code>2 != 0</code>。',
      noteEn: 'The full project mounts stdlib; the call site proves <code>2 != 0</code>.',
    },
    {
      id: 'proof',
      label: 'PROOF',
      code: `fun structure(): Null {
    axiom a ∧ b
    ∴ a
    ∴ a ∨ b
    ∴ a → a
}`,
      output: ['$ subl-frontend check main.subl', 'ok: main.subl'],
      note: '结论由当前事实推出；推不出就是编译错误。',
      noteEn: 'Conclusions are derived from facts in context; failure is a compile error.',
    },
    {
      id: 'adt',
      label: 'ADT',
      code: `struct Account(owner: Str, balance: Nat)<balance >= 0>
struct Deposit(amount: Nat)
struct Withdraw(amount: Nat)
type Tx = Deposit | Withdraw

fun credit(balance: Nat, amount: Nat)
    <amount > 0>: Nat<$ = $1 + $2> =
    balance + amount`,
      output: ['$ subl-frontend check examples/rich/ledger', 'ok: examples/rich/ledger'],
      note: '结构体不变量、ADT 和契约一起参与检查。',
      noteEn: 'Struct invariants, ADTs and contracts are checked together.',
    },
  ];

  const body = `<section class="hero">
<div class="hero-grid">
<div class="hero-copy">
<div class="eyebrow">16-BIT LAB / <span class="accent">OMEGA-16</span></div>
${bi('h1', '把保证写进代码。', 'GUARANTEES,<br>COMPILED.', 'hero-title')}
${bi(
    'p',
    '一门纯函数、总函数、不可变的语言。契约和证明不是注释，而是编译的一部分。',
    'A pure, total, immutable language where contracts and proofs are part of the build — not comments.',
    'hero-sub',
  )}
<div class="hero-actions">
<a class="btn btn-primary" href="${BASE}docs/zh/"><span class="lang lang-zh">阅读文档</span><span class="lang lang-en">READ THE DOCS</span></a>
<a class="btn btn-secondary" href="${BASE}examples/"><span class="lang lang-zh">浏览示例</span><span class="lang lang-en">BROWSE EXAMPLES</span></a>
</div>
<div class="pill-row">
<span class="pill">PURE</span><span class="pill">TOTAL</span><span class="pill">IMMUTABLE</span><span class="pill pill-hot">PROVEN</span>
</div>
</div>
<div class="hero-visual">
${pixelWindow(
    'main.subl',
    `<pre class="code hero-code"><code>${codeLines(heroCode)}</code></pre>`,
    'hero-window',
  )}
${callSitePanel()}
</div>
</div>
</section>

<section class="section">
${biSection(
    'WHY / 为什么',
    '保证不是运行时的祈祷。',
    'Guarantees are not a runtime prayer.',
    '类型、契约、证明和终止检查在编译期完成。运行时不替你收拾残局。',
    'Types, contracts, proofs and termination are checked at compile time. The runtime does not clean up after you.',
  )}
<div class="feature-grid">
${featureCard('gate', '总会停机', 'TOTAL BY CONSTRUCTION', '结构递归和终止检查让每个函数都能停下来；没有隐藏的递归炸弹。', 'Structural recursion and termination checks mean every function stops. No hidden recursion bombs.')}
${featureCard('shield', '契约即类型', 'CONTRACTS AS TYPES', '前置条件、后置条件、<code>$</code> / <code>$n</code>；每个调用点都必须证明自己满足要求。', 'Preconditions, postconditions, <code>$</code> / <code>$n</code>; every call site must prove it satisfies them.')}
${featureCard('tree', '编译期证明', 'PROOFS AT COMPILE TIME', '<code>axiom</code>、<code>∵ ∴</code>、量词、归纳和策略；推不出来就报错，不会留到运行时。', '<code>axiom</code>, <code>∵ ∴</code>, quantifiers, induction and strategies. If it cannot be proved, the build fails.')}
${featureCard('pipeline', '结构化接口', 'TRAITS & WITNESSES', 'trait 由扩展函数满足，witness 在调用点显式传递；没有隐式全局状态。', 'Traits are satisfied by extension functions; witnesses travel explicitly to call sites.')}
${featureCard('terminal', '效果隔离', 'EFFECTS IN IO', '纯代码不碰副作用；IO 值显式描述动作，执行边界清清楚楚。', 'Pure code never performs effects; IO values describe actions and the boundary stays explicit.')}
${featureCard('cartridge', '可运行输出', 'COMPILES TO JS', '源码编译成二进制 IR，再由后端生成可读的 ES modules。', 'Source lowers to binary IR, then a backend emits readable ES modules.')}
</div>
</section>

<section class="section section-alt">
${biSection(
    'SEE IT / 看代码',
    '同一门语言，三种硬约束。',
    'One language, three hard constraints.',
    '左侧是源码，右侧是实际 check 输出。切换标签看看契约、证明和 ADT。',
    'Source on the left, real check output on the right. Switch tabs for contracts, proofs and ADTs.',
  )}
<div class="tabs" data-tabs>
<div class="tab-list" role="tablist" aria-label="Code examples">
${tabs
  .map(
    (tab, index) =>
      `<button class="tab ${index === 0 ? 'is-active' : ''}" type="button" role="tab" aria-selected="${index === 0}" data-tab="${tab.id}">${tab.label}</button>`,
  )
  .join('')}
</div>
${tabs
  .map(
    (tab, index) => `<div class="tab-panel ${index === 0 ? 'is-active' : ''}" role="tabpanel" data-panel="${tab.id}">
<div class="code-split">
${codeBlock(tab.code, 'subl', 'main.subl')}
${terminal(tab.output, 'output')}
</div>
${bi('p', tab.note, tab.noteEn, 'tab-note')}
</div>`,
  )
  .join('')}
</div>
</section>

<section class="section">
<div class="proof-split">
<div class="proof-copy">
<div class="section-kicker">PROOF STATE / 证明状态</div>
${bi('h2', '目标、假设、局部变量，全在光标下。', 'Goals, hypotheses and locals, right at the cursor.', 'section-title')}
${bi(
    'p',
    'LSP v2 把当前目标、上下文和局部绑定摊开给你看。像 Lean 一样交互，像编译器一样严格。',
    'LSP v2 shows the current goal, context and local bindings at the cursor. Interactive like Lean, strict like a compiler.',
    'section-lead',
  )}
<ul class="check-list">
${bi('li', '目标 <code>n + 1 &gt; n</code> 是否已证明', 'Whether the goal <code>n + 1 &gt; n</code> is proved')}
${bi('li', '上下文中的类型事实、分支条件和公理', 'Type facts, branch conditions and axioms in context')}
${bi('li', '局部变量、参数和结构体约束', 'Locals, parameters and struct invariants')}
</ul>
<a class="text-link" href="${BASE}docs/zh/language/proofs/"><span class="lang lang-zh">阅读证明文档 →</span><span class="lang lang-en">READ THE PROOF DOCS →</span></a>
</div>
${proofPanel()}
</div>
</section>

<section class="section section-alt">
${biSection('CARTRIDGES / 示例', '选择一个卡带。', 'Select a cartridge.', '每个示例都实际编译、生成 JavaScript 并运行过。右侧输出不是手写截图。', 'Every example was compiled, emitted and run. The output is not a hand-written screenshot.')}
<div class="cart-grid">
${featured.map(exampleCard).join('\n')}
</div>
<div class="section-more"><a class="btn btn-secondary" href="${BASE}examples/"><span class="lang lang-zh">查看全部 20 个示例</span><span class="lang lang-en">ALL 20 EXAMPLES</span></a></div>
</section>

<section class="section">
${biSection('HOW TO PLAY / 快速开始', '三步跑起来。', 'Three steps to run.', '需要 Rust 和 Node。仓库根目录执行。', 'Requires Rust and Node. Run from the repository root.')}
<div class="steps">
<div class="step"><span class="step-num">01</span><div class="step-body">${bi('h3', '检查', 'CHECK')}${codeBlock('cargo run -q -p subl-frontend -- check examples/rich/ledger', 'powershell', 'check')}</div></div>
<div class="step"><span class="step-num">02</span><div class="step-body">${bi('h3', '生成 IR', 'EMIT IR')}${codeBlock('cargo run -q -p subl-frontend -- emit examples/rich/ledger -o target/demo.sir', 'powershell', 'emit')}</div></div>
<div class="step"><span class="step-num">03</span><div class="step-body">${bi('h3', '构建并运行', 'BUILD &amp; RUN')}${codeBlock('cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist\nnode target/dist/main.mjs', 'powershell', 'run')}</div></div>
</div>
</section>`;

  return layout.shell({
    title: 'Sublimation Omega',
    description: 'A pure, total, immutable language where contracts and proofs are part of the build.',
    base: BASE,
    lang: 'zh',
    active: '',
    body,
    bodyClass: 'page-home',
    origin: ORIGIN,
  });
}

function docsIndex(wiki) {
  const card = (lang, title, description) => `<a class="lang-card" href="${BASE}docs/${lang}/">
<span class="lang-card-code">${lang.toUpperCase()}</span>
<h2>${esc(title)}</h2>
<p>${esc(description)}</p>
<span class="cart-open">OPEN →</span>
</a>`;
  const body = `<section class="docs-index">
<div class="eyebrow">DOCS / 文档</div>
<h1 class="hero-title">Choose a language.<br><span class="accent">选择语言。</span></h1>
<div class="lang-grid">
${card('zh', '中文文档', '从快速开始到证明语句，覆盖语言的每一个面。')}
${card('en', 'English docs', 'From quick start to proof statements, covering the whole language.')}
</div>
</section>`;
  return layout.shell({
    title: 'Documentation',
    description: 'Sublimation Omega documentation in Chinese and English.',
    base: BASE,
    lang: 'zh',
    active: 'docs',
    body,
    bodyClass: 'page-docs-index',
    showLang: false,
    origin: ORIGIN,
  });
}

function exampleIndex(examples) {
  const tags = ['ALL', 'proofs', 'contracts', 'ADT', 'IO', 'traits'];
  const cards = examples.map(exampleCard).join('\n');
  const body = `<section class="examples-index">
<div class="eyebrow">CARTRIDGES / 示例</div>
${bi('h1', '20 个程序。<br><span class="accent">全部跑过。</span>', '20 programs.<br><span class="accent">All of them ran.</span>', 'hero-title')}
${bi('p', '从三行契约到完整解释器。每个目录都有 <code>main.subl</code> 和实际运行得到的 <code>expected.txt</code>。', 'From a three-line contract to a complete interpreter. Each directory has <code>main.subl</code> and a measured <code>expected.txt</code>.', 'section-lead')}
<div class="filter-bar" data-filters>
${tags
  .map(
    (tagName, index) =>
      `<button class="filter ${index === 0 ? 'is-active' : ''}" type="button" data-filter="${tagName}">${tagName.toUpperCase()}</button>`,
  )
  .join('')}
</div>
<div class="cart-grid" data-cart-grid>
${cards}
</div>
</section>`;
  return layout.shell({
    title: 'Examples',
    description: 'Verified Sublimation Omega example programs, from small contracts to complete interpreters.',
    base: BASE,
    lang: 'zh',
    active: 'examples',
    body,
    bodyClass: 'page-examples',
    origin: ORIGIN,
  });
}

function examplePage(item, examples) {
  const readme = item.readme
    ? renderMarkdown(item.readme, {
        resolveLink: (target) => examples.resolveReadmeLink(target, item.rel),
      }).html
    : '<p>No README for this example.</p>';
  const commands = [item.runCommand, item.emitCommand, item.buildCommand, item.nodeCommand].join('\n');
  const index = examples.items.indexOf(item);
  const prev = examples.items[index - 1];
  const next = examples.items[index + 1];
  const body = `<article class="example-detail">
<nav class="breadcrumbs" aria-label="Breadcrumb"><a href="${BASE}examples/">EXAMPLES</a><span>/</span><span>${esc(item.name)}</span></nav>
<header class="example-head">
<div class="example-title-row">${cartIcon(item.icon, 64)}<div>${bi('div', item.rich ? 'RICH 程序' : '示例', item.rich ? 'RICH PROGRAM' : 'EXAMPLE', 'eyebrow')}<h1>${esc(item.title)}</h1></div></div>
${bi('p', esc(item.descriptionZh.replace(/`/g, '')), esc(item.description.replace(/`/g, '')), 'section-lead')}
<div class="cart-tags">${item.tags.map(tag).join('')}</div>
<a class="text-link" href="https://github.com/inline-function/SublimationOmega/tree/master/examples/${item.rel}" target="_blank" rel="noopener"><span class="lang lang-zh">在 GitHub 查看源码 →</span><span class="lang lang-en">SOURCE ON GITHUB →</span></a>
</header>
<div class="example-grid">
<section class="example-source">
${bi('div', '源码', 'SOURCE', 'example-label')}
${codeBlock(item.source, 'subl', 'main.subl')}
</section>
<section class="example-side">
${bi('div', '输出', 'OUTPUT', 'example-label')}
${codeBlock(item.expected || '(no expected output)', 'text', 'expected.txt')}
${bi('div', '运行', 'RUN', 'example-label')}
${codeBlock(commands, 'powershell', 'commands')}
</section>
</div>
${item.readme ? `<section class="example-readme content">${readme}</section>` : ''}
<nav class="pager" aria-label="Pagination">
${prev ? `<a class="pager-prev" href="${prev.route}"><span>← PREV</span><b>${esc(prev.name)}</b></a>` : '<span></span>'}
${next ? `<a class="pager-next" href="${next.route}"><span>NEXT →</span><b>${esc(next.name)}</b></a>` : ''}
</nav>
</article>`;
  return layout.shell({
    title: item.name,
    description: item.description,
    base: BASE,
    lang: 'zh',
    active: 'examples',
    body,
    bodyClass: 'page-example',
    origin: ORIGIN,
  });
}

function notFound() {
  const body = `<section class="notfound">
<div class="eyebrow">ERROR 404</div>
<h1>GAME OVER</h1>
<p>这个页面不存在，或者已经被移除。</p>
<p class="muted">The page you are looking for does not exist.</p>
<a class="btn btn-primary" href="${BASE}">BACK TO START</a>
</section>`;
  return layout.shell({
    title: '404 · GAME OVER',
    description: 'Page not found.',
    base: BASE,
    lang: 'zh',
    active: '',
    body,
    bodyClass: 'page-404',
    showLang: false,
    origin: ORIGIN,
  });
}

// ---------------------------------------------------------------------------
// Build
// ---------------------------------------------------------------------------

fs.rmSync(OUT, { recursive: true, force: true });
fs.mkdirSync(OUT, { recursive: true });
fs.cpSync(path.join(ROOT, 'site', 'assets'), path.join(OUT, 'assets'), { recursive: true });

const wiki = loadWiki(ROOT, BASE);
const examples = loadExamples(ROOT, BASE);

write('index.html', landing(wiki, examples.items));
write('docs/index.html', docsIndex(wiki));
write('examples/index.html', exampleIndex(examples.items));
write('404.html', notFound());
write('.nojekyll', '');

for (const page of wiki.pages.values()) {
  if (page.rel === 'README.md') continue;
  let source = page.source;
  source = source
    .replace(/^\[[^\]]+\]\([^)]+\)\s*\|\s*\[[^\]]+\]\([^)]+\)\s*$/m, '')
    .replace(/^\*\*[^*]+\*\*\s*\|\s*\[[^\]]+\]\([^)]+\)\s*$/m, '')
    .replace(/^\[[^\]]+\]\([^)]+\)\s*\|\s*\*\*[^*]+\*\*\s*$/m, '');
  const rendered = renderMarkdown(source, {
    resolveLink: (target) => wiki.resolveLink(target, page.rel),
  });
  const counterpartRel = wiki.counterpart(page.rel);
  const counterpart = wiki.pages.get(counterpartRel) || null;
  const groups = wiki.ordered[page.lang];
  const html = layout.docsPage({
    page,
    groups,
    headings: rendered.headings,
    content: rendered.html,
    base: BASE,
    lang: page.lang,
    counterpart,
    prev: page.prev,
    next: page.next,
    origin: ORIGIN,
  });
  let rel = page.rel.replace(/\.md$/, '');
  if (rel.endsWith('/README')) rel = rel.slice(0, -'/README'.length);
  write(`docs/${rel}/index.html`, html);
}

for (const item of examples.items) {
  write(`examples/${item.rel}/index.html`, examplePage(item, examples));
}

// Search index
function plainText(markdown) {
  return String(markdown)
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/^\[[^\]]+\]\([^)]+\)\s*\|\s*\[[^\]]+\]\([^)]+\)\s*$/gm, ' ')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/`([^`]*)`/g, '$1')
    .replace(/-{2,}/g, ' ')
    .replace(/[*_>#|]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}
const search = [];
for (const page of wiki.pages.values()) {
  if (page.rel === 'README.md') continue;
  search.push({
    title: page.title,
    lang: page.lang,
    section: page.rel.split('/')[1] || '',
    url: page.route,
    text: plainText(page.source).slice(0, 900),
  });
}
write('search-index.json', JSON.stringify(search));

// Sitemap + robots
const urls = [`${ORIGIN}${BASE}`, `${ORIGIN}${BASE}docs/`, `${ORIGIN}${BASE}examples/`];
for (const page of wiki.pages.values()) {
  if (page.rel !== 'README.md') urls.push(`${ORIGIN.replace(/\/$/, '')}${page.route}`);
}
for (const item of examples.items) urls.push(`${ORIGIN.replace(/\/$/, '')}${item.route}`);
write(
  'sitemap.xml',
  `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls
    .map((url) => `  <url><loc>${esc(url)}</loc></url>`)
    .join('\n')}\n</urlset>\n`,
);
write('robots.txt', `User-agent: *\nAllow: /\nSitemap: ${ORIGIN.replace(/\/$/, '')}${BASE}sitemap.xml\n`);

// Link check
const files = [];
function collect(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) collect(full);
    else if (entry.name.endsWith('.html')) files.push(full);
  }
}
collect(OUT);
const broken = [];
for (const file of files) {
  const html = fs.readFileSync(file, 'utf8');
  for (const match of html.matchAll(/(?:href|src)="([^"]+)"/g)) {
    const raw = match[1];
    if (/^(https?:|mailto:|#|data:|javascript:)/i.test(raw)) continue;
    let target = raw.split('#')[0].split('?')[0];
    if (!target) continue;
    if (target.startsWith(BASE)) target = target.slice(BASE.length);
    else if (target.startsWith('/')) target = target.slice(1);
    if (!target) target = 'index.html';
    if (target.endsWith('/')) target += 'index.html';
    const resolved = path.join(OUT, target);
    if (!fs.existsSync(resolved)) {
      broken.push(`${path.relative(OUT, file)} -> ${raw}`);
    }
  }
}

if (broken.length) {
  console.error('Broken internal links:');
  for (const line of broken) console.error(`  ${line}`);
  process.exitCode = 1;
} else {
  console.log(`Built ${files.length} HTML pages into ${path.relative(ROOT, OUT)}`);
  console.log(`Docs: ${wiki.pages.size - 1}, examples: ${examples.items.length}, base: ${BASE}`);
}