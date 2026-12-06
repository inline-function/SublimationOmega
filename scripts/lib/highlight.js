'use strict';

function escapeHtml(value) {
  return String(value)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

const KEYWORDS = new Set([
  'fun', 'struct', 'type', 'trait', 'when', 'if', 'else', 'do', 'var', 'axiom',
  'theorem', 'root', 'mount', 'with', 'apply', 'run', 'is', 'forall', 'exists',
  'return', 'import', 'let', 'in', 'true', 'false', 'and', 'or', 'not',
]);

const TYPES = new Set([
  'Nat', 'Int', 'Rat', 'Str', 'Bool', 'Null', 'Any', 'IO', 'List', 'Option',
  'Result', 'Map', 'Set', 'Unit', 'Self', 'Never',
]);

const SYMBOLS = new Set(['∴', '∵', '∀', '∃', '→', '←', '↔', '∧', '∨', '¬', '∈', '∉', '≠', '≤', '≥', 'Ω', 'ω']);

function span(kind, text) {
  return `<span class="tok-${kind}">${escapeHtml(text)}</span>`;
}

function highlightSubl(code) {
  let out = '';
  let i = 0;
  while (i < code.length) {
    const ch = code[i];
    const rest = code.slice(i);

    if (ch === '/' && code[i + 1] === '/') {
      let end = code.indexOf('\n', i);
      if (end === -1) end = code.length;
      out += span('comment', code.slice(i, end));
      i = end;
      continue;
    }

    if (ch === '"') {
      let j = i + 1;
      while (j < code.length) {
        if (code[j] === '\\') {
          j += 2;
          continue;
        }
        if (code[j] === '"') {
          j += 1;
          break;
        }
        if (code[j] === '\n') break;
        j += 1;
      }
      out += span('string', code.slice(i, j));
      i = j;
      continue;
    }

    if (/[0-9]/.test(ch)) {
      const match = rest.match(/^[0-9]+(?:\.[0-9]+)?/);
      out += span('number', match[0]);
      i += match[0].length;
      continue;
    }

    if (/[A-Za-z_]/.test(ch)) {
      const match = rest.match(/^[A-Za-z_][A-Za-z0-9_]*/);
      const word = match[0];
      i += word.length;
      if (KEYWORDS.has(word)) {
        out += span('keyword', word);
      } else if (TYPES.has(word)) {
        out += span('type', word);
      } else {
        const after = code.slice(i).match(/^\s*\(/);
        out += span(after ? 'function' : 'ident', word);
      }
      continue;
    }

    if (SYMBOLS.has(ch)) {
      out += span('symbol', ch);
      i += 1;
      continue;
    }

    if (/[=+\-*/<>!&|^~%]/.test(ch)) {
      out += span('op', ch);
      i += 1;
      continue;
    }

    if (/[(){}[\],:;.]/.test(ch)) {
      out += span('punct', ch);
      i += 1;
      continue;
    }

    out += escapeHtml(ch);
    i += 1;
  }
  return out;
}

function highlightPlain(code) {
  return escapeHtml(code);
}

function highlightCode(code, lang) {
  const language = String(lang || 'text').toLowerCase();
  if (language === 'subl' || language === 'sublimation' || language === 'omega') {
    return highlightSubl(code);
  }
  if (language === 'powershell' || language === 'bash' || language === 'sh' || language === 'shell') {
    return code
      .split('\n')
      .map((line) => {
        if (/^\s*#/.test(line)) return span('comment', line);
        return line
          .split(/(\s+)/)
          .map((part) => {
            if (/^cargo$|^node$|^npm$|^git$|^curl$/.test(part)) return span('keyword', part);
            if (/^-{1,2}[A-Za-z]/.test(part)) return span('op', part);
            if (/^".*"$/.test(part)) return span('string', part);
            return escapeHtml(part);
          })
          .join('');
      })
      .join('\n');
  }
  return highlightPlain(code);
}

module.exports = { highlightCode, escapeHtml };