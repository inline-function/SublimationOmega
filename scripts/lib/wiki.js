'use strict';

const fs = require('fs');
const path = require('path');

const REPO = 'https://github.com/inline-function/SublimationOmega';

const ORDER = {
  zh: [
    { title: '开始', items: ['zh/README.md', 'zh/getting-started.md'] },
    {
      title: '语言',
      items: [
        'zh/language/basics.md',
        'zh/language/functions.md',
        'zh/language/types.md',
        'zh/language/pattern-matching.md',
        'zh/language/traits.md',
        'zh/language/contracts.md',
        'zh/language/proofs.md',
        'zh/language/modules.md',
        'zh/language/effects.md',
      ],
    },
    {
      title: '指南',
      items: ['zh/guides/standard-library.md', 'zh/guides/errors.md', 'zh/guides/limitations.md'],
    },
    { title: '工具', items: ['zh/tools/cli.md', 'zh/tools/examples.md'] },
  ],
  en: [
    { title: 'Start', items: ['en/README.md', 'en/getting-started.md'] },
    {
      title: 'Language',
      items: [
        'en/language/basics.md',
        'en/language/functions.md',
        'en/language/types.md',
        'en/language/pattern-matching.md',
        'en/language/traits.md',
        'en/language/contracts.md',
        'en/language/proofs.md',
        'en/language/modules.md',
        'en/language/effects.md',
      ],
    },
    {
      title: 'Guides',
      items: ['en/guides/standard-library.md', 'en/guides/errors.md', 'en/guides/limitations.md'],
    },
    { title: 'Tools', items: ['en/tools/cli.md', 'en/tools/examples.md'] },
  ],
};

function toPosix(value) {
  return value.split(path.sep).join('/');
}

function walk(dir) {
  const files = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files.push(...walk(full));
    else if (entry.name.endsWith('.md')) files.push(full);
  }
  return files;
}

function pageRoute(rel, base) {
  let key = rel.replace(/\.md$/, '');
  if (key === 'README') return `${base}docs/`;
  if (key.endsWith('/README')) key = key.slice(0, -'/README'.length);
  return `${base}docs/${key}/`;
}

function titleOf(source) {
  const match = source.match(/^#\s+(.+)$/m);
  return match ? match[1].trim() : 'Sublimation Omega';
}

function descriptionOf(source) {
  const lines = source.replace(/\r\n/g, '\n').split('\n');
  let inFence = false;
  const paragraph = [];
  for (const line of lines) {
    if (/^\s*(```|~~~)/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    if (/^#{1,6}\s/.test(line) || /^\s*$/.test(line)) {
      if (paragraph.length) break;
      continue;
    }
    if (/^\s*>/.test(line)) continue;
    if (/^(\*\*[^*]+\*\*|\[[^\]]+\])[^\n]*\|[^\n]*(\*\*[^*]+\*\*|\[[^\]]+\])/.test(line)) continue;
    paragraph.push(line.replace(/[*`]/g, ''));
  }
  return paragraph.join(' ').slice(0, 180);
}

function repoUrl(rel, fragment) {
  const clean = rel.replace(/\/+$/, '');
  const tree = rel.endsWith('/') || !/\.[A-Za-z0-9]+$/.test(clean);
  return `${REPO}/${tree ? 'tree' : 'blob'}/master/${clean}${fragment}`;
}

function makeResolver(pages, base) {
  return (target, srcRel) => {
    if (!target) return target;
    if (/^(https?:|mailto:|#|data:)/i.test(target)) return target;
    const hashIndex = target.indexOf('#');
    const rawPath = hashIndex >= 0 ? target.slice(0, hashIndex) : target;
    const fragment = hashIndex >= 0 ? target.slice(hashIndex) : '';
    if (!rawPath) return target;
    let resolved = path.posix.normalize(path.posix.join(path.posix.dirname(srcRel), rawPath));
    if (resolved === '..' || resolved.startsWith('../')) {
      return repoUrl(resolved.replace(/^(\.\.\/)+/, ''), fragment);
    }
    if (resolved.endsWith('/')) resolved = resolved.slice(0, -1);
    const candidate = resolved.endsWith('.md') ? resolved : `${resolved}.md`;
    const page = pages.get(candidate) || pages.get(`${resolved}/README.md`);
    if (page) return `${page.route}${fragment}`;
    return repoUrl(resolved, fragment);
  };
}

function loadWiki(root, base) {
  const wikiDir = path.join(root, 'wiki');
  const pages = new Map();
  for (const full of walk(wikiDir)) {
    const rel = toPosix(path.relative(wikiDir, full));
    const source = fs.readFileSync(full, 'utf8');
    const lang = rel.startsWith('zh/') ? 'zh' : rel.startsWith('en/') ? 'en' : 'root';
    pages.set(rel, {
      rel,
      lang,
      title: titleOf(source),
      description: descriptionOf(source),
      route: pageRoute(rel, base),
      source,
    });
  }

  const resolveLink = makeResolver(pages, base);
  const ordered = {};
  for (const lang of ['zh', 'en']) {
    const groups = ORDER[lang].map((group) => ({
      title: group.title,
      items: group.items.filter((rel) => pages.has(rel)).map((rel) => pages.get(rel)),
    }));
    ordered[lang] = groups;
  }

  const flat = {};
  for (const lang of ['zh', 'en']) {
    flat[lang] = ordered[lang].flatMap((group) => group.items);
    for (let i = 0; i < flat[lang].length; i += 1) {
      flat[lang][i].prev = flat[lang][i - 1] || null;
      flat[lang][i].next = flat[lang][i + 1] || null;
    }
  }

  const counterpart = (rel) => {
    if (rel.startsWith('zh/')) return `en/${rel.slice(3)}`;
    if (rel.startsWith('en/')) return `zh/${rel.slice(3)}`;
    return rel;
  };

  return { pages, ordered, flat, resolveLink, counterpart, base };
}

module.exports = { loadWiki, repoUrl, pageRoute, REPO };