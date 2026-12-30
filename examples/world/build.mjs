// Bundle the Rust generator, the content pack and Three.js into one offline file.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
process.chdir(root);
const cargo = (...args) => execFileSync('cargo', args, { stdio: 'inherit' });
const read = file => readFileSync(file, 'utf8');
const b64 = file => readFileSync(file).toString('base64');
const moduleUrl = code => 'data:text/javascript;base64,' + Buffer.from(code).toString('base64');
const three = file => read(new URL(file, import.meta.resolve('three')));
const output = 'target/world';
mkdirSync(output, { recursive: true });
const staging = mkdtempSync(output + '/build-');
try {
  cargo('build', '--locked', '-p', 'frustum-world', '--target', 'wasm32-unknown-unknown', '--lib', '--release');
  cargo('run', '--locked', '-p', 'frustum-content', '--', 'compile',
    process.argv[2] ?? 'examples/world/content', join(staging, 'world.frcp'));
  const wasm = b64('target/wasm32-unknown-unknown/release/frustum_world.wasm');
  const pack = b64(join(staging, 'world.frcp'));
  // Check that the library supplies the required world biomes before publishing the page.
  const runtime = (await WebAssembly.instantiate(Buffer.from(wasm, 'base64'))).instance.exports;
  const bytes = Buffer.from(pack, 'base64');
  const ptr = runtime.reserve_input(bytes.length);
  new Uint8Array(runtime.memory.buffer, ptr, bytes.length).set(bytes);
  const start = runtime.init_world(0, bytes.length);
  const result = JSON.parse(Buffer.from(runtime.memory.buffer, start, runtime.output_len()).toString());
  if (result.error) throw new Error(result.error);
  const example = name => {
    const save = JSON.parse(read('examples/world/' + name + '.json'));
    return result.contentChecksum === save.contentChecksum && result.generatorVersion === save.generatorVersion
      ? save : null;
  };
  const village = example('riverbank'), trail = example('trail'), harbor = example('harbor');
  const imports = {
    three: moduleUrl(three('three.module.min.js').replaceAll('./three.core.min.js', 'three/core')),
    'three/core': moduleUrl(three('three.core.min.js')),
  };
  const assets = {
    IMPORTS: JSON.stringify({ imports }), RUNTIME: JSON.stringify({ wasm, pack, village, trail, harbor }).replaceAll('<', '\\u003c'),
    STYLE: read('examples/world/style.css').replace('INTER_FONT', b64('web/inter.woff2')),
    SCRIPT: ['avatar', 'walk', 'multiplayer', 'viewer'].map(name => read('examples/world/' + name + '.mjs')).join('\n'),
    LICENSE: three('../LICENSE') + '\n' + read('web/Inter-LICENSE.txt'),
  };
  const html = read('examples/world/index.html').replace(/@@(\w+)@@/g, (_, key) => assets[key]);
  writeFileSync(join(staging, 'index.html'), html);
  for (const file of ['index.html', 'world.frcp']) renameSync(join(staging, file), join(output, file));
  copyFileSync(join(output, 'index.html'), 'web/world.html');
  console.log('Open target/world/index.html to explore the world offline.');
} finally {
  rmSync(staging, { recursive: true, force: true });
}
