'use strict';

const { icon } = require('./icons');

function esc(value) {
  return String(value)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function head(options) {
  const { title, description, base, lang = 'zh', origin, assetVersion = '1' } = options;
  const fullTitle = title === 'Sublimation Omega' ? title : `${title} · Sublimation Omega`;
  return `<!doctype html>
<html lang="${lang === 'zh' ? 'zh-CN' : 'en'}" data-lang="${lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(fullTitle)}</title>
<meta name="description" content="${esc(description || '')}">
<meta name="theme-color" content="#101018">
<link rel="icon" href="${base}assets/icons/favicon.svg" type="image/svg+xml">
<link rel="preload" href="${base}assets/fonts/unifont-subset.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="${base}assets/css/site.css?v=${assetVersion}">
<meta property="og:type" content="website">
<meta property="og:title" content="${esc(fullTitle)}">
<meta property="og:description" content="${esc(description || '')}">
<meta property="og:url" content="${origin}${base.replace(/\/$/, '')}/">
<meta property="og:image" content="${origin}${base}assets/og.svg">
<meta name="twitter:card" content="summary_large_image">
<script>window.SITE_BASE = ${JSON.stringify(base)};</script>
</head>`;
}

function brand(base) {
  return `<a class="brand" href="${base}" aria-label="Sublimation Omega home">
<span class="brand-mark" aria-hidden="true">ω</span>
<span class="brand-name">SUBLIMATION <b>OMEGA</b></span>
</a>`;
}

function nav(options) {
  const { base, lang, active = '', docsHref, langHref, langLabel, langTarget, showLang = true } = options;
  const docs = docsHref || `${base}docs/${lang}/`;
  const docsAttr = !langHref ? ' data-docs-link' : '';
  const target = langTarget || (lang === 'zh' ? 'en' : 'zh');
  const toggle = !showLang
    ? ''
    : langHref
      ? `<a class="lang-link" href="${langHref}" data-lang-target="${target}" title="Switch language">${langLabel}</a>`
      : `<div class="lang-switch" role="group" aria-label="Language">
<button type="button" data-set-lang="zh">中</button>
<button type="button" data-set-lang="en">EN</button>
</div>`;
  return `<header class="site-nav">
<div class="nav-inner">
${brand(base)}
<button class="menu-btn" type="button" data-toggle-menu aria-expanded="false">MENU</button>
<nav class="nav-links" id="site-menu">
<a class="${active === 'docs' ? 'is-active' : ''}" href="${docs}"${docsAttr}>DOCS</a>
<a class="${active === 'examples' ? 'is-active' : ''}" href="${base}examples/">EXAMPLES</a>
<button class="nav-action" type="button" data-open-search>FIND</button>
<a href="https://github.com/inline-function/SublimationOmega" target="_blank" rel="noopener">GITHUB</a>
${toggle}
</nav>
</div>
</header>`;
}

function searchDialog() {
  return `<dialog class="search-dialog" id="search-dialog" aria-label="Search">
<form method="dialog" class="search-bar">
<span class="search-title">FIND FILE…</span>
<button class="search-close" value="close" aria-label="Close search">×</button>
</form>
<label class="visually-hidden" for="search-input">Search the documentation</label>
<input id="search-input" class="search-input" type="search" autocomplete="off" placeholder="proof, contract, IO…">
<div class="search-results" id="search-results"></div>
</dialog>`;
}

function footer(base) {
  return `<footer class="site-footer">
<div class="footer-inner">
<div class="footer-brand"><span class="brand-mark" aria-hidden="true">ω</span> SUBLIMATION OMEGA</div>
<nav class="footer-links">
<a href="${base}docs/zh/">文档</a>
<a href="${base}docs/en/">Docs</a>
<a href="${base}examples/">Examples</a>
<a href="https://github.com/inline-function/SublimationOmega" target="_blank" rel="noopener">GitHub</a>
<a href="https://github.com/inline-function/SublimationOmega/wiki" target="_blank" rel="noopener">Wiki</a>
<button type="button" data-toggle-scanlines>CRT</button>
</nav>
<div class="footer-note">PURE · TOTAL · IMMUTABLE · PROVEN <span>·</span> MADE OF 16×16 PIXELS</div>
</div>
</footer>`;
}

function shell(options) {
  const { title, description, base, lang, active, body, bodyClass = '', docsHref, langHref, langLabel, langTarget, showLang = true, origin } = options;
  return `${head({ title, description, base, lang, origin })}
<body class="${bodyClass}">
<div class="scanlines" aria-hidden="true"></div>
<a class="skip-link" href="#main">SKIP TO CONTENT</a>
${nav({ base, lang, active, docsHref, langHref, langLabel, langTarget, showLang })}
<main id="main">${body}</main>
${footer(base)}
${searchDialog()}
<script src="${base}assets/js/site.js"></script>
</body>
</html>`;
}

function sidebar(groups, currentRoute, base, lang) {
  return `<aside class="docs-sidebar" id="docs-sidebar">
<div class="sidebar-head">CONTENTS</div>
${groups
  .map(
    (group) => `<div class="side-group">
<div class="side-title">${esc(group.title)}</div>
${group.items
  .map(
    (page) => `<a class="side-link ${page.route === currentRoute ? 'is-active' : ''}" href="${page.route}">${esc(page.title)}</a>`,
  )
  .join('\n')}
</div>`,
  )
  .join('\n')}
<a class="side-link side-home" href="${base}docs/${lang}/">↑ INDEX</a>
</aside>`;
}

function toc(headings) {
  if (!headings.length) return '';
  return `<aside class="docs-toc">
<div class="toc-title">ON THIS PAGE</div>
${headings
  .map(
    (heading) =>
      `<a class="toc-link toc-${heading.level}" href="#${esc(heading.id)}">${esc(heading.text)}</a>`,
  )
  .join('\n')}
</aside>`;
}

function docsPage(options) {
  const { page, groups, headings, content, base, lang, counterpart, prev, next, origin } = options;
  const langHref = counterpart ? counterpart.route : `${base}docs/${lang === 'zh' ? 'en' : 'zh'}/`;
  const langLabel = lang === 'zh' ? 'EN' : '中文';
  const langTarget = lang === 'zh' ? 'en' : 'zh';
  const group = groups.find((item) => item.items.some((entry) => entry.route === page.route)) || groups[0];
  const body = `<div class="docs-shell">
<button class="docs-menu-btn" type="button" data-toggle-sidebar aria-expanded="false">CONTENTS</button>
<div class="docs-layout">
${sidebar(groups, page.route, base, lang)}
<main class="docs-main">
<nav class="breadcrumbs" aria-label="Breadcrumb">
<a href="${base}docs/${lang}/">${esc(group.title)}</a>
<span>/</span>
<span>${esc(page.title)}</span>
</nav>
<article class="content">
${content}
</article>
<nav class="pager" aria-label="Pagination">
${prev ? `<a class="pager-prev" href="${prev.route}"><span>← PREV</span><b>${esc(prev.title)}</b></a>` : '<span></span>'}
${next ? `<a class="pager-next" href="${next.route}"><span>NEXT →</span><b>${esc(next.title)}</b></a>` : ''}
</nav>
</main>
${toc(headings)}
</div>
</div>`;
  return shell({
    title: page.title,
    description: page.description,
    base,
    lang,
    active: 'docs',
    body,
    bodyClass: 'page-docs',
    langHref,
    langLabel,
    langTarget,
    origin,
  });
}

function sectionHead(kicker, title, lead) {
  return `<div class="section-head">
<div class="section-kicker">${kicker}</div>
<h2 class="section-title">${title}</h2>
${lead ? `<p class="section-lead">${lead}</p>` : ''}
</div>`;
}

function window(title, body, extraClass = '') {
  return `<div class="window ${extraClass}">
<div class="window-bar"><span class="window-title">${esc(title)}</span><span class="window-dots" aria-hidden="true"><i></i><i></i><i></i></span></div>
<div class="window-body">${body}</div>
</div>`;
}

function tag(text) {
  return `<span class="tag">${esc(text)}</span>`;
}

function cartIcon(name, size = 48) {
  return `<span class="cart-icon">${icon(name, size, 'pixel-icon')}</span>`;
}

module.exports = {
  esc,
  head,
  nav,
  footer,
  searchDialog,
  shell,
  docsPage,
  sectionHead,
  window,
  tag,
  cartIcon,
  sidebar,
  toc,
};