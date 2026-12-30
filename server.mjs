import { readFile, realpath } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// Each root ends with a path separator, including when Three.js is installed
// in an ancestor directory. Never serve the project root or all of node_modules.
const roots = {
  web: fileURLToPath(new URL('./web/', import.meta.url)),
  src: fileURLToPath(new URL('./src/', import.meta.url)),
  three: fileURLToPath(new URL('../', import.meta.resolve('three'))),
};
const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.webp': 'image/webp',
  '.woff2': 'font/woff2',
};

export function createPlaygroundServer() {
  return createServer(async (req, res) => {
    res.setHeader('Cache-Control', 'no-store');
    res.setHeader('X-Content-Type-Options', 'nosniff');
    if (req.method !== 'GET' && req.method !== 'HEAD') {
      return res.writeHead(405, { Allow: 'GET, HEAD' }).end();
    }

    try {
      const path = decodeURIComponent(req.url.split('?')[0]);
      const route = ['/', '/studio', '/studio/'].includes(path) ? '/web/index.html' : path;
      const match = /^\/(web|src|three)\/([\w.-]+(?:\/[\w.-]+)*)$/.exec(route);
      const type = types[extname(route)];
      if (!match || !type || route.includes('/.')) return res.writeHead(404).end();

      const root = roots[match[1]];
      const file = await realpath(join(root, match[2]));
      if (!file.startsWith(root)) return res.writeHead(404).end();
      const data = await readFile(file);
      res.writeHead(200, { 'Content-Type': type, 'Content-Length': data.length });
      res.end(req.method === 'HEAD' ? undefined : data);
    } catch (error) {
      res.writeHead(error instanceof URIError ? 400 : 404).end();
    }
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const server = createPlaygroundServer();
  server.listen(Number(process.env.PORT ?? 4173), '127.0.0.1', () => {
    console.log(`Frustum is running at http://127.0.0.1:${server.address().port}/`);
  });
}
