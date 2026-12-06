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