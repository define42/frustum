"""Smoke-test the built viewer with Python Playwright, Pillow and Chromium.

Run after npm run world. Use --url http://127.0.0.1:4174 for a local
multiplayer server. The default tests both backends with software rendering.
"""

import argparse
import io
import shutil
import traceback
from pathlib import Path

from PIL import Image, ImageChops, ImageStat
from playwright.sync_api import Error, sync_playwright

ROOT = Path(__file__).resolve().parents[2]

# Watch errors on the actual device selected by wgpu. An additional request
# for a probe device would say little about the surface in use by the game.
WATCH_GPU = """
window.addEventListener('webglcontextlost', () => console.error('WebGL context lost'), true);
if (window.GPUAdapter) {
  const request = GPUAdapter.prototype.requestDevice;
  GPUAdapter.prototype.requestDevice = async function(...args) {
    const device = await request.apply(this, args);
    device.addEventListener('uncapturederror', e => console.error(e.error.message));
    device.lost.then(e => {
      if (e.reason !== 'destroyed') console.error('WebGPU device lost', e.message);
    });
    return device;
  };
}
"""


def open_viewer(page, args):
    if args.url:
        page.goto(args.url)
        page.locator("#online.connected").wait_for()
        return
    page.context.set_offline(True)
    try:
        page.goto(args.html.resolve().as_uri() + "#village")
    except Error as exc:
        if "ERR_BLOCKED_BY_ADMINISTRATOR" not in str(exc):
            raise
        # Some managed browsers disable file URLs. Fulfill just this one
        # request from disk, keeping a secure WebGPU origin and no network.
        print("file:// blocked by browser policy, using offline intercepted HTML", flush=True)
        local = "http://127.0.0.1/world/index.html"
        page.route(local, lambda r: r.fulfill(path=args.html, content_type="text/html"))
        page.goto(local + "#village")


def exercise(page, args, backend):
    previous = None

    def shot(name):
        nonlocal previous
        page.evaluate(
            "new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))"
        )
        path = args.out / f"{backend}-{name}.png"
        data = page.screenshot(path=path)
        # Sample only scenery. The HUD could make a blank canvas look detailed.
        image = Image.open(io.BytesIO(data)).convert("RGB")
        w, h = image.size
        sample = image.crop((w // 6, h // 5, w * 5 // 6, h * 2 // 3)).resize((128, 72))

        def edge_strength(dx, dy):
            edges = ImageChops.difference(sample, ImageChops.offset(sample, dx, dy))
            return max(ImageStat.Stat(edges).mean)

        # A close-up of the door can show only horizontal plank seams.
        detailed = edge_strength(1, 0) > 1 or (name == "closed" and edge_strength(0, 1) > 1)
        assert detailed, f"Blank scene in {path}"
        if previous is not None:
            diff = ImageChops.difference(sample, previous)
            assert max(ImageStat.Stat(diff).mean) > 4, f"Scene did not change in {path}"
        previous = sample
        print(path, page.locator("#coords").inner_text(), flush=True)

    def camera(label):
        page.wait_for_function(
            "s => document.querySelector('#cameraMode span').textContent === s", arg=label
        )

    open_viewer(page, args)
    page.wait_for_function("""() =>
      (document.querySelector('#scene').dataset.backend && document.querySelector('#coords').textContent)
      || document.querySelector('#status').textContent.startsWith('Unable')""")
    canvas = page.locator("#scene")
    actual = canvas.get_attribute("data-backend")
    assert actual == backend, (backend, actual, page.locator("#status").text_content())
    expected = "wgpu · WebGPU" if backend == "webgpu" else "wgpu · WebGL 2"
    assert page.locator("#backend").text_content() == expected
    canvas.focus()
    camera("Chase")
    shot("chase")
    page.keyboard.press("v")
    camera("First person")
    shot("first")

    start = page.locator("#coords").inner_text()
    page.keyboard.down("w")
    try:
        page.wait_for_function("p => document.querySelector('#coords').textContent !== p", arg=start)
        if not args.url:
            page.locator("#door").wait_for()
    finally:
        page.keyboard.up("w")
    if not args.url:
        # The Harbor Row house starts open. Exercise both door states offline.
        for label, name in [("Open door", "closed"), ("Close door", "entrance")]:
            page.keyboard.press("e")
            page.wait_for_function(
                "s => document.querySelector('#door span').textContent === s", arg=label
            )
            shot(name)
    page.keyboard.press("r")
    page.wait_for_function("p => document.querySelector('#coords').textContent === p", arg=start)

    page.keyboard.press("v")
    camera("Explorer")
    page.mouse.move(380, 240)
    page.mouse.down()
    page.mouse.move(480, 260, steps=3)
    page.mouse.up()
    shot("explorer")
    page.locator("#mapView").click()
    page.locator('#mapView[aria-pressed="true"]').wait_for()
    shot("map")
    # Pick a plot four tiles east of centre in the north-up map.
    before = page.locator("#coords").inner_text()
    canvas.click(position={"x": 576, "y": 300})
    page.wait_for_function("p => document.querySelector('#coords').textContent !== p", arg=before)
    page.locator("#mapView").click()

    if not args.url:
        page.locator("#seed").fill("17427")
        page.locator("#seed").press("Enter")
        page.wait_for_function("document.querySelector('#coords').textContent === 'Plot 0, 0'")
        shot("seed")
        page.locator("#help").click()
        page.locator("#harbor").click()
        camera("Chase")
        page.wait_for_function("p => document.querySelector('#coords').textContent === p", arg=start)
        shot("return")


def check(pw, args, backend):
    flags = ["--enable-unsafe-swiftshader", "--use-angle=swiftshader"]
    if backend == "webgpu":
        flags += [
            "--enable-unsafe-webgpu",
            "--enable-features=Vulkan,UseSkiaRenderer",
            "--use-vulkan=swiftshader",
        ]
    browser = pw.chromium.launch(executable_path=args.chromium, args=flags)
    errors = []

    def report(message):
        errors.append(str(message)[:1200])
        print(backend, errors[-1], flush=True)

    def console(msg):
        if msg.type == "error":
            report(msg.text)
        elif msg.type == "warning":
            print(backend, msg.text[:500], flush=True)

    try:
        page = browser.new_page(viewport={"width": 960, "height": 600})
        page.set_default_timeout(60000)
        page.on("pageerror", report)
        page.on("console", console)
        page.on("crash", lambda _: report("Renderer crashed"))
        page.add_init_script(WATCH_GPU)
        if backend == "webgl2":
            page.add_init_script("Object.defineProperty(navigator, 'gpu', {value: undefined})")
        exercise(page, args, backend)
        assert not errors, errors
    finally:
        browser.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--html", type=Path, default=ROOT / "target/world/index.html")
    parser.add_argument("--url", help="test a running multiplayer server instead of the offline build")
    parser.add_argument("--backend", choices=["webgpu", "webgl2", "both"], default="both")
    parser.add_argument("--out", type=Path, default=ROOT / "target/renderer-check")
    parser.add_argument("--chromium", default=shutil.which("chromium"))
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    failed = []
    with sync_playwright() as pw:
        for backend in (["webgpu", "webgl2"] if args.backend == "both" else [args.backend]):
            try:
                check(pw, args, backend)
            except Exception:
                traceback.print_exc()
                failed.append(backend)
    if failed:
        raise SystemExit("Failed renderer checks: " + ", ".join(failed))


if __name__ == "__main__":
    main()
