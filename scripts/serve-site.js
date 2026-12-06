'use strict';

const http = require('http');
const fs = require('fs');
const path = require('path');

const root = path.join(process.cwd(), 'site', 'dist');
const port = Number(process.env.PORT || 4173);
const base = process.env.SITE_BASE || '/';
const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
};

const server = http.createServer((request, response) => {
  const url = new URL(request.url, `http://${request.headers.host || 'localhost'}`);
  let pathname = decodeURIComponent(url.pathname);
  if (base !== '/' && pathname.startsWith(base)) {
    pathname = pathname.slice(base.length - 1);
  }
  if (pathname === '/') pathname = '/index.html';
  if (pathname.endsWith('/')) pathname += 'index.html';
  const file = path.join(root, pathname);
  if (!file.startsWith(root)) {
    response.writeHead(403);
    response.end('Forbidden');
    return;
  }
  fs.readFile(file, (error, data) => {
    if (error) {
      const fallback = path.join(root, '404.html');
      fs.readFile(fallback, (fallbackError, fallbackData) => {
        response.writeHead(404, { 'Content-Type': 'text/html; charset=utf-8' });
        response.end(fallbackError ? 'Not found' : fallbackData);
      });
      return;
    }
    response.writeHead(200, {
      'Content-Type': types[path.extname(file)] || 'application/octet-stream',
      'Cache-Control': 'no-store',
    });
    response.end(data);
  });
});

server.listen(port, () => {
  console.log(`Sublimation Omega site: http://localhost:${port}/`);
});