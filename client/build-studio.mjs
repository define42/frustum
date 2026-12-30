// Build the same Studio UI used by npm start as one offline page for the Rust server.
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild-wasm';
import { presets } from '../web/parameters.mjs';

process.chdir(fileURLToPath(new URL('../', import.meta.url)));
const read = file => readFileSync(file, 'utf8');
const dataURL = (file, type) => 'data:' + type + ';base64,' + readFileSync(file).toString('base64');
const samples = Object.fromEntries(Object.keys(presets).map(name => {
  const key = name.toLowerCase();
  return [key, dataURL('web/samples/' + key + '.svg', 'image/svg+xml')];
}));
const { outputFiles } = await build({
  entryPoints: ['web/app.mjs'],
  bundle: true,
  format: 'esm',
  target: 'es2022',
  minify: true,
  write: false,
  define: { STUDIO_SAMPLES: JSON.stringify(samples) },
});
const css = read('web/studio.css').replace('./inter.woff2', dataURL('web/inter.woff2', 'font/woff2'));
const licenses = read('node_modules/three/LICENSE') + '\n' + read('web/Inter-LICENSE.txt');
const html = read('web/index.html')
  .replaceAll('/web/mark.svg', dataURL('web/mark.svg', 'image/svg+xml'))
  .replace('<link rel="stylesheet" href="/web/studio.css">', () => '<style>' + css + '</style>')
  .replace(/<script type="importmap">[\s\S]*?<\/script>/, () => '<script type="text/plain">' + licenses + '</script>')
  .replace('<script type="module" src="/web/app.mjs"></script>', () => '<script type="module">' + outputFiles[0].text + '</script>');
if (/<(?:script|link|img)\b[^>]*\b(?:src|href)="(?!data:)|type="importmap"|url\(\.\//i.test(html)) {
  throw new Error('Brick Studio still references external assets');
}

mkdirSync('target/world', { recursive: true });
const out = 'target/world/studio.html';
writeFileSync(out + '.' + process.pid, html);
renameSync(out + '.' + process.pid, out);
console.log('Built ' + out);
