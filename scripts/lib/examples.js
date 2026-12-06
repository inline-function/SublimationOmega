'use strict';

const fs = require('fs');
const path = require('path');
const { repoUrl } = require('./wiki');

function toPosix(value) {
  return value.split(path.sep).join('/');
}

function walk(dir) {
  const result = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) result.push(...walk(full));
    else if (entry.name === 'main.subl') result.push(full);
  }
  return result;
}

function parseExampleDescriptions(readme) {
  const map = new Map();
  for (const line of readme.replace(/\r\n/g, '\n').split('\n')) {
    const match = line.match(/^\|\s*`([^`]+)`\s*\|\s*(.*?)\s*\|\s*$/);
    if (!match) continue;
    const key = match[1].replace(/\/$/, '');
    map.set(key, match[2].replace(/\s+/g, ' ').trim());
  }
  return map;
}

const DESC_ZH = {
  calculator: 'ADT、递归求值器、Result、$n 契约、调用点证明',
  inventory: '记录、List、高阶函数、Show witness',
  sorting: '比较器作为值、listSort / listFilter / listMap',
  traits: 'trait 值、witness 派发、隐式上转',
  mutual: '互递归与大小变化终止检查',
  'text-io': 'IO、do、<-、文件根',
  'proofs/linear-arithmetic': 'Int / Rat 上的 Farkas / 线性算术',
  'proofs/nat-induction': '线性目标的 Nat 自动归纳',
  'proofs/adt-induction': 'List 上的结构归纳（append 长度）',
  'proofs/context-tour':
    '完整上下文巡游：自然事实、契约、$ / $n、伴生命题、分支、结构体约束、定理复用、witness、策略、算术 / 归纳',
  'proofs/irrational-power': '存在无理数 x、y 使 x^y 为有理数',
  'proofs/context-filter': '函数值伴生命题与 filter 成员桥',
  'rich/stack-vm': '栈式虚拟机：Instr / VmError ADT、递归解释器、Result、穷尽 when、codeLength 后件',
  'rich/ledger': '契约丰富的账本：结构体不变量、$ / $1 / $2、交易 ADT、分支事实、调用点算术',
  'rich/theorem-kit': '可复用定理库：树与 List 结构归纳、∵ / ∴、witness、Farkas 算术',
  'rich/turnstile': '状态机：ADT、Result 短路、状态转移后件、trait 扩展、泛型、do IO',
  'rich/expression-parser': '递归下降解析器与序列化器：优先级、fuel 终止、错误值',
  'rich/geometry': '整数几何与线性算术契约：区间后件、Farkas 等式、结构体不变量',
  'rich/sales-pipeline': '高阶容器管线：记录、trait witness、lambda、filter / map / fold / sort、函数值',
};

function autoTags(description) {
  const text = description.toLowerCase();
  const tags = [];
  const add = (tag, pattern) => {
    if (pattern.test(text) && !tags.includes(tag)) tags.push(tag);
  };
  add('ADT', /adt|union|enum/);
  add('contracts', /contract|\$n|precondition|postcondition/);
  add('proofs', /proof|theorem|farkas|induction|∵|∴/);
  add('traits', /trait|witness|dispatch/);
  add('IO', /\bio\b|file|stdin/);
  add('collections', /list|map|filter|fold|set|sort/);
  add('higher-order', /higher-order|lambda|comparator/);
  add('arithmetic', /arithmetic|integer|rat|linear/);
  add('termination', /termination|recursive|mutual/);
  add('parser', /parser|recursive-descent/);
  add('Result', /result|error/);
  return tags.slice(0, 4);
}

function firstParagraph(markdown) {
  const lines = String(markdown || '').replace(/\r\n/g, '\n').split('\n');
  let inFence = false;
  const buffer = [];
  for (const line of lines) {
    if (/^\s*(```|~~~)/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    if (/^#{1,6}\s/.test(line) || /^\s*$/.test(line)) {
      if (buffer.length) break;
      continue;
    }
    buffer.push(line.replace(/[*`]/g, ''));
  }
  return buffer.join(' ').slice(0, 220);
}

function loadExamples(root, base) {
  const examplesDir = path.join(root, 'examples');
  const readme = fs.readFileSync(path.join(examplesDir, 'README.md'), 'utf8');
  const descriptions = parseExampleDescriptions(readme);
  const manifestPath = path.join(root, 'site', 'data', 'examples.json');
  const manifest = fs.existsSync(manifestPath)
    ? JSON.parse(fs.readFileSync(manifestPath, 'utf8'))
    : {};

  const items = [];
  for (const main of walk(examplesDir)) {
    const dir = path.dirname(main);
    const rel = toPosix(path.relative(examplesDir, dir));
    const name = path.basename(dir);
    const ownReadme = path.join(dir, 'README.md');
    const readmeText = fs.existsSync(ownReadme) ? fs.readFileSync(ownReadme, 'utf8') : '';
    const info = manifest[rel] || {};
    const description =
      descriptions.get(rel) || firstParagraph(readmeText) || 'A verified Sublimation Omega example.';
    const hasSettings = fs.existsSync(path.join(dir, '.settings'));
    const target = `examples/${rel}${hasSettings ? '' : '/main.subl'}`;
    items.push({
      rel,
      name,
      group: rel.includes('/') ? rel.slice(0, rel.indexOf('/')) : 'core',
      rich: rel.startsWith('rich/'),
      title: name.replace(/-/g, ' '),
      description,
      descriptionZh: DESC_ZH[rel] || description,
      tags: info.tags || autoTags(description),
      icon: info.icon || 'cartridge',
      featured: Boolean(info.featured),
      route: `${base}examples/${rel}/`,
      source: fs.readFileSync(main, 'utf8'),
      expected: fs.existsSync(path.join(dir, 'expected.txt'))
        ? fs.readFileSync(path.join(dir, 'expected.txt'), 'utf8')
        : '',
      readme: readmeText,
      hasSettings,
      runCommand: `cargo run -q -p subl-frontend -- check ${target}`,
      emitCommand: `cargo run -q -p subl-frontend -- emit ${target} -o target/demo.sir`,
      buildCommand: 'cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist',
      nodeCommand: 'node target/dist/main.mjs',
    });
  }

  items.sort((a, b) => {
    if (a.featured !== b.featured) return a.featured ? -1 : 1;
    if (a.rich !== b.rich) return a.rich ? -1 : 1;
    return a.rel.localeCompare(b.rel);
  });

  const resolveReadmeLink = (target, rel) => {
    if (/^(https?:|mailto:|#)/i.test(target)) return target;
    const clean = target.replace(/^\/+/, '');
    return repoUrl(`examples/${rel}/${clean}`);
  };

  return { items, resolveReadmeLink };
}

module.exports = { loadExamples, autoTags };