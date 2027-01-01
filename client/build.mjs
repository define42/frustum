// Bundle the Rust world generator, renderer and content pack into one offline file.
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { IOR_VALUES, MATERIAL_DEFAULTS, ROUGHNESS_VALUES } from '../src/brick-id.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
process.chdir(root);
const cargo = (...args) => execFileSync('cargo', args, { stdio: 'inherit' });
const read = file => readFileSync(file, 'utf8');
const b64 = file => readFileSync(file).toString('base64');
// Keep HTML script delimiters inside JS strings from changing the parser's state.
const inlineScript = source => source.replace(/<(?=!--|\/?script\b)/gi, '\\x3c');
const wasmDir = 'target/wasm32-unknown-unknown/release';
const output = 'target/world';
mkdirSync(output, { recursive: true });
const staging = mkdtempSync(output + '/build-');
try {
  for (const name of ['frustum-world', 'frustum-renderer']) {
    cargo('build', '--locked', '-p', name, '--target', 'wasm32-unknown-unknown', '--lib', '--release');
  }
  cargo('run', '--locked', '-p', 'frustum-bindgen', '--', join(wasmDir, 'frustum_renderer.wasm'), staging);
  cargo('run', '--locked', '-p', 'frustum-content', '--', 'compile',
    process.argv[2] ?? 'examples/world/content', join(staging, 'world.frcp'));
  const wasm = b64(join(wasmDir, 'frustum_world.wasm'));
  const renderer = b64(join(staging, 'renderer_bg.wasm'));
  const pack = b64(join(staging, 'world.frcp'));
  // Validate both the current generator and the packaged tours with the
  // exact Wasm module and content pack that the offline viewer will use.
  const runtime = (await WebAssembly.instantiate(Buffer.from(wasm, 'base64'))).instance.exports;
  const bytes = Buffer.from(pack, 'base64');
  const initialize = save => {
    const data = save ? Buffer.concat([bytes, Buffer.from(JSON.stringify(save))]) : bytes;
    const ptr = runtime.reserve_input(data.length);
    if (!ptr) throw new Error('Content is too large');
    new Uint8Array(runtime.memory.buffer, ptr, data.length).set(data);
    const start = runtime.init_world(0, bytes.length);
    const result = JSON.parse(Buffer.from(runtime.memory.buffer, start, runtime.output_len()).toString());
    if (result.error) throw new Error(result.error);
    return result;
  };
  const fresh = initialize();
  // Example routes are content too. Custom packs may omit their biomes.
  const colors = runtime.read_map_colors();
  const palette = JSON.parse(Buffer.from(runtime.memory.buffer,colors,runtime.output_len()).toString());
  const example = name => {
    const save = JSON.parse(read('examples/world/' + name + '.json'));
    return fresh.contentChecksum === save.contentChecksum ? initialize(save) : null;
  };
  // Tours preserve the authored world and its scales.
  const tours = JSON.parse(read('examples/world/tours.json'))
    .filter(t => Object.hasOwn(palette.biomes,t.biome))
    .flatMap(({seed,generatorVersion,world,...tour}) => {
      const save = world ? example(world)
        : initialize({contentChecksum:fresh.contentChecksum,seed,generatorVersion,edits:[]});
      return save ? [{...tour,save}] : [];
    });
  const village = example('riverbank'), trail = example('trail'), harbor = example('harbor');
  const scripts = ['sound', 'avatar', 'walk', 'mining', 'performance', 'diagnostics', 'multiplayer', 'landscape', 'lighting', 'chunks', 'particles', 'preload', 'viewer'].map(name => read('client/' + name + '.mjs'));
  const chunkWorker = read('client/chunks.mjs') + '\n' + read('client/chunk-worker.mjs');
  // Encode the ID's finish in the existing instance float. For nonstandard
  // IORs, store roughness in whole percent and Fresnel F0 in the fraction.
  const finishes = IOR_VALUES.map((ior, code) => {
    const f0 = ((ior - 1) / (ior + 1)) ** 2;
    return ROUGHNESS_VALUES.map(r => code === MATERIAL_DEFAULTS.iorCode
      ? -1 - r : -3 - Math.round(100 * r) - f0);
  });
  const assets = {
    // Sort by build time, with a unique suffix for concurrent builds.
    VERSION: Date.now() + '-' + randomBytes(8).toString('hex'),
    RUNTIME: JSON.stringify({ wasm, renderer, pack, village, trail, harbor, tours, finishes, chunkWorker }).replaceAll('<', '\\u003c'),
    STYLE: read('client/style.css').replace('INTER_FONT', b64('web/inter.woff2')),
    BINDINGS: inlineScript(read(join(staging, 'renderer.js'))),
    SCRIPT: inlineScript(scripts.join('\n')),
    LICENSE: read('web/Inter-LICENSE.txt'),
  };
  const html = read('client/index.html').replace(/@@(\w+)@@/g, (_, key) => assets[key]);
  writeFileSync(join(staging, 'index.html'), html);
  for (const file of ['index.html', 'world.frcp']) renameSync(join(staging, file), join(output, file));
  copyFileSync(join(output, 'index.html'), 'web/world.html');
  console.log('Built Frustum client', assets.VERSION);
  console.log('Open target/world/index.html to explore the world offline.');
} finally {
  rmSync(staging, { recursive: true, force: true });
}
