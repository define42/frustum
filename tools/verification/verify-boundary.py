"""Check walking prefetch and verify that rebasing at Z=64 leaves grass unchanged.

Run after npm run world with Python Playwright, Pillow and Chromium.
"""

import argparse
import io
import shutil
import traceback
from pathlib import Path

from PIL import Image, ImageChops, ImageStat
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]

# Replace only the start of the animation loop. The normal viewer builds the
# scene and chooses detail. Without frame(), no distant worker pages upload.
CAPTURE = """
  window.checkStreaming = async () => {
    // Exercise the real blob worker and Wasm module. Compare the packed
    // variants after local mesh IDs have been resolved on the main thread.
    const stage = renderer.stageChunk.bind(renderer), use = renderer.useChunk.bind(renderer);
    let staged = 0, used = 0;
    const same = (a,b) => a.length === b.length && a.every((v,i) => v === b[i]);
    renderer.stageChunk = (x,z,records,selectors,levels) => {
      const expected = sceneChunk(x,z), masks = [];
      expected.levels = levels;
      if (!same(records,chunkRecords(expected,masks)) || !same(selectors,masks))
        throw Error('Worker packing mismatch at ' + [x,z]);
      stage(x,z,records,selectors,levels);
      staged++;
    };
    renderer.useChunk = (...args) => {
      const found = use(...args);
      if (found) used++;
      return found;
    };
    function move(p) {
      const [x,z] = walkingWindow(p,p);
      stream(x,z,2,3,[p-x*64,14,p-z*64]);
      if (cache.size !== 25) throw Error('Incomplete walking window');
    }
    move(32);
    move(34);
    for (let i=0; i<300 && staged<11; i++) {
      move(60);
      await new Promise(resolve => setTimeout(resolve,10));
    }
    if (staged !== 11 || anchor.cx || anchor.cz) throw Error('Missing diagonal prefetch');
    for (const [p,center,count] of [[80,1,9],[47,0,18]]) {
      for (let i=0; i<30 && anchor.cx !== center; i++) move(p);
      if (anchor.cx !== center || anchor.cz !== center || used !== count || staged !== 11)
        throw Error('Expected prepared crossing at ' + p + ', used ' + used + ' chunks');
    }
    delete renderer.stageChunk;
    delete renderer.useChunk;
    preload.clear();
    cache.clear();
    anchor = null;
  };
  const grass = sceneChunk(-1, 1).tiles.find(t =>
    t.biome === 'grassland' && !t.shore && !t.basin && !t.column && !t.feature && !t.water);
  if (!grass) throw Error('Missing flat grass fixture');
  const ground = grass.elevation / 3;
  renderer.setSolarTick(6720);
  renderer.setShadows(false, false);
  window.captureBoundary = cz => {
    sceneChunk = (x, z) => ({x, z, tiles: Array(64).fill(grass)});
    // Keep the eye 4.65 studs above the same patch at world Z=64 in both origins.
    const cx = -1, x = -7.8 - cx*64, y = ground + 4.65, z = 64 - cz*64;
    const eye = [x, y, z];
    stream(cx, cz, 2, 3, eye);
    renderer.walk(eye, [x-.14, y-.03, z-1], 68*rad, innerWidth/innerHeight, 0, [x, ground + .14, z]);
    if (!renderer.render() || !renderer.triangles || renderer.shadowTriangles)
      throw Error('Expected an unshadowed walking frame');
    return renderer.backend;
  };
"""


def check(pw, args, html, backend):
    flags = ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"]
    if backend == "webgpu":
        flags += [
            "--enable-unsafe-webgpu",
            "--enable-features=Vulkan,UseSkiaRenderer",
            "--use-vulkan=swiftshader",
        ]
    browser = pw.chromium.launch(executable_path=args.chromium, args=flags)
    try:
        page = browser.new_page(viewport={"width": 900, "height": 480})
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
        if backend == "webgl2":
            page.add_init_script("Object.defineProperty(navigator, 'gpu', {value: undefined})")
        url = "http://127.0.0.1/boundary"
        page.route(url, lambda route: route.fulfill(body=html, content_type="text/html"))
        page.goto(url)
        page.add_style_tag(content="#game > *:not(#scene) {display: none !important}")
        page.wait_for_function(
            "typeof window.captureBoundary === 'function' || document.querySelector('#status').textContent.includes('Unable')"
        )
        assert not errors, errors
        status = page.locator("#status").text_content()
        assert "Unable" not in status, status
        page.evaluate("checkStreaming()")
        frames = []
        for cz in (0, 1):
            actual = page.evaluate("cz => captureBoundary(cz)", cz)
            assert actual == backend, f"Expected {backend}, got {actual}"
            path = args.out / f"{backend}-boundary-{cz}.png"
            image = Image.open(io.BytesIO(page.screenshot(path=path))).convert("RGB")
            # This strip covers the visible stud transition, excluding the sky,
            # far edge of the local scene and the character in the foreground.
            middle = image.crop((150, 245, 750, 290))
            assert max(ImageStat.Stat(middle).stddev) > 2, f"Blank terrain in {path}"
            frames.append(middle)
        assert not errors, errors
        delta = ImageStat.Stat(ImageChops.difference(*frames)).mean
        print(backend, "mean absolute RGB change", [round(v, 3) for v in delta], flush=True)
        assert max(delta) < 0.1, f"Terrain changed at Z=64, see {args.out}"
    finally:
        browser.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--html", type=Path, default=ROOT / "target/world/index.html")
    parser.add_argument("--backend", choices=["webgpu", "webgl2", "both"], default="both")
    parser.add_argument("--out", type=Path, default=ROOT / "target/renderer-check")
    parser.add_argument("--chromium", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    html = args.html.read_text()
    if html.count("  frame(0);") != 1:
        raise ValueError(f"Expected bundled viewer startup in {args.html}")
    html = html.replace("  frame(0);", CAPTURE)
    failed = []
    with sync_playwright() as pw:
        for backend in (["webgl2", "webgpu"] if args.backend == "both" else [args.backend]):
            try:
                check(pw, args, html, backend)
            except Exception:
                traceback.print_exc()
                failed.append(backend)
    if failed:
        raise SystemExit("Failed boundary checks: " + ", ".join(failed))


if __name__ == "__main__":
    main()
