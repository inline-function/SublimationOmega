'use strict';

const { highlightCode } = require('./highlight');

function escapeHtml(value) {
  return String(value)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function splitTableRow(line) {
  let text = line.trim();
  if (text.startsWith('|')) text = text.slice(1);
  if (text.endsWith('|')) text = text.slice(0, -1);
  const cells = [];
  let current = '';
  let inCode = false;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === '`') inCode = !inCode;
    if (ch === '|' && !inCode) {
      cells.push(current.trim());
      current = '';
    } else {
      current += ch;
    }
  }
  cells.push(current.trim());
  return cells;
}

function isTableSeparator(line) {
  return /^\s*\|?[\s:|-]+\|[\s:|-]*$/.test(line) && line.includes('-');
}

function slugify(text) {
  const plain = text.replace(/<[^>]*>/g, '').trim().toLowerCase();
  const slug = plain
    .replace(/[^\p{L}\p{N}\s-]/gu, '')
    .replace(/\s+/g, '-')
    .replace(/-+/g, '-')
    .replace(/^-|-$/g, '');
  return slug || 'section';
}

function renderInline(text, options = {}) {
  const codes = [];
  let value = String(text).replace(/`([^`]+)`/g, (_, code) => {
    codes.push(`<code>${escapeHtml(code)}</code>`);
    return `\u0000CODE${codes.length - 1}\u0000`;
  });
  value = escapeHtml(value);

  if (options.resolveLink) {
    value = value.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (whole, label, target) => {
      const href = options.resolveLink(target);
      if (!href) return label;
      const external = /^https?:/i.test(href);
      const attrs = external ? ' target="_blank" rel="noopener"' : '';
      return `<a href="${escapeHtml(href)}"${attrs}>${label}</a>`;
    });
  }

  value = value.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  value = value.replace(/(^|[\s(])\*([^*\n]+)\*(?=[\s).,;:!?]|$)/g, '$1<em>$2</em>');
  value = value.replace(/\u0000CODE(\d+)\u0000/g, (_, index) => codes[Number(index)]);
  return value;
}

function codeBlock(code, lang, label) {
  const language = (lang || 'text').toLowerCase();
  const highlighted = highlightCode(code, language);
  const lines = highlighted.split('\n');
  const body = lines
    .map((line) => `<span class="line">${line || '&#8203;'}</span>`)
    .join('');
  const caption = label || language;
  return `<div class="code-block" data-lang="${escapeHtml(language)}">
<div class="code-bar"><span class="code-lang">${escapeHtml(caption)}</span><button class="copy-btn" type="button" data-copy-code>COPY</button></div>
<pre class="code"><code>${body}</code></pre>
</div>`;
}

function renderMarkdown(markdown, options = {}) {
  const source = String(markdown).replace(/\r\n/g, '\n');
  const lines = source.split('\n');
  const html = [];
  const headings = [];
  const usedIds = new Set();
  let index = 0;

  const makeId = (text) => {
    const base = slugify(text);
    let id = base;
    let n = 2;
    while (usedIds.has(id)) {
      id = `${base}-${n}`;
      n += 1;
    }
    usedIds.add(id);
    return id;
  };

  const isBlockStart = (line, next) =>
    /^\s*$/.test(line) ||
    /^```|^~~~/.test(line.trim()) ||
    /^#{1,6}\s+/.test(line) ||
    /^\s*>/.test(line) ||
    /^\s*([-*]|\d+\.)\s+/.test(line) ||
    /^\s*---+\s*$/.test(line) ||
    (/^\s*\|/.test(line) && next !== undefined && isTableSeparator(next));

  while (index < lines.length) {
    const line = lines[index];
    if (/^\s*$/.test(line)) {
      index += 1;
      continue;
    }

    const fence = line.match(/^\s*(```|~~~)\s*([^\s`]*)?/);
    if (fence) {
      const marker = fence[1];
      const lang = fence[2] || 'text';
      const body = [];
      index += 1;
      while (index < lines.length && !lines[index].trim().startsWith(marker)) {
        body.push(lines[index]);
        index += 1;
      }
      if (index < lines.length) index += 1;
      html.push(codeBlock(body.join('\n'), lang));
      continue;
    }

    const heading = line.match(/^(#{1,6})\s+(.*)$/);
    if (heading) {
      const level = heading[1].length;
      const text = heading[2].trim();
      const id = makeId(text);
      const inner = renderInline(text, options);
      html.push(`<h${level} id="${escapeHtml(id)}">${inner}</h${level}>`);
      if (level >= 2 && level <= 3) {
        headings.push({ level, text: text.replace(/[*`]/g, ''), id });
      }
      index += 1;
      continue;
    }

    if (/^\s*---+\s*$/.test(line)) {
      html.push('<hr>');
      index += 1;
      continue;
    }

    if (/^\s*\|/.test(line) && index + 1 < lines.length && isTableSeparator(lines[index + 1])) {
      const header = splitTableRow(line);
      index += 2;
      const rows = [];
      while (index < lines.length && /^\s*\|/.test(lines[index])) {
        rows.push(splitTableRow(lines[index]));
        index += 1;
      }
      const head = header.map((cell) => `<th>${renderInline(cell, options)}</th>`).join('');
      const body = rows
        .map((row) => `<tr>${row.map((cell) => `<td>${renderInline(cell, options)}</td>`).join('')}</tr>`)
        .join('\n');
      html.push(`<div class="table-wrap"><table><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table></div>`);
      continue;
    }

    if (/^\s*>/.test(line)) {
      const body = [];
      while (index < lines.length && /^\s*>/.test(lines[index])) {
        body.push(lines[index].replace(/^\s*>\s?/, ''));
        index += 1;
      }
      html.push(`<blockquote>${renderInline(body.join(' '), options)}</blockquote>`);
      continue;
    }

    const listMatch = line.match(/^\s*([-*]|\d+\.)\s+(.*)$/);
    if (listMatch) {
      const ordered = /^\d+\.$/.test(listMatch[1]);
      const items = [];
      while (index < lines.length) {
        const match = lines[index].match(/^\s*([-*]|\d+\.)\s+(.*)$/);
        if (!match || /^\d+\.$/.test(match[1]) !== ordered) break;
        let item = match[2];
        index += 1;
        while (
          index < lines.length &&
          /^\s{2,}\S/.test(lines[index]) &&
          !/^\s*([-*]|\d+\.)\s+/.test(lines[index])
        ) {
          item += ` ${lines[index].trim()}`;
          index += 1;
        }
        items.push(`<li>${renderInline(item, options)}</li>`);
      }
      html.push(ordered ? `<ol>${items.join('')}</ol>` : `<ul>${items.join('')}</ul>`);
      continue;
    }

    const paragraph = [line];
    index += 1;
    while (index < lines.length && !isBlockStart(lines[index], lines[index + 1])) {
      paragraph.push(lines[index]);
      index += 1;
    }
    html.push(`<p>${renderInline(paragraph.join(' '), options)}</p>`);
  }

  return { html: html.join('\n'), headings };
}

module.exports = { renderMarkdown, renderInline, escapeHtml, slugify, codeBlock };
