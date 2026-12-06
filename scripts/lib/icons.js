'use strict';

const ICONS = {
  terminal: [
    [1, 2, 14, 2], [1, 12, 14, 2], [1, 4, 2, 8], [13, 4, 2, 8],
    [4, 6, 2, 2], [5, 8, 2, 2], [4, 10, 2, 2], [8, 10, 5, 2],
  ],
  ledger: [
    [2, 1, 2, 14], [4, 1, 10, 2], [4, 13, 10, 2],
    [6, 5, 7, 2], [6, 8, 6, 2], [6, 11, 4, 2], [13, 3, 1, 10],
  ],
  tree: [
    [7, 1, 2, 2], [4, 4, 2, 2], [10, 4, 2, 2], [7, 6, 2, 2],
    [2, 8, 2, 2], [6, 8, 2, 2], [9, 8, 2, 2], [12, 8, 2, 2],
    [2, 10, 2, 4], [6, 10, 2, 4], [9, 10, 2, 4], [12, 10, 2, 4],
  ],
  gate: [
    [2, 1, 2, 14], [12, 1, 2, 14], [4, 3, 8, 2], [4, 7, 8, 2],
    [6, 5, 2, 2], [10, 5, 2, 2], [1, 13, 14, 2],
  ],
  brackets: [
    [4, 2, 2, 2], [3, 4, 2, 8], [4, 12, 2, 2],
    [12, 2, 2, 2], [13, 4, 2, 8], [12, 12, 2, 2],
  ],
  shapes: [
    [1, 9, 6, 2], [2, 11, 6, 2], [3, 13, 6, 2], [1, 3, 2, 2], [1, 3, 6, 2], [5, 3, 2, 6], [1, 7, 6, 2],
    [9, 2, 6, 2], [9, 8, 6, 2], [9, 2, 2, 8], [13, 2, 2, 8],
  ],
  pipeline: [
    [1, 6, 4, 4], [6, 7, 2, 2], [8, 5, 3, 6], [11, 7, 2, 2], [13, 4, 2, 8],
  ],
  cartridge: [
    [2, 2, 12, 12], [4, 1, 8, 2], [4, 5, 8, 4], [4, 11, 3, 2], [9, 11, 3, 2],
    [3, 3, 2, 2], [11, 3, 2, 2],
  ],
  calculator: [
    [2, 1, 12, 14], [4, 3, 8, 3], [4, 8, 2, 2], [7, 8, 2, 2], [10, 8, 2, 2],
    [4, 11, 2, 2], [7, 11, 2, 2], [10, 11, 2, 2],
  ],
  shield: [
    [7, 1, 2, 2], [5, 3, 6, 2], [4, 5, 8, 2], [4, 7, 8, 2], [5, 9, 6, 2],
    [6, 11, 4, 2], [7, 13, 2, 2], [7, 5, 2, 4],
  ],
};

const ALIASES = {
  adt: 'cartridge',
  contracts: 'shield',
  proofs: 'tree',
  traits: 'pipeline',
  io: 'terminal',
  collections: 'ledger',
  arithmetic: 'calculator',
  parser: 'brackets',
  termination: 'gate',
  'higher-order': 'pipeline',
  cartridge: 'cartridge',
};

function icon(name, size = 32, className = 'pixel-icon') {
  const key = ALIASES[name] || name || 'cartridge';
  const rects = ICONS[key] || ICONS.cartridge;
  const body = rects
    .map(([x, y, w, h]) => `<rect x="${x}" y="${y}" width="${w}" height="${h}"/>`)
    .join('');
  return `<svg class="${className}" width="${size}" height="${size}" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" shape-rendering="crispEdges">${body}</svg>`;
}

module.exports = { icon, ICONS };