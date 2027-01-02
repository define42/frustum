"""Measure the bundled walking renderer with Playwright + Chromium SwiftShader.

Run after npm run world. Optional --baseline points to a pre-solar world HTML.
Each advancing group simulates four 32 Hz frames per 8 Hz sun tick. No sleeping.
Times include WebGL 2 pixel readback or WebGPU queue completion, not display
presentation. Compare within one backend. These are not hardware FPS estimates.
"""

import argparse
import shutil
from pathlib import Path
from statistics import mean, median

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]

RUN = """async ([backend, baseline, frames]) => {
  let queue;
  if (backend === 'webgl2') {
    Object.defineProperty(navigator, 'gpu', {value: undefined});
  } else {
    const request = GPUAdapter.prototype.requestDevice;
    GPUAdapter.prototype.requestDevice = async function(...args) {
      const device = await request.apply(this, args);
      device.addEventListener('uncapturederror', e => console.error(e.error.message));
      queue = device.queue;
      return device;
    };
  }
  const bytes = JSON.parse(document.querySelector('#assets').textContent).renderer;
  await wasm_bindgen({module_or_path: Uint8Array.from(atob(bytes), c => c.charCodeAt(0))});
  const canvas = document.querySelector('#scene');
  const r = await wasm_bindgen.Renderer.create(canvas);
  if (r.backend !== backend) throw Error('Got ' + r.backend);
  r.resize(512, 384, 1);
  const gl = queue ? null : canvas.getContext('webgl2');
  const pixel = new Uint8Array(4);

  // The same ground tiles, walls and open sky on every run. No streaming,
  // animated players or variable LOD. Mesh zero is the renderer's unit cube.
  const scene = [];
  for (let x = -64; x < 128; x += 8) for (let z = -64; z < 128; z += 8) {
    scene.push(0,x,-1,z,8,1,8,.35,.55,.18,3);
    if (x % 24 === 0 && z % 16 === 0) {
      for (let y = 0; y < 9; y++) scene.push(0,x,y,z,6,1,4,.72,.28,.14,-1.3);
    }
  }
  r.scene(new Float32Array(scene), 3);
  r.walk([32,7,64], [32,8,0], 1.15, 4/3, 0, [0,-100,0]);
  const modes = baseline ? [['baseline']] : [
    ['fixed', true, true, false], ['advancing', true, true, true],
    ['sun only', true, false, true], ['cloud only', false, true, true],
    ['neither', false, false, true]
  ];
  const results = [];
  for (const [mode, sun, cloud, advance] of modes) {
    if (!baseline) r.setShadows(sun, cloud);
    const times = [];
    let updates = 0, shadow = 0;
    for (let i = -4; i < frames; i++) {
      const start = performance.now();
      if (!baseline) r.setSolarTick(2400 + (advance ? Math.floor(i/4) : 0));
      if (!r.render()) throw Error('Frame skipped');
      if (queue) await queue.onSubmittedWorkDone();
      else gl.readPixels(0,0,1,1,gl.RGBA,gl.UNSIGNED_BYTE,pixel);
      const elapsed = performance.now() - start;
      if (r.lost || (gl && gl.getError())) throw Error('Renderer error');
      if (i < 0) continue;
      times.push(elapsed);
      if (r.shadowTriangles) updates++;
      shadow += r.shadowTriangles;
    }
    results.push({mode, times, updates, shadow});
  }
  return {samples:r.samples, results};
}"""


def measure(browser, backend, path, frames, baseline):
    # Load the generated bindings and assets without starting the game loop.
    html, sep, _ = path.read_text().partition('<script type="module">')
    if not sep:
        raise ValueError(f"Expected bundled world HTML in {path}")
    page = browser.new_page()
    errors = []
    page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
    url = "http://127.0.0.1/benchmark"
    page.route(url, lambda route: route.fulfill(body=html, content_type="text/html"))
    page.goto(url)
    data = page.evaluate(RUN, [backend, baseline, frames])
    page.close()
    if errors:
        raise RuntimeError(errors)
    for row in data["results"]:
        print(f"{backend:7} {data['samples']}x {row['mode']:10} "
              f"mean {mean(row['times']):7.2f} ms  median {median(row['times']):7.2f} ms  "
              f"shadow passes {row['updates']}/{frames}  "
              f"shadow triangles/frame {row['shadow']/frames:,.0f}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--html", type=Path, default=ROOT / "target/world/index.html")
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--chromium", default=shutil.which("chromium"))
    parser.add_argument("--backend", choices=["webgl2", "webgpu", "both"], default="both")
    parser.add_argument("--frames", type=int, default=16)
    args = parser.parse_args()
    if args.frames < 4 or args.frames % 4:
        parser.error("--frames must be a positive multiple of four")
    print("SwiftShader, 512 × 384, four warmup frames per mode, synchronized frame times.")
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium, args=[
            "--enable-unsafe-swiftshader", "--use-angle=swiftshader", "--enable-unsafe-webgpu",
            "--enable-features=Vulkan,UseSkiaRenderer", "--use-vulkan=swiftshader",
        ])
        for backend in (["webgl2", "webgpu"] if args.backend == "both" else [args.backend]):
            if args.baseline:
                measure(browser, backend, args.baseline, args.frames, True)
            measure(browser, backend, args.html, args.frames, False)
        browser.close()


if __name__ == "__main__":
    main()
