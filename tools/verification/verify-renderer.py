"""Smoke-test the built viewer with Python Playwright, Pillow and Chromium.

Run after npm run world. Use --url http://127.0.0.1:4174 for a local
multiplayer server. The default tests both backends with software rendering.
"""

import argparse
import io
import math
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


def check_wall(page, args, backend):
    """Four identical bricks at 96 pixels per stud, viewed square on."""
    renderer = page.evaluate_handle("""
    async () => {
      const wall = document.createElement('canvas');
      wall.id = 'wall';
      wall.style.cssText = 'position:fixed;inset:0;z-index:100';
      document.body.append(wall);
      const r = await wasm_bindgen.Renderer.create(wall);
      r.resize(384, 256, 1);
      // Isolate material, optics and terrain tests from cloud cover.
      r.setSolarTick(3200);
      r.setShadows(true, false);
      if (r.renderWidth !== 384 || r.renderHeight !== 256 || r.samples !== 1) {
        throw Error('Incorrect render dimensions or sample count');
      }
      const {wasm} = JSON.parse(document.querySelector('#assets').textContent);
      const bytes = Uint8Array.from(atob(wasm), c => c.charCodeAt(0));
      const api = (await WebAssembly.instantiate(bytes)).instance.exports;
      const ptr = api.read_mesh(0x1730000000008001n); // Full 2 x 1 brick
      const mesh = r.mesh(new Float32Array(api.memory.buffer, ptr, api.output_len()/4));
      const records = [];
      // Close the 0.02-stud clearance so only the shader can reveal the joints.
      for (const x of [-1.99, -0.01]) for (const y of [-4/3, 0]) {
        records.push(mesh, x, y, -0.99, 1, 1, 1, 0.56, 0.32, 0.14, 0);
      }
      r.scene(new Float32Array(records), 3);
      r.explore([0,0,0], 0, 0, 4, 8/3);
      // Each triangle has three vertices with six f32 components. All four
      // instances appear in the initial shadow pass and both colour passes.
      const triangles = 4 * api.output_len() / 72;
      if (!r.render() || r.triangles !== triangles * 2 || r.shadowTriangles !== triangles ||
          r.cameraTriangles !== triangles || r.cachedTriangles !== 0 || r.diagnosticTriangles !== 0) {
        throw Error('Incorrect shadow triangle count');
      }
      if (!r.render() || r.triangles !== triangles || r.shadowTriangles !== 0 ||
          r.cameraTriangles !== triangles || r.cachedTriangles !== 0 || r.diagnosticTriangles !== 0) {
        throw Error('Incorrect cached shadow triangle count');
      }
      return r;
    }""")
    assert renderer.evaluate("r => r.backend") == backend
    wall = page.locator("#wall")
    path = args.out / f"{backend}-wall.png"
    image = Image.open(io.BytesIO(wall.screenshot(path=path))).convert("L")

    def contrast(box):
        low, high = image.crop(box).getextrema()
        return high - low

    # The joints cross at (192, 128). The top-left face spans both triangles.
    assert contrast((180, 32, 204, 96)) >= 10, f"Missing vertical joint in {path}"
    assert contrast((48, 116, 144, 140)) >= 10, f"Missing horizontal joint in {path}"
    assert contrast((16, 16, 176, 112)) < 6, f"Unexpected interior edge in {path}"
    print(path, "brick joints and flat face verified", flush=True)
    renderer.evaluate("""r => {
      // Upload a unit cube as a custom design, bypassing the shared box mesh.
      const vertices = [];
      for (let axis = 0; axis < 3; axis++) for (const sign of [-1,1]) {
        const normal = [0,0,0];
        normal[axis] = sign;
        for (const corner of [0,1,3,3,2,0]) {
          const point = [0,0,0];
          point[axis] = Number(sign > 0);
          point[(axis+3+sign)%3] = corner & 1;
          point[(axis+3-sign)%3] = corner >> 1;
          vertices.push(...point,...normal);
        }
      }
      const cube = r.mesh(new Float32Array(vertices));
      r.walk([0,2,5],[0,.5,0],1,1.5,0,[0,-100,0]);
      function expect(tick, width, shadows) {
        r.setSolarTick(tick);
        r.scene(new Float32Array([cube,-.5,0,-.5, width,1,1, 1,1,1,0]),3);
        if (!cube || !r.render() || r.cameraTriangles !== 13 || r.shadowTriangles !== shadows)
          throw Error('Custom cube at '+[tick,width]+': '+[r.cameraTriangles,r.shadowTriangles]);
      }
      expect(1200,1,6);
      expect(1200,2,12); // Non-unit scale requires the full mesh.
      expect(1,1,12);    // Keep grazing faces near sunrise.
      r.setSolarTick(3200);
    }""")
    check_terrain_joints(renderer, wall)
    check_plastic(renderer, wall)
    check_id_finishes(renderer, wall)
    check_water(renderer, wall)
    check_water_optics(renderer, wall)
    check_waterline(renderer, wall)
    check_seabed_light(renderer, wall)
    check_dry_ground_below_sea_level(renderer, wall)
    check_cave_lighting(renderer, wall)
    check_water_depth(renderer, wall)
    check_water_cache(renderer, wall)
    check_water_visibility(renderer, wall)
    check_diagnostics(renderer, wall)
    check_wireframe_and_overdraw(renderer, wall)
    check_landscape(renderer, wall)
    check_brick_faces(renderer, wall)
    check_sky(renderer, wall)
    check_walking_shadows(renderer)
    check_staged_chunks(renderer, wall)
    check_support_sides(renderer)
    check_distant_occlusion(renderer)
    check_clipped_supports(renderer, wall)
    check_gpu_reporting(renderer)


def check_gpu_reporting(renderer):
    """Read GPU measurements asynchronously through the same helpers used online."""
    client = (ROOT / 'client/performance.mjs').read_text()
    result = renderer.evaluate("""async renderer => {
      const canvas = document.querySelector('#wall');
    """ + client + """
      const webgpu = renderer.backend === 'webgpu';
      const report = webgpu ? webGpuReport() : webGlReport();
      const sleep = ms => new Promise(resolve => setTimeout(resolve,ms));
      const drain = async () => {
        for (let i=0; renderer.framesInFlight && i<300; i++) await sleep(20);
        if (renderer.framesInFlight) throw Error('Queue did not drain');
      };
      await drain();
      renderer.setSolarTick(3200);
      renderer.setShadows(true,false);
      renderer.scene(new Float32Array([
        0,-16,-10,-16, 32,4,32, .78,.62,.35,1,
        0,-16,-6,-16,  32,6,32, .026,.274,.628,4,
        0,-1,-6,-1,    2,8,2, .95,.05,.01,0,
      ]),3);
      renderer.walk([0,5,9],[0,0,0],1,1.5,0,[0,-100,0]);
      // Exercise all five WebGPU passes, then the cached composition alone.
      renderer.setOverdraw(true);
      const draw = () => report.render ? report.render(performance.now()) : renderer.render(true);
      if (!draw() || !renderer.shadowTriangles || renderer.cachedTriangles)
        throw Error('Expected fresh sun and scenery');
      const read = async () => {
        await drain();
        const stats = report.take(2000);
        for (let i=0; i<100 && !stats.frame && stats.timer!=='unavailable'; i++) {
          await sleep(30);
          report.begin(performance.now());
          const {queue, ...timings} = report.take(2000);
          Object.assign(stats,timings);
        }
        if (webgpu && stats.queue.completions!==1) throw Error('Lost queue completion');
        if (stats.timer==='timestamp-query' && !stats.frame) throw Error('No timestamps');
        for (const key of ['frame','shadow','opaque','composition']) {
          const value = stats[key];
          if (value && (value.samples!==1 || !Number.isFinite(value.meanMs) ||
               value.meanMs<0 || value.meanMs!==value.peakMs)) throw Error('Bad '+key);
        }
        return stats;
      };
      const first = await read();
      renderer.setOverdraw(false);
      await sleep(260);
      if (!draw() || !renderer.cachedTriangles || renderer.shadowTriangles)
        throw Error('Timer changed cache behavior');
      const cached = await read();
      if (first.timer==='timestamp-query' && (!first.shadow || !first.opaque ||
            !first.composition || cached.shadow || cached.opaque || !cached.composition))
        throw Error('Incorrect pass timings: '+JSON.stringify([first,cached]));
      if (webgpu) {
        renderer.render(false);
        await drain();
        if (renderer.takeGpuMetrics().some(Boolean)) throw Error('Measured an excluded draw');
        renderer.render(true);
        report.stop();
        renderer.setGpuReporting(true);
        await drain();
        if (renderer.takeGpuMetrics().some(Boolean)) throw Error('Old session leaked');
      }
      report.stop();
      return [first,cached];
    }""")
    print('GPU reports for fresh and cached frames', result, flush=True)


def check_distant_occlusion(renderer):
    """Two offset wall sections together cover a page 248 studs from the eye."""
    renderer.evaluate("""r => {
      const none = new Float32Array(), designs = new Uint32Array();
      const left = [0,24,0,19, 9,24,1, .2,.7,.3,0];
      const right = (x, material=0) => [0,x,0,11, 9,24,1, .2,.7,.3,material];
      const eye = x => r.walk([x,12,32],[x,12,31],1,1.5,0,[x,6,32]);
      function expect(label, walls, visible, panes = 0) {
        const triangles = 6*walls + 12*panes + (visible ? 2 : 0);
        if (!r.render() || r.cameraTriangles !== triangles+1 ||
            r.diagnosticTriangles !== triangles || r.shadowTriangles)
          throw Error(label+' camera/X-ray: '+[r.cameraTriangles,r.diagnosticTriangles]);
      }
      r.setShadows(false,false);
      r.setXray(true);
      r.brickCenter(0,0);
      // One +Z quad in chunk (0,-4), spanning X=0..64 at Z=-216.
      const quad = new Uint8Array(16);
      new Int16Array(quad.buffer).set([0,0,40,5,64,72]);
      quad.set([255,0,0,0],12);
      r.meshedBrickPage(0,-4,none,designs,quad);
      eye(32);
      for (const wall of [left,right(31)]) {
        r.scene(new Float32Array(wall),3);
        expect('Single wall',1,true);
      }
      // At depths 12 and 20 the wall projections overlap. Replace only
      // the second section with glass without moving or uploading again.
      const opaque = new Uint8Array(64), glass = new Uint8Array(64).fill(1);
      const rows = new Float32Array([...left,...right(31),...right(31,-128-(4<<14))]);
      r.sceneChunk(0,0,rows,true,new Uint32Array([0,1<<16,1<<8]),opaque);
      r.sceneWindow(0,0,2,3);
      expect('Overlapping walls',2,false);
      r.sceneDetail(0,0,glass);
      expect('Glass',1,true,1);
      r.sceneDetail(0,0,opaque);
      expect('Restored wall',2,false);
      eye(24);
      expect('Around the edge',2,true);
      eye(32);
      expect('Back behind both walls',2,false);
      // A sub-tile opening between slopes 1/12 and 2/21 must survive.
      r.scene(new Float32Array([...left,...right(34)]),3);
      expect('Narrow opening',2,true);

      // These walls start 68 and 84 studs away, beyond the nearby face tests.
      const farLeft = [0,16,0,-37, 18,24,1, .2,.7,.3,0];
      const farRight = x => [0,x,0,-53, 18,24,1, .2,.7,.3,0];
      for (const wall of [farLeft,farRight(30)]) {
        r.scene(new Float32Array(wall),3);
        expect('Single distant wall',1,true);
      }
      r.scene(new Float32Array([...farLeft,...farRight(30)]),3);
      expect('Overlapping distant walls',2,false);
      // Moving just the right wall opens a slit between slopes 2/68 and 3/85.
      r.scene(new Float32Array([...farLeft,...farRight(35)]),3);
      expect('Distant slit',2,true);
      r.brickPage(0,-4,none,designs);
      r.scene(none,3);
      expect('Cleared scene',0,false);
      r.setXray(false);
      r.setShadows(true,false);
    }""")
    print("Verified combined wall occlusion, glass, gaps and X-ray page visibility", flush=True)


def check_clipped_supports(renderer, wall):
    """Clipping the front support must reveal the distant quad through the removed seam."""
    renderer.evaluate("""r => {
      r.setShadows(false,false);
      r.setSolarTick(3200);
      r.brickCenter(0,0);
      r.landscape(new Uint8Array(48)); // Enable the horizon instead of startup fog.
      const quad = new Uint8Array(16); // Red +Z face at Z=-130.
      new Int16Array(quad.buffer).set([0,0,126,37,64,72]);
      quad.set([255,0,0,0],12);
      r.meshedBrickPage(0,-4,new Float32Array(),new Uint32Array(),quad);
    }""")

    def sample(z, triangles, side=None):
        renderer.evaluate("""(r,[z,triangles,x]) => {
          if (x !== null) {
            const rows = new Float32Array([
              0,0,0,8, 8,8,8, .2,.7,.3,1,
              0,0,0,0, 8,8,8, .2,.7,.3,1,
              0,x,0,0, 10,8,1, .2,.7,.3,0,
            ]);
            const selectors = new Uint32Array([8|24<<24,24<<24,0]);
            r.sceneChunk(0,0,rows,true,selectors,new Uint8Array(64));
            r.sceneWindow(0,0,2,3);
          }
          r.walk([6,4,z],[6,4,z-1],1,1.5,0,[6,-1,z]);
          for (const xray of [true,false]) {
            r.setXray(xray);
            if (!r.render() || r.cameraTriangles !== triangles+1 ||
                r.diagnosticTriangles !== (xray ? triangles : 0) || r.shadowTriangles)
              throw Error('Clipped supports at '+z+': '+[r.cameraTriangles,r.diagnosticTriangles]);
          }
        }""", [z, triangles, side])
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB").getpixel((192,126))

    # Each support has ten triangles after removing the shared faces at Z=8.
    # Neither position of the side wall crosses the centre ray at X=6.
    control = sample(16.02, 20+6+2, side=10)
    assert control[0] > control[1] + 20, ("Missing red quad", control)
    assert sample(16.02, 20+6+2, side=8) == control, "Side wall hid the quad"
    blocked = sample(16.4, 10)  # Only the front support remains.
    assert blocked[1] > blocked[0] + 20, ("Missing green support", blocked)
    assert sample(16.02, 20+6+2) == control, "Quad stayed hidden after moving back"
    renderer.evaluate("""r => {
      r.brickPage(0,-4,new Float32Array(),new Uint32Array());
      r.scene(new Float32Array(),3);
      r.landscape(new Uint8Array());
      r.setShadows(true,false);
    }""")
    print("Verified distant visibility through near-clipped terrain supports", flush=True)


def check_support_sides(renderer):
    """Match adjacent supports across chunk zero in both colour and inspection passes."""
    renderer.evaluate("""r => {
      const far = new Uint8Array(64), near = new Uint8Array(64).fill(2);
      function column(x, plot) {
        const rows = new Float32Array([
          0,x,-6,24, 8,12,8, .2,.7,.3,1,
          -13,x,-6,24, 8,12,8, .2,.7,.3,0,
          0,x,17/3,24, 8,1/3,8, .2,.7,.3,3,
        ]);
        const selectors = new Uint32Array([plot|2<<16|12<<24, plot|2<<8|12<<24, plot|2<<8]);
        return [rows,selectors];
      }
      function expect(camera, shadows) {
        if (!r.render() || r.cameraTriangles !== camera + 1 ||
            r.diagnosticTriangles !== camera || r.shadowTriangles !== shadows)
          throw Error('Terrain sides: '+[r.cameraTriangles,r.diagnosticTriangles,r.shadowTriangles]);
      }
      r.scene(new Float32Array(),3);
      r.setSolarTick(2400);
      r.setShadows(true,false);
      r.setXray(true);
      const [west,selectors] = column(56,31);
      r.sceneChunk(-1,0,west,true,selectors,far);
      r.sceneWindow(0,0,2,3);
      r.walk([0,10,48],[0,4,28],1.2,1.5,0,[0,-100,0]);
      r.stageChunk(0,0,...column(0,24),far);
      expect(12,8); // Noon keeps both grazing sides in the shadow map.
      if (!r.useChunk(0,0,far)) throw Error('Lost adjacent support');
      r.sceneWindow(0,0,2,3);
      expect(20,12); // Both passes also omit the shared faces.
      r.sceneDetail(0,0,near);
      expect(28,0); // Keep the taller side and add the separate cap.
      r.sceneDetail(-1,0,near);
      expect(32,0);
      r.setSolarTick(2401);
      expect(32,12); // Shadow geometry is independent of cap selection.
      r.setSolarTick(3200);
      expect(32,10); // Only one of the shared faces points toward the sun.
      r.sceneWindow(0,0,0,3);
      expect(18,6); // Restore the exposed face after eviction.
      r.setXray(false);
      r.scene(new Float32Array(),3);
      if (!r.render() || r.cameraTriangles !== 1) throw Error('Stale terrain after reset');
    }""")
    print("Verified shared terrain faces, detail changes, overlays and eviction", flush=True)


def check_staged_chunks(renderer, wall):
    """Keep the same world-space ray on a predicted box across a walking rebase."""
    renderer.evaluate("""r => {
      const far = new Uint8Array(64), near = new Uint8Array(64).fill(1);
      const box = (x,y,h) => [0,x,y,24, 8,h,8, 1,1,1,1];
      const rows = new Float32Array([...box(0,0,4), ...box(0,0,2), ...box(0,2,2)]);
      const stage = () => r.stageChunk(3,0,rows,new Uint32Array([1<<16,1<<8,1<<8]),far);
      function move(cx) {
        r.sceneWindow(cx,0,2,3);
        const x = 196 - cx*64;
        r.walk([x,8,48],[x,2,28],1.2,1.5,0,[0,-100,0]);
      }
      function expect(boxes, shadows) {
        const pick = r.pick(0,0).join();
        if (!r.render() || r.triangles !== 6*boxes+8*shadows+1 ||
            r.shadowTriangles !== 8*shadows || pick !== (boxes > 1 ? '16,3' : ''))
          throw Error('Unexpected staged chunk draw: '+[r.triangles,r.shadowTriangles,pick]);
      }
      r.scene(new Float32Array(),3);
      r.setSolarTick(2400);
      r.setShadows(true,false);
      r.sceneChunk(2,0,new Float32Array(box(56,0,4)),true,new Uint32Array(),far);
      move(0);
      expect(1,1);
      stage();
      expect(1,0); // Staging must leave the current shadow map valid.
      r.setSolarTick(2401);
      expect(1,1); // Even a fresh shadow pass must ignore the prediction.
      move(1);
      expect(1,1); // Entering the window alone cannot activate a stale chunk.
      for (const levels of [near, far]) {
        if (!r.useChunk(3,0,levels)) throw Error('Missing predicted or retained chunk');
        move(1);
        expect(levels === near ? 3 : 2,2);
        move(0);
        expect(1,1);
      }
      move(-1);
      if (r.useChunk(3,0,far)) throw Error('Retained beyond radius three');
      move(0);
      stage();
      r.clearStaged();
      if (r.useChunk(3,0,far)) throw Error('Prediction survived reset');
      stage();
      r.sceneWindow(0,0,2,1);
      if (r.useChunk(3,0,far)) throw Error('Prediction survived Explorer');
    }""")

    def shoreline(prepare):
        renderer.evaluate("""(r, prepare) => {
          const selectors = new Uint32Array(), levels = new Uint8Array(64);
          const lake = new Float32Array([0,56,-6,24, 8,6,8, .03,.24,.63,5]);
          const bank = new Float32Array([
            0,0,-6,24, 2,7,4, .70,.60,.40,1,
            0,0,-2,28, 2,2,2, .03,.24,.63,5,
          ]);
          function draw(cx) {
            const x = 192 - cx*64;
            r.walk([x,12,35],[x,0,28],.75,1.5,0,[0,-100,0]);
            if (!r.render() || !r.waterVisible) throw Error('Missing shoreline');
            return r.triangles;
          }
          r.scene(new Float32Array(),3);
          r.setShadows(false,false);
          r.waterTime(2.4);
          r.sceneChunk(2,0,lake,true,selectors,levels);
          r.sceneWindow(0,0,2,3);
          const open = draw(0);
          if (prepare) {
            r.stageChunk(3,0,bank,selectors,levels);
            if (r.prepareWindow(1,0) || !r.prepareWindow(1,0))
              throw Error('Expected two incremental water uploads');
            // Staging is invisible. The replay skips the single sky triangle.
            if (draw(0) !== open - 1 || !r.useChunk(3,0,levels))
              throw Error('Water changed before admission or lost its bank');
          } else r.sceneChunk(3,0,bank,true,selectors,levels);
          r.sceneWindow(1,0,2,3);
          // The 16 cells form three sheets around this partial bank,
          // plus the bank itself and its shallow neighbouring cell.
          const count = draw(1);
          if (count !== open + 2*2 + 6 + 2) throw Error('Incorrect shoreline split: '+count);
        }""", prepare)
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    difference = ImageChops.difference(shoreline(False), shoreline(True))
    assert max(ImageStat.Stat(difference).mean) < 0.05, "Prepared shoreline differs from synchronous"
    print("Verified staged visibility, picking, shadows, reversal, eviction and shoreline", flush=True)


def check_walking_shadows(renderer):
    """Only the colour pass should switch between a box and two detailed pieces."""
    renderer.evaluate("""r => {
      const near = new Uint8Array(64).fill(1), far = new Uint8Array(64);
      function install(door) {
        const rows = [
          0,28,0,20, 8,2,8, 1,1,1,0,
          0,28,0,20, 8,1,8, 1,1,1,0,
          0,28,1,20, 8,1,8, 1,1,1,0,
        ];
        const selectors = [1<<16, 1<<8, 1<<8];
        if (door) {
          rows.push(0,30,2,23, 4,6,1, 1,0,0,0);
          selectors.push(0);
        }
        r.sceneChunk(0,0,new Float32Array(rows),true,new Uint32Array(selectors),near);
        r.sceneWindow(0,0,0,3);
      }
      const walk = z => r.walk([32,8,z],[32,2,24],1.2,1.5,0,[0,-100,0]);
      function expect(camera, shadows) {
        // The camera draws three faces per box. Noon shadows keep four.
        const start = performance.now();
        if (!r.render() || r.shadowTriangles !== 8*shadows ||
            r.triangles !== 6*camera+8*shadows+1)
          throw Error('Unexpected walking draw: '+r.triangles+' / '+r.shadowTriangles);
        // A short pass can round to zero with a coarse browser clock.
        const ms = r.shadowCpuMs;
        if (!(ms >= 0 && ms <= performance.now() - start) || (!shadows && ms !== 0))
          throw Error('Unexpected shadow CPU time: '+ms);
      }
      r.setSolarTick(2400);
      r.setShadows(true,false);
      install(true);
      walk(48);
      expect(3,2);
      r.sceneDetail(0,0,far);
      expect(2,0);
      r.setSolarTick(2401);
      expect(2,2);
      r.sceneDetail(0,0,near);
      walk(64);
      expect(3,0);
      walk(88); // Beyond the cached map's margin, even with a fixed sun.
      expect(3,2);
      expect(3,0);
      install(false); // Same origin and column bounds, different casters.
      expect(2,1);
      expect(2,0);
      r.setShadows(false,false);
      install(true);
      expect(3,0);
    }""")
    print("Verified walking shadow reuse, coverage and same-window edits", flush=True)


def check_sky(renderer, wall):
    """Check sky orientation, world anchoring and light on a matte floor."""
    renderer.evaluate("""r => {
      r.scene(new Float32Array(), 3);
      r.landscape(new Uint8Array());
    }""")

    def capture():
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    def difference(a, b):
        return max(ImageStat.Stat(ImageChops.difference(a, b)).mean)

    def sky(tick, chunk=0, x=0, clouds=True):
        renderer.evaluate("""(r, [tick,chunk,x,clouds]) => {
          r.setSolarTick(tick);
          r.setShadows(false,clouds);
          r.brickCenter(chunk,0);
          r.walk([x,8,0],[x+1,8.35,0],1.2,1.5,0,[0,-100,0]);
          if (!r.render() || r.shadowTriangles) throw Error('Unexpected shadow pass');
        }""", [tick, chunk, x, clouds])
        return capture()

    dawn, dusk = sky(0), sky(4800)
    # Face east. The rising sun should light the horizon in front of us.
    assert dawn.getpixel((192,196))[0] > dusk.getpixel((192,196))[0] + 30
    noon = sky(2400)
    assert difference(noon, sky(7200)) > 80
    assert difference(noon, sky(2400, clouds=False)) < 1  # Clouds remain visible.
    assert difference(noon, sky(2400, -1, 64)) < 1      # Same eye after rebasing.
    assert difference(noon, sky(2400, -1, 0)) > 5       # Actually walk 64 studs.

    renderer.evaluate("""r => {
      r.brickCenter(0,0);
      r.scene(new Float32Array([0,-180,-1,-180, 424,1,424, .65,.65,.65,-33]), 1);
      r.explore([32,0,32],0,1.5,384,256);
    }""")

    def ground(tick, sun, clouds, refresh=0):
        triangles = renderer.evaluate("""(r,[tick,sun,clouds]) => {
          r.setSolarTick(tick);
          r.setShadows(sun,clouds);
          if (!r.render()) throw Error('Skipped ground draw');
          return r.shadowTriangles;
        }""", [tick, sun, clouds])
        assert triangles == refresh, (tick, sun, clouds, triangles)
        return capture()

    clear = ground(2400, False, False)
    shaded = ground(2400, False, True)
    assert difference(clear, shaded) > 5
    # Compare shadow patterns at equal light heights on either side of noon.
    assert difference(ground(1800, False, True), ground(3000, False, True)) > 5
    ground(2400, True, True, refresh=8)
    ground(2400, True, False)
    ground(2401, True, False, refresh=8)
    ground(2402, False, True)
    ground(2402, True, True, refresh=8)
    ground(3200, True, False, refresh=6)
    ground(1, True, False, refresh=10)
    ground(4800, True, True)
    print("Verified solar cycle, cloud anchoring, moving shade and shadow cache", flush=True)


def check_terrain_joints(renderer, wall):
    """Four merged columns with zero to three Quads above three Full bricks."""
    renderer.evaluate("""r => {
      const records = [];
      for (let extra = 0; extra <= 3; extra++) {
        // The physical stack starts at -1 Quad. Only the top piece is
        // separate from the support, which extends down to bedrock.
        const x = 2*extra, top = 11+extra, cap = extra ? 1 : 4;
        records.push(-(12+extra), x,-55/3,-8, 2,(55+top)/3,8, .22,.56,.11,-1.25,
                      0, x,(top-cap)/3,-8, 2,cap/3,8, .22,.56,.11,-1.25);
      }
      r.scene(new Float32Array(records), 3);
      r.explore([4,7/3,0], 0, 0, 8, 16/3);
      if (!r.render()) throw Error('Missing terrain column');
    }""")
    image = Image.open(io.BytesIO(wall.screenshot())).convert("L")

    # Each column spans 96 pixels. Sea level is row 240, with 16 pixels
    # per Quad. Check every possible interior joint, including the cap.
    for extra in range(4):
        x = 48 + 96 * extra
        for y in range(11 + extra):
            row = 240 - 16 * y
            low, high = image.crop((x - 24, row - 5, x + 24, row + 5)).getextrema()
            if y in (3, 7) or y >= 11:
                assert high - low >= 10, f"Missing joint at Quad {y} in stack of {12 + extra}"
            else:
                assert high - low < 6, f"Extra joint at Quad {y} in stack of {12 + extra}"
    print("Verified terrain joints with zero to three Quads on top", flush=True)


def check_water(renderer, wall):
    """The same animated sheet must be visible from above and below."""
    renderer.evaluate("""r => {
      r.scene(new Float32Array([
        0, -8,-10,-8, 16,4,16, .73,.64,.34,1,   // sandy bed
        0, -8, -6,-8, 16,6,16, .02,.25,.57,4,   // ocean
        0, -1, -6,-1,  2,3, 2, .95,.05,.01,0,   // red coral
      ]), 3);
    }""")

    def sample(time, height):
        renderer.evaluate("""(r, [time, height]) => {
          r.waterTime(time);
          r.walk([0,height,5], [0,height < 0 ? 2 : -3,0], 1, 1.5, 0, [0,-100,0]);
          if (!r.render() || !r.waterVisible) throw Error('Missing water surface');
        }""", [time, height])
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    above = sample(0, 4)
    # The coral must remain visible through the surface.
    red, _, blue = above.getpixel((192, 128))
    assert red > blue, (red, blue)
    waves = ImageChops.difference(above, sample(1, 4))
    assert max(ImageStat.Stat(waves).mean) > 0.2, "Surface stayed still"
    # Aim above the horizon so neither the reef nor the animated light on
    # the bed can mask a missing back face. Only the water moves here.
    underside = ImageChops.difference(sample(0, -2), sample(1, -2))
    assert max(ImageStat.Stat(underside).mean) > 0.2, "Missing animated underside"
    print("Verified animated water, visible coral and a submerged camera", flush=True)


def check_water_cache(renderer, wall):
    """Reuse opaque colour and depth while waves and seabed light keep moving."""
    renderer.evaluate("""r => {
        r.setSolarTick(3200);
        r.setShadows(false,false);
        const scene = new Float32Array([
          0,-16,-10,-16, 32,4,32, .78,.62,.35,1,
          0,-16,-6,-16,  32,6,32, .026,.274,.628,4,
          0,-1,-6,-1,    2,8,2, .95,.05,.01,0,
        ]);
        window.reef = scene;
        r.scene(scene,3);
        r.walk([0,5,9],[0,0,0],1,1.5,0,[0,-100,0]);
        const check = expected => {
          if (!r.render() || r.triangles !== expected)
            throw Error('Expected '+expected+' triangles, saw '+r.triangles);
        };
        // Two boxes, sky, background copy and water. A replay only needs the last two.
        check(16);
        check(3);
        r.setSolarTick(3201);
        check(16);
        check(3);
        r.resize(384,256,1);
        check(16);
        check(3);
        // The wrapped uniform is identical, but distant page culling changed.
        r.brickCenter(256,0);
        check(16);
        check(3);
        r.brickCenter(0,0);
        check(16);
        check(3);
        r.scene(scene,3);
        check(16);
        r.walk([0,5,8],[0,0,0],1,1.5,0,[0,-100,0]);
        check(16);
        if (r.backend === 'webgpu' ? r.framesInFlight !== 3 : r.framesInFlight !== 0)
          throw Error('Incorrect submission tracking');
    }""")
    wall.page.wait_for_function("r => r.framesInFlight === 0", arg=renderer)

    def sample(time, reset=False):
        triangles = renderer.evaluate("""(r,[t,reset]) => {
          if (reset) r.scene(window.reef,3);
          r.waterTime(t);
          if (!r.render()) throw Error('Missing water frame');
          return r.triangles;
        }""", [time, reset])
        assert (triangles > 3) == reset, triangles
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    def replay():
        before = sample(0, True)
        cached = sample(1)
        fresh = sample(1, True)
        assert ImageChops.difference(cached, fresh).getbbox() is None, "Stale water capture"
        assert max(ImageStat.Stat(ImageChops.difference(before, cached)).mean) > 0.1

    replay()
    # Look straight at the bed with no surface ripples in the image.
    renderer.evaluate("r => r.walk([5,-2,5],[5,-6,4.9],1,1.5,0,[0,-100,0])")
    replay()
    renderer.evaluate("""r => {
      // Move a remote player behind the camera and back into view. A one-
      // triangle avatar lets us count the body separately from its label.
      const pose = x => new Float32Array([
        x-.5,2,0, 0,0,1, 1,0,0,
        x+.5,2,0, 0,0,1, 1,0,0,
        x,3,0,    0,0,1, 1,0,0
      ]);
      r.pose(0,pose(0),false);
      r.pose(1,pose(1),false);
      r.label(17,24,10,new Uint8Array(24*10*36).fill(255));
      const player = (x,z,weight=0) =>
        r.avatar(17,x,-1.5,z,0,new Float32Array([weight]),true,0);
      const check = (submitted,cached,diagnostic=0) => {
        if (!r.render() || r.cameraTriangles !== submitted ||
            r.cachedTriangles !== cached || r.diagnosticTriangles !== diagnostic)
          throw Error('Avatar culling: '+[r.cameraTriangles,r.cachedTriangles,r.diagnosticTriangles]+
                      ' expected '+[submitted,cached,diagnostic]);
      };
      player(0,40);
      r.walk([0,5,9],[0,0,0],1,1.5,0,[0,-100,0]);
      check(16,0);
      player(1,40,.5);
      check(3,12);
      r.setXray(true);
      player(2,40,1);
      check(3,12,14);
      player(-2,0);
      check(19,0,15); // The label only contributes to camera triangles.
      player(-2,0);
      check(5,13,15);
      player(-2,0,.5);
      check(19,0,15);
      r.setXray(false);
      player(3,40);
      check(16,0); // Refresh once to erase the last visible pose.
      player(4,40);
      check(3,12);

      r.scene(new Float32Array(),3);
      r.explore([0,5,0],0,0,10,10);
      player(30,0);
      r.avatar(17,0,-5,0,0,new Float32Array(),true,0);
      check(2,0); // A second label on screen with the whole body below it.
      r.removeLabel(17);
      r.pose(1,pose(-10),false);
      player(10,0,1);
      check(1,0); // A custom pose reaches the view from outside the frame.
      delete window.reef;
      r.setSolarTick(3200);
      r.setShadows(true,false);
    }""")
    print("Verified cached scenery, depth, seabed light, invalidation and queue tracking", flush=True)


def check_water_visibility(renderer, wall):
    """Only request wave frames where water can change the image."""
    renderer.evaluate("""r => {
      r.setShadows(false,false);
      r.landscape(new Uint8Array(48)); // Enable the horizon instead of startup fog.
    }""")
    bed = [0,-32,-8,-36, 64,2,32, .78,.62,.35,1]
    lake = bed + [0,-32,-6,-36, 64,6,32, .03,.24,.63,5]
    barrier = [0,-32,-5,-3, 64,28,1, .29,.12,.02,0]

    def frame(animated, triangles, scene=None, *, far=False, time=0):
        stats = renderer.evaluate("""(r,[scene,far,t]) => {
          if (scene) r.scene(new Float32Array(scene),3);
          r.walk(far ? [0,30,116] : [0,6,0], [0,0,-20], 1,1.5,0,[0,-100,0]);
          r.waterTime(t);
          if (!r.render()) throw Error('Missing water visibility frame');
          return [r.waterVisible,r.triangles];
        }""", [scene, far, time])
        assert stats[0] == animated and (triangles is None or stats[1] == triangles), (
            stats, animated, triangles, far, time)
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    def changed(a, b):
        return ImageChops.difference(a, b).getbbox() is not None

    # One box and sky cost 7 triangles. A distant sheet adds two, with
    # no background copy. Crossing the threshold must refresh the capture.
    dry = frame(False, 7, bed, far=True)
    distant = frame(False, 9, lake, far=True)
    assert changed(dry, distant), "Distant water disappeared"
    near = frame(True, 10)
    assert changed(near, frame(True, 3, time=1.7)), "Near waves stopped"
    assert not changed(distant, frame(False, 9, far=True, time=1.7)), "Distant water changed"

    # A full wall hides the lake. A narrow central opening must expose it.
    closed = frame(False, 13, barrier + bed)
    assert not changed(closed, frame(False, 13, barrier + lake)), "Water leaked through wall"
    opening = [0,-32,-5,-3, 31,28,1, .29,.12,.02,0,
               0,  1,-5,-3, 31,28,1, .29,.12,.02,0]
    door = frame(True, 22, opening + lake)
    door_cached = frame(True, 3, time=1.7)
    assert changed(door, door_cached), "Water hidden through doorway"

    # One pane spans both walls and the opening. It must reach the GPU
    # on both the fresh capture and the wave-only replay. Only the opening
    # should reveal glass, even when water and glass share a depth buffer.
    glass = -128 - (5 | (3 << 4) | (7 << 11) | (7 << 14))
    pane = [0,-9,0,-10, 18,9,.2, .95,.015,.015,glass]
    fresh = frame(True, 34, opening + lake + pane)
    cached = frame(True, 15, time=1.7)
    for reference, image in [(door, fresh), (door_cached, cached)]:
        gap = (160,80,224,145)
        assert changed(reference.crop(gap), image.crop(gap)), "Missing glass in doorway"
        for side in [(30,80,85,145), (299,80,354,145)]:
            assert not changed(reference.crop(side), image.crop(side)), "Glass leaked through wall"

    # Neither side of this stepped riverbank hides the whole sheet by
    # itself. Together they hide the entire river, including its animation.
    bank = [0,-8,-8,-48, 8,12,24, .29,.12,.02,1,
            0, 0,-8,-48, 8,13,24, .29,.12,.02,1]
    river = [0,-8,-6,-80, 16,6,24, .03,.24,.63,6]
    dry_bank = frame(False, 13, bank)
    assert not changed(dry_bank, frame(False, 13, bank + river)), "Water leaked through bank"
    exposed = frame(True, 10, bank[:11] + river)
    assert changed(exposed, frame(True, 3, time=1.7)), "Waves stopped beside bank"
    fall = frame(True, None, [0,-14,0,-20, 28,14,.2, .03,.24,.63,7], far=True)
    assert changed(fall, frame(True, None, far=True, time=1.7)), "Distant waterfall froze"
    # Use a real studded 8x1 brick. Its body occludes the water and a solid
    # block. At stud height the water shows through the gaps above the body.
    renderer.evaluate("""async r => {
      const {wasm} = JSON.parse(document.querySelector('#assets').textContent);
      const api = (await WebAssembly.instantiate(Uint8Array.from(atob(wasm), c=>c.charCodeAt(0)))).instance.exports;
      const ptr = api.read_mesh(0x1730000000008007n);
      const mesh = r.mesh(new Float32Array(api.memory.buffer,ptr,api.output_len()/4));
      const body = api.output_len()/72;
      const levels = new Uint8Array(64);
      levels[0] = 1;
      r.sceneChunk(0,0,new Float32Array([
        mesh,0,0,0, 1,1,1, .2,.3,.4,0,
        0,0,-8,-32, 8,2,8, .78,.62,.35,1,
        0,0,-6,-32, 8,6,8, .03,.24,.63,5,
      ]),true,new Uint32Array([4<<24|1<<8,0,0]),levels);
      r.sceneWindow(0,0,2,3);
      function check(y,animated,triangles) {
        r.walk([4,y,2],[4,0,-28],1,1.5,0,[0,-100,0]);
        if (!r.render() || r.waterVisible!==animated || r.triangles!==triangles)
          throw Error('Incorrect masonry visibility '+[y,r.waterVisible,r.triangles,triangles]);
      }
      check(.65,false,body+1);
      check(1.48,true,body+4); // The lower bed is still behind the brick.
      check(2,true,body+10);
      check(.65,false,body+1);
      levels[0] = 0;
      r.sceneDetail(0,0,levels);
      check(.65,true,10);
    }""")
    renderer.evaluate("r => { r.landscape(new Uint8Array()); r.setShadows(true,false); }")
    print("Verified near, distant, occluded and falling water", flush=True)


def check_diagnostics(renderer, wall):
    """Distinguish hidden submissions from culled objects and visible triangle edges."""
    barrier = [0,-6,-2,0, 12,8,1, .32,.32,.32,0]
    solid = [0,-3,1,-7, 2,2,1, .8,.1,.1,0]
    pane = [0,1,1,-7, 2,2,1, .1,.1,.8,-128-(4<<14)]
    lake = [0,0,-6,-16, 8,6,8, .03,.24,.63,5]
    renderer.evaluate("""r => {
      r.setShadows(false,false);
      r.explore([0,2,0],0,0,12,8);
    }""")

    def frame(scene=None, *, xray=False, mesh=False, lod=3):
        renderer.evaluate("""(r,[scene,xray,mesh,lod]) => {
          if (scene) r.scene(new Float32Array(scene),lod);
          r.setXray(xray);
          r.setMeshView(mesh);
          if (!r.render()) throw Error('Missing diagnostic frame');
        }""", [scene, xray, mesh, lod])
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    def same(a, b, message):
        bounds = ImageChops.difference(a, b).getbbox()
        assert bounds is None, (message, bounds)

    def contrast(image, box):
        return max(hi-lo for lo, hi in image.crop(box).getextrema())

    # A single front face fills the canvas. Mesh mode must reveal its
    # interior diagonal, while X-ray alone must leave the face untouched.
    plain = frame(barrier)
    same(plain, frame(xray=True), "Wall revealed its own surface")
    mesh = frame(mesh=True)
    assert contrast(mesh, (160,96,224,160)) > 20, "Missing visible triangle diagonal"
    same(mesh, frame(xray=True, mesh=True), "Empty X-ray changed the visible mesh")

    # At 32 pixels per stud the hidden brick and pane occupy two 64px
    # squares. Orthographic views submit both, leaving rejection to depth.
    same(plain, frame(barrier + solid + pane), "Hidden parts visible in normal view")
    revealed = frame(xray=True)
    for base, overlay in [(plain, revealed), (mesh, frame(xray=True, mesh=True))]:
        delta = ImageChops.difference(base, overlay)
        assert delta.getbbox() == (96,96,288,160), ("Unexpected X-ray extent", delta.getbbox())
        assert delta.crop((160,96,224,160)).getbbox() is None, "X-ray filled the gap"
        for x in (96, 224):
            interior = delta.crop((x+8,104,x+56,152))
            assert max(ImageStat.Stat(interior).mean) > 1, ("Missing hidden part", x)
    assert contrast(revealed, (112,112,144,144)) > 10, "Missing hidden triangle diagonal"
    brick = ImageStat.Stat(revealed.crop((96,96,160,160))).mean
    glass = ImageStat.Stat(revealed.crop((224,96,288,160))).mean
    assert brick[0]-brick[2] > glass[0]-glass[2], "Solid and glass X-ray tints indistinguishable"
    same(plain, frame(), "Disabling both diagnostics did not restore the scene")

    # Opposite sides of Z=0 put the wall and its targets in separate
    # batches. Walking visibility can now omit all three hidden surfaces.
    renderer.evaluate("""r => {
      r.walk([0,2,5],[0,2,-6],1,1.5,0,[0,-100,0]);
      r.waterTime(0);
    }""")
    empty = frame(barrier, xray=True)
    frame(barrier + solid + pane + lake)
    assert renderer.evaluate("r => !r.waterVisible && r.triangles === 7"), "Expected wall and sky only"
    same(empty, frame(xray=True), "X-ray resurrected a culled batch")

    # Prepare the same wall without walking occluders. The camera still
    # captures the scene, so exercise the hidden sheet on a cached frame.
    normal = frame(barrier + lake, lod=2)
    same(normal, frame(), "Cached water changed the wall")
    assert renderer.evaluate("r => r.waterVisible && r.triangles === 3"), "Expected water replay"
    water = frame(xray=True)
    delta = ImageChops.difference(normal, water)
    assert delta.getbbox() and delta.getbbox()[0] >= 192, ("Missing or misplaced water", delta.getbbox())
    assert max(ImageStat.Stat(delta.crop((208,153,272,163))).mean) > 1, "Missing hidden water"
    same(water, frame(xray=True), "Cached water lost its X-ray overlay")
    same(normal, frame(), "X-ray leaked into the cached scene")

    # A floor extending behind the eye crosses the near clip plane. Its
    # interior must stay dark between the projected triangle edges.
    renderer.evaluate("r => r.walk([0,2,0],[0,2,-1],1,1.5,0,[0,-100,0])")
    floor = frame([0,-10,-1,-8, 20,1,10, .3,.3,.3,0], mesh=True)
    assert floor.getpixel((192,208))[1] < 160, "Clipped triangle filled with edge colour"
    frame()
    renderer.evaluate("r => r.setShadows(true,false)")
    print("Verified triangle mesh, hidden solids, panes, water and CPU culling", flush=True)


def check_wireframe_and_overdraw(renderer, wall):
    """Compare actual triangle coverage and submission counts on both backends."""
    renderer.evaluate("""r => {
      r.setShadows(false,false);
      r.explore([0,2,0],0,0,12,8);
    }""")

    def frame(mode, camera, diagnostic, scene=None, *, cached=0, lod=2):
        counts = renderer.evaluate("""(r,[mode,scene,lod]) => {
          if (scene) r.scene(new Float32Array(scene),lod);
          // Enable only the requested mode. The renderer must switch off
          // incompatible overlays. A null mode repeats the last draw.
          if (mode === 'wire') r.setWireframe(true);
          if (mode === 'heat') r.setOverdraw(true);
          if (mode === 'mesh+xray') { r.setMeshView(true); r.setXray(true); }
          if (mode === 'off') { r.setWireframe(false); r.setOverdraw(false); }
          if (!r.render()) throw Error('Missing diagnostic frame');
          return [r.cameraTriangles,r.cachedTriangles,r.shadowTriangles,r.diagnosticTriangles,r.triangles];
        }""", [mode, scene, lod])
        expected = [camera, cached, 0, diagnostic, camera + diagnostic]
        assert counts == expected, (mode, counts, expected)
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    def same(a, b, message):
        bounds = ImageChops.difference(a, b).getbbox()
        assert bounds is None, (message, bounds)

    def heat(image, xy, layers):
        palette = (0x0C1520, 0x599FFA, 0x27C3BF, 0x9BE06A, 0xF4DB56, 0xFF903D, 0xFF4B5A, 0xFF8BD6)
        band = sum(layers >= n for n in (1, 2, 3, 5, 9, 17, 33))
        expected = palette[band].to_bytes(3, 'big')
        actual = image.getpixel(xy)
        assert max(abs(a-b) for a, b in zip(actual, expected)) <= 3, (xy, layers, actual)

    # Six adjacent squares contain one through six copies of the same
    # box. Only front faces count, even where all depths are identical.
    single, stacked = [], []
    for copies in range(1, 7):
        box = [0,2*copies-8,1,0, 2,2,1, .32,.32,.32,0]
        single += box
        stacked += box * copies
    normal = frame('off', 72, 0, single)
    # The visible cells straddle X=0. Skip a leading cell and another
    # between them in the instance buffer without drawing across the gap.
    skipped = [0,-90,1,0, 2,2,1, 1,0,0,0, 0,-4,40,72, 2,2,1, 1,0,0,0]
    same(normal, frame(None, 72, 0, single + skipped), "Shifted local instance ranges")
    same(normal, frame(None, 252, 0, stacked), "Coincident copies changed the scene")
    image = frame('heat', 252, 253)
    for copies in range(1, 7):
        heat(image, (64*copies-32, 118), copies)
    heat(image, (32,32), 0)
    same(image, frame(None, 252, 253), "Overdraw accumulated across frames")
    same(normal, frame('off', 252, 0), "Disabling overdraw left a heatmap")
    dense = [8, 9, 16, 17, 32, 33]
    boxes = []
    for i, copies in enumerate(dense):
        boxes += single[11*i:11*(i+1)] * copies
    total = sum(dense) * 12
    image = frame('heat', total, total+1, boxes)
    for i, copies in enumerate(dense):
        heat(image, (64*i+32, 118), copies)

    # The wall hides a box, a pane and one clockwise triangle. Full
    # wireframe must include the triangle, while overdraw culls its back.
    back = renderer.evaluate("""r => r.mesh(new Float32Array([
      0,0,0, 0,0,-1,  0,2,0, 0,0,-1,  2,0,0, 0,0,-1
    ]))""")
    barrier = [0,-6,-2,0, 12,8,1, .32,.32,.32,0]
    solid = [0,-3,1,-7, 2,2,1, .8,.1,.1,0]
    pane = [0,1,1,-7, 2,2,1, .1,.1,.8,-128-(4<<14)]
    triangle = [back,-1,1,-7, 1,1,1, .8,.1,.1,0]
    plain = frame('off', 12, 0, barrier)
    lines = frame('wire', 12, 12)
    image = frame('heat', 37, 38, barrier + solid + pane + triangle)
    for x, layers in [(128,2), (168,1), (256,2)]:
        heat(image, (x,140), layers)
    frame('mesh+xray', 37, 74)
    edges = ImageChops.difference(lines, frame('wire', 37, 37))
    for x in (96,224):
        assert max(ImageStat.Stat(edges.crop((x-1,104,x+2,136))).mean) > 5, ("Missing wire edge", x)
    # Only the back face has an edge along y=x-64. The rasterizer can
    # assign pixel centres on the diagonal to either adjacent triangle.
    for x in range(170,182):
        assert max(edges.getpixel((x,x-64+dy))[2] for dy in (-1,0,1)) > 15, ("Missing back edge", x)
    same(plain, frame('off', 37, 0), "Disabling wireframe left an overlay")

    # Far water fully replaces the colour of the coral without writing
    # depth. Both surfaces still contribute at the middle of the image.
    renderer.evaluate("""r => {
      r.landscape(new Uint8Array(48));
      r.walk([0,80,0],[0,0,-150],1,1.5,0,[0,-100,0]);
    }""")
    water = [0,-64,-10,-210, 128,10,90, .01,.3,.64,5]
    coral = [0,-6,-9,-166, 12,6,12, .95,.01,.01,0]
    sea = frame('off', 3, 0, water)
    lines = frame('wire', 3, 2)
    same(sea, frame('off', 9, 0, water + coral), "Coral visible through distant water")
    coral_edges = ImageChops.difference(lines, frame('wire', 9, 14))
    assert coral_edges.crop((184,122,200,136)).getbbox(), "Missing underwater wireframe"
    image = frame('heat', 9, 9)
    heat(image, (192,128), 2)
    heat(image, (222,128), 1)

    # LOD 2 leaves the hidden wall targets in the camera draw list.
    # Replay reuses two boxes, draws one copy and two water triangles,
    # and counts the extra fullscreen resolve only for overdraw.
    renderer.evaluate("""r => {
      r.landscape(new Uint8Array());
      r.walk([0,2,5],[0,2,-6],1,1.5,0,[0,-100,0]);
      r.waterTime(0);
    }""")
    lake = [0,0,-6,-16, 8,6,8, .03,.24,.63,5]
    scene = barrier + solid + lake
    normal = frame('off', 16, 0, scene)
    wire = frame('wire', 3, 26, cached=12)
    same(wire, frame(None, 16, 26, scene), "Wireframe changed on a cache hit")
    image = frame('heat', 3, 15, cached=12)
    heat(image, (150,128), 2)  # hidden box
    heat(image, (240,157), 2)  # hidden water
    heat(image, (64,96), 1)    # wall only
    same(image, frame(None, 16, 15, scene), "Overdraw changed on a cache hit")
    same(normal, frame('off', 3, 0, cached=12), "Diagnostics changed the cached scene")

    # Walking occlusion now rejects both hidden batches before submission.
    culled = frame('heat', 7, 7, scene, lod=3)
    heat(culled, (150,128), 1)
    heat(culled, (240,157), 1)
    same(frame('wire', 7, 12), frame(None, 7, 12, barrier, lod=3), "Wireframe drew a culled batch")
    frame('off', 7, 0)

    # Orbit each box without uploading it again. The camera must pick
    # the correct face from each pair as the eye moves across the box.
    def orbit_box(label):
        for face in reversed(range(6)):  # Finish on -X to test flipped overlay vertices.
            renderer.evaluate("""(r,face) => {
              const center = [96,48,-160], eye = center.slice();
              eye[face >> 1] += (face & 1) ? 44 : -44;
              if ((face >> 1) === 1) eye[2] += .01;
              r.walk(eye,center,.6,1.5,0,center);
            }""", face)
            normal = frame(None, 7, 0)  # Three faces and the sky.
            red, green, blue = normal.getpixel((192,128))
            assert red > max(green, blue) + 20, ("Missing box face", label, face, red, green, blue)
        frame('mesh+xray', 7, 12)  # Six triangles per overlay.
        frame('wire', 7, 12)       # One two-sided overlay.
        heat(frame('heat', 7, 7), (192,128), 1)
        same(normal, frame('off', 7, 0), f"{label} overlays changed the visible box")
        return normal

    box = [0,88,40,-168, 16,16,16, 1,0,0,0]
    renderer.evaluate("(r,box) => r.scene(new Float32Array(box),3)", box)
    local = orbit_box("Local box")
    # A mirrored instance outside the view forces the full mesh for this
    # chunk. The visible -X face must keep its exact shading and rims.
    mirror = [0,512,512,512, -1,1,1, 0,0,1,0]
    same(local, frame(None, 13, 0, box + mirror, lod=3), "Compact and full box faces differ")

    # The off-screen blue box puts the visible red one at a nonzero instance offset.
    renderer.evaluate("""r => {
      r.scene(new Float32Array(),3);
      r.brickCenter(0,0);
      r.brickPage(0,-4,new Float32Array([
        0,0,44,0, 8,8,8, 0,0,1,0,
        0,88,40,88, 16,16,16, 1,0,0,0,
      ]),new Uint32Array());
    }""")
    normal = orbit_box("Distant box")
    # The GPU origin wraps to the same value after 256 chunks. The old
    # page must leave the draw list and return without another upload.
    renderer.evaluate("r => r.brickCenter(256,0)")
    frame(None, 1, 0)
    renderer.evaluate("r => r.brickCenter(0,0)")
    same(normal, frame(None, 7, 0), "Rebasing lost the distant box")
    renderer.evaluate("r => r.setSolarTick(3201)")
    frame(None, 7, 0)  # Relighting keeps the same visible range.
    renderer.evaluate("r => r.brickPage(0,-4,new Float32Array(),new Uint32Array())")
    frame(None, 1, 0)
    renderer.evaluate("r => { r.setSolarTick(3200); r.setShadows(true,false); }")
    print("Verified wireframe, overdraw, exclusive modes and triangle accounting", flush=True)


def check_water_optics(renderer, wall):
    """Isolate a wall reflection and submerged silhouette by changing only paint."""
    def sample(time, paint):
        renderer.evaluate("""(r, [time, paint]) => {
          r.scene(new Float32Array([
            0, -16,-10, -8, 32,7,32, .78,.62,.35,1,
            0, -16, -3, -8, 32,3,32, .026,.274,.628,4,
            0, -16,-10,-16, 32,14,8, .78,.62,.35,1,
            0,  -6,  4,-10,  5,10,1, ...paint,0, // above water, left
            0,   1, -3,  1,  1, 2,1, ...paint,0, // submerged, right
          ]), 3);
          r.walk([0,5,12], [0,0,-1], 1, 1.5, 0, [0,-100,0]);
          r.waterTime(time);
          if (!r.render()) throw Error('Missing water frame');
        }""", [time, paint])
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    def paint_mask(time):
        red = sample(time, [.95, .01, .01])
        blue = sample(time, [.01, .01, .95])
        return ImageChops.subtract(red.getchannel("R"), blue.getchannel("R"))

    first = paint_mask(2.4)
    # The wall itself is wholly above row 100. Only its reflection can
    # transfer the change of paint to this patch of water.
    reflection = first.crop((125, 125, 190, 188))
    assert ImageStat.Stat(reflection).mean[0] > 1, "Missing scenery reflection"

    def coral(mask):
        return mask.crop((196, 140, 250, 220)).point(lambda c: 255 if c > 8 else 0)

    # Caustics can change the brightness of the coral, but only refraction
    # moves the silhouette of the stationary block between these frames.
    moved = ImageChops.difference(coral(first), coral(paint_mask(3.4)))
    assert moved.histogram()[255] > 15, "Missing refraction"
    print("Verified reflected wall and refracted coral", flush=True)


def check_waterline(renderer, wall):
    """Track a painted brick at close range, from above and at eye level."""
    renderer.evaluate("r => r.setShadows(false,false)")

    def mask(brick, eye, target, time, fov=math.radians(68)):
        images = []
        for paint in ([.99,.01,.01], [.01,.01,.99]):
            renderer.evaluate("""(r, [brick, paint, eye, target, t, fov]) => {
              r.scene(new Float32Array([
                0,...brick,...paint,0,
                0,-16,-6,-16,32,6,32,.02,.25,.57,4,
                0,-16,-8,-16,32,2,32,.12,.17,.19,1,
              ]),3);
              r.walk(eye,target,fov,1.5,0,[0,-100,0]);
              r.waterTime(t);
              if (!r.render()) throw Error('Missing waterline frame');
            }""", [brick, paint, eye, target, time, fov])
            images.append(Image.open(io.BytesIO(wall.screenshot())).getchannel("R"))
        return ImageChops.subtract(*images)

    # A full-stud first probe would leave the view before finding the wall.
    near = mask([-5,0,-1.4713,10,1,1], [0,.15214,.32627], [0,0,0], 0)
    assert ImageStat.Stat(near.crop((188,124,196,132))).mean[0] > 10, "Missing near reflection"

    # This bank ends at row 70. Looking almost straight down rules out a
    # reflection, so a change below its edge indicates foreground bleeding.
    bank = mask([-5,0,-6,10,1,6], [0,5,1.75], [0,0,1.25], 3.8, 1)
    assert bank.crop((0,0,384,70)).getbbox(), "Missing bank"
    assert bank.crop((0,72,384,100)).getextrema()[1] < 5, "Bank refracted into water"

    def stripe(t):
        image = mask([-14,-4,-1,28,2,2], [0,1,10], [0,1,0], t)
        return image.crop((94,150,290,226)).point(lambda c: 255 if c > 6 else 0)

    # A full-width stripe only changes shape if refraction moves it vertically.
    moved = ImageChops.difference(stripe(0), stripe(1.7))
    assert moved.histogram()[255] > 10, "No vertical refraction with a level camera"
    renderer.evaluate("r => r.setShadows(true,false)")
    print("Verified close reflections, bank edges and level-camera refraction", flush=True)


def check_seabed_light(renderer, wall):
    """Moving sunlight on a flat bed should stay aligned as the eye moves."""
    renderer.evaluate("""r => {
      r.setShadows(false,false);
      r.scene(new Float32Array([
        0,-32,-18,-32,64,18,64,.02,.25,.57,4,
        0,-32,-20,-32,64,2,64,.78,.62,.35,1,
      ]),3);
    }""")

    def motion(height, pixels):
        # Translate the camera by an integer number of pixels at the bed.
        x = pixels*2*(height+18)*math.tan(.5)/256
        images = []
        for t in (0, 1.7):
            renderer.evaluate("""(r, [x, h, t]) => {
              r.walk([x,h,0],[x,-18,-.001],1,1.5,0,[0,-100,0]);
              r.waterTime(t);
              if (!r.render()) throw Error('Missing seabed frame');
            }""", [x, height, t])
            green = Image.open(io.BytesIO(wall.screenshot())).getchannel("G")
            images.append(green.crop((80-pixels,32,352-pixels,224)))
        return ImageChops.difference(*images)

    light = motion(-1, 0)
    change = ImageStat.Stat(light).mean[0]
    drift = ImageStat.Stat(ImageChops.difference(light, motion(-1, 48))).mean[0]
    assert change > 1 and drift < 0.2 * change, ("Seabed light drift", change, drift)
    # The near clip plane removes the sheet just before the camera submerges.
    assert ImageStat.Stat(motion(.01, 0)).mean[0] > 1, "Missing light at the waterline"
    renderer.evaluate("r => r.setShadows(true,false)")
    print("Verified world-aligned seabed light below and at the waterline", flush=True)


def check_dry_ground_below_sea_level(renderer, wall):
    """Keep dry terrain dry while actual water is also visible."""
    def render(dry, mode):
        renderer.evaluate("""(r, [dry, mode]) => {
          const finish = -128 - (8 | (3<<4) | (7<<14) | (dry ? 1<<19 : 0));
          r.setShadows(false,false);
          r.scene(new Float32Array([
            0,-12,-6,-14,24,2,28, .70,.60,.48,finish,
            0, 12,-9,-14,22,9,28, .03,.24,.63,4,
          ]),3);
          r.walk([0,5,14],[0,-4,0],1,1.5,0,[0,-100,0]);
          r.waterVolume(mode,0,0);
          if (!r.render()) throw Error('Missing dry floor frame');
        }""", [dry, mode])
        image = Image.open(io.BytesIO(wall.screenshot())).convert("RGB")
        return image.crop((150,90,234,170))

    reference = render(True, 1)
    flagged = render(True, 0)
    unflagged = render(False, 0)
    dry_change = ImageStat.Stat(ImageChops.difference(reference, flagged)).mean[0]
    wet_change = ImageStat.Stat(ImageChops.difference(reference, unflagged)).mean[0]
    assert dry_change < 1 and wet_change > 5, ("Sea tint on dry faces", dry_change, wet_change)
    renderer.evaluate("r => {r.waterVolume(0,0,0); r.setShadows(true,false);}")
    print("Verified dry faces below sea level keep their color beside actual water", flush=True)


def check_cave_lighting(renderer, wall):
    """Advance only wave time with the eye below sea level on a dry floor."""
    def motion(mode, water, animated):
        renderer.evaluate("""(r, [mode, water]) => {
          const finish = -128 - (8 | (3<<4) | (7<<14) | (1<<17) | (1<<19));
          r.setShadows(false,false);
          r.scene(new Float32Array([
            0,-15,-6,-20,18,2,36, .70,.60,.48,finish,
            0,...water, .03,.24,.63,4,
          ]),3);
          r.walk([0,-1,10],[0,-4,1],1,1.5,0,[0,-100,0]);
          r.waterVolume(mode,0,mode === 2 ? -9 : 0);
        }""", [mode, water])
        images = []
        for t in (0, 1.7):
            active = renderer.evaluate("""(r,t) => {
              r.waterTime(t);
              if (!r.render()) throw Error('Missing cave frame');
              return r.waterVisible;
            }""", t)
            assert active == animated, ("Unexpected water processing", mode, water, active)
            image = Image.open(io.BytesIO(wall.screenshot())).convert("RGB")
            images.append(image.crop((10,135,180,245)))
        assert ImageChops.difference(*images).getbbox() is None, ("Moving light on dry rock", mode, water)

    motion(1, [-12,-9,24,22,9,28], False)  # Water entirely behind the camera.
    motion(1, [3,-9,-18,12,9,28], True)   # A visible sheet still needs waves.
    motion(0, [3,-9,-18,12,9,28], True)   # The face flag survives the capture pass.
    # A clipped sheet directly above the eye can belong to a separate volume.
    for mode in (0, 1, 2):
        motion(mode, [-1,-9,9,2,9,2], mode == 0)
    renderer.evaluate("r => {r.waterVolume(0,0,0); r.setShadows(true,false);}")
    print("Verified dry cave lighting and offscreen water culling", flush=True)


def check_water_depth(renderer, wall):
    """The camera height must not flatten the shallows into distant water."""
    renderer.evaluate("""r => {
      const tiles = [];
      for (let x = -16; x < 16; x += 8) for (let z = -16; z < 16; z += 8) {
        const d = x < 0 ? 1 : 12;
        tiles.push(0,x,-18,z, 8,18-d,8, .70,.60,.40,1,
                   0,x, -d,z, 8,   d,8, .03,.24,.63,5);
      }
      r.scene(new Float32Array(tiles), 3);
      // A hidden triangle enables the walking horizon in place of startup fog.
      r.landscape(new Uint8Array(48));
      r.walk([0,112,8], [0,0,0], .2, 1.5, 0, [0,-100,0]);
      r.waterTime(2.4);
      if (!r.render()) throw Error('Missing elevated lake view');
      r.landscape(new Uint8Array());
    }""")
    green = Image.open(io.BytesIO(wall.screenshot())).getchannel("G")

    def strip(x):
        return ImageStat.Stat(green.crop((x - 3, 60, x + 3, 196))).mean[0]

    contrast = strip(120) - strip(264)
    seam = abs(strip(186) - strip(198))
    assert contrast > 20, ("Depth color lost at altitude", contrast)
    assert seam < 0.35 * contrast, ("Hard seam over the bed step", seam, contrast)
    print("Verified continuous depth from 112 studs above the lake", flush=True)


def check_landscape(renderer, wall):
    """Look north at a red ridge 400 studs away, behind a green overlap tile."""
    renderer.evaluate("""r => {
      r.scene(new Float32Array(), 3);
      const mesh = new Uint8Array(6 * 16);
      let offset = 0;
      for (const [z, rgb] of [[-400, [255,0,0]], [-112, [0,255,0]]]) {
        for (const [x,y] of [[0,0], [64,0], [32,108]]) {
          new Int16Array(mesh.buffer, offset, 3).set([x,y,z]);
          mesh[offset+7] = Math.floor(z / 64);
          mesh.set([0,0,127,0, ...rgb,255], offset + 8);
          offset += 16;
        }
      }
      r.landscape(mesh);
    }""")

    def sample(dz):
        renderer.evaluate("""(r, dz) => {
          r.landscapeOffset(0, dz);
          r.walk([32,18,0], [32,18,-1], 1, 1.5, 0, [32,12,0]);
          if (!r.render() || r.triangles !== (dz ? 3 : 2) || r.shadowTriangles || r.pick(0,0).length) {
            throw Error('Expected only the sky and visible landscape triangles');
          }
        }""", dz)
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB").getpixel((192, 128))

    # Chunk -2 is hidden under local bricks until the anchor moves one chunk.
    far, near = sample(0), sample(-1)
    assert far[0] > far[1] + 10 and near[1] > near[0] + 40, (far, near)
    renderer.evaluate("""r => {
      r.explore([32,18,0], 0, 0, 96, 64);
      if (!r.render() || r.triangles) throw Error('Landscape visible in explorer');
      r.landscape(new Uint8Array());
      r.walk([32,18,0], [32,18,-1], 1, 1.5, 0, [32,12,0]);
      if (!r.render() || r.triangles !== 1) throw Error('Landscape failed to clear');
    }""")
    # At eye Z=0 the near edge of chunk -7 is exactly 384 studs
    # away. It should replace the red skyline with a green brick until
    # stepping one stud farther away. Exercise negative wrapped offsets.
    renderer.evaluate("""r => {
      const ridge = new Uint8Array(48);
      for (const [i, x, y] of [[0,0,0],[1,64,0],[2,32,144]]) {
        new Int16Array(ridge.buffer, i*16, 3).set([x,y,-424]);
        ridge[i*16+7] = -7;
        ridge.set([0,0,127,0,255,0,0,255], i*16+8);
      }
      r.landscape(ridge);
      r.brickCenter(0,0);
      r.brickPage(0,-8, new Float32Array([0,0,0,88,64,48,8,0,1,0,0]), new Uint32Array());
    }""")

    def boundary(z):
        renderer.evaluate("""(r,z) => {
          r.walk([32,18,z], [32,18,z-1], 1, 1.5, 0, [32,12,z]);
          if (!r.render() || r.triangles !== (z === 0 ? 7 : 2) ||
              r.shadowTriangles || r.pick(0,0).length) throw Error('Brick/skyline transition failed');
        }""", z)
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB").getpixel((192, 128))

    brick, ridge = boundary(0), boundary(1)
    assert brick[1] > brick[0] + 20 and ridge[0] > ridge[1] + 10, (brick, ridge)
    renderer.evaluate("""r => {
      r.brickPage(0,-8, new Float32Array(), new Uint32Array());
      r.walk([32,18,0], [32,18,-1], 1, 1.5, 0, [32,12,0]);
      if (!r.render() || r.triangles !== 2) throw Error('Page eviction left a hole');
      const ridge = new Uint8Array(48);
      for (const [i, x, y] of [[0,0,0],[1,64,0],[2,32,144]]) {
        new Int16Array(ridge.buffer, i*16, 3).set([x,y,-4096]);
        ridge[i*16+7] = -64;
        ridge.set([0,0,127,0,255,0,0,255], i*16+8);
      }
      r.landscape(ridge);
      if (!r.render() || r.triangles !== 2) throw Error('Horizon culled before 4,096 studs');
    }""")
    print("Verified 384-stud bricks, 4,096-stud skyline, overlap and isolation", flush=True)


def check_brick_faces(renderer, wall):
    """Compare each outward quad against two adjoining boxes in chunk (-3,-3)."""
    renderer.evaluate("r => r.landscape(new Uint8Array())")

    def sample(face, merged):
        renderer.evaluate("""(r, [face, merged]) => {
          const axis = face >> 1, side = face & 1;
          const start = [72,6,72], size = [24,36,16]; // Y in Quad layers
          const rgb = [45,183,83], paint = [0,1,2,3,4,0][face];
          const center = [-172,8,-176], eye = center.slice();
          eye[axis] += side ? 44 : -44;
          if (axis === 1) eye[2] += 0.01; // Keep world up distinct from the view axis.
          r.walk(eye, center, 1, 1.5, 0, center);
          if (merged) {
            // Chunk (-2,-2) belongs to the local window. Its box and
            // face offset the face stream and the first visible instance.
            const box = new Float32Array([0,128,0,128, 8,8,8, 1,0,0,0]);
            const quads = new Uint8Array(32);
            new Int16Array(quads.buffer).set([128,0,128,10*8+5,8,24]);
            start[axis] += side * size[axis];
            new Int16Array(quads.buffer,16).set([...start, 5*8+face,
              size[(axis+1)%3], size[(axis+2)%3]]);
            quads.set([...rgb,paint], 28);
            r.meshedBrickPage(-4,-4,box,new Uint32Array(),quads);
          } else {
            const tint = [1,1,0.86,1.16,1.35][paint];
            const linear = rgb.map(c => tint*((c/255+0.055)/1.055)**2.4);
            const split = axis === 0 ? 2 : 0;
            size[split] /= 2;
            start[1] /= 3;
            size[1] /= 3;
            const box = () => [0,...start,...size,...linear,Number(paint !== 0)];
            const first = box();
            start[split] += size[split];
            r.brickPage(-4,-4,new Float32Array([...first,...box()]),new Uint32Array());
          }
          if (!r.render() || r.triangles !== (merged ? 3 : 13) ||
              r.shadowTriangles || r.pick(0,0).length) throw Error('Wrong page face count');
        }""", [face, merged])
        return Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    for face in range(6):
        boxes, quad = sample(face, False), sample(face, True)
        red, green, blue = quad.getpixel((192, 128))
        assert green > max(red, blue) + 20, (face, red, green, blue)
        diff = ImageStat.Stat(ImageChops.difference(boxes, quad))
        assert max(diff.mean) < 1, (face, diff.mean)

    # A translucent page still uses wrapped coordinates when the local
    # window is a camera-relative scene. Look through red onto green.
    renderer.evaluate("""r => {
      r.scene(new Float32Array(),3);
      r.brickCenter(0,0);
      r.brickPage(-4,-4,new Float32Array(),new Uint32Array());
      r.walk([16,8,-212],[16,8,-240],1,1.5,0,[16,2,-212]);
      r.brickPage(0,-4,new Float32Array([
        0,0,0,8,32,16,2, 0,1,0,0,
        0,0,0,16,32,16,2, 1,0,0,-128-(4<<14)
      ]),new Uint32Array());
      // Glass retains all six faces. Only the opaque box is halved.
      if (!r.render() || r.cameraTriangles !== 6+12+1)
        throw Error('Wrong opaque/glass page count: '+r.cameraTriangles);
      r.brickPage(0,-4,new Float32Array(),new Uint32Array());
    }""")
    red, green, blue = Image.open(io.BytesIO(wall.screenshot())).convert("RGB").getpixel((192,128))
    assert min(red, green) > blue + 25, (red, green, blue)

    renderer.evaluate("""r => {
      const none = new Float32Array(), designs = new Uint32Array();
      // A face on the positive Z boundary still belongs to the preceding chunk.
      const quad = new Uint8Array(16);
      new Int16Array(quad.buffer).set([0,0,64,5,64,108]);
      quad.set([0,255,0,0],12);
      const ridge = new Uint8Array(48);
      for (const [i,x,y] of [[0,0,0],[1,64,0],[2,32,108]]) {
        new Int16Array(ridge.buffer,i*16,3).set([x,y,-224]);
        ridge[i*16+7] = -4;
        ridge.set([0,0,127,0,255,0,0,255], i*16+8);
      }
      r.landscape(ridge);
      r.walk([32,18,0],[32,18,-1],1,1.5,0,[32,12,0]);
      function expect(z, count) {
        r.brickCenter(0,z);
        r.landscapeOffset(0,-z);
        if (!r.render() || r.triangles !== count || r.shadowTriangles || r.pick(0,0).length)
          throw Error('Expected '+count+' triangles at Z='+z+', got '+r.triangles);
      }
      r.meshedBrickPage(0,-4,none,designs,quad);
      expect(0,3);   // The face alone hides its chunk of the skyline.
      expect(-1,3);  // Rebase without a new upload.
      expect(-2,1);  // The close window now owns this chunk.
      expect(16,2);  // Beyond brick range only the ridge remains.
      const box = new Float32Array([0,8,2,8,8,8,8,1,0,0,0]);
      r.meshedBrickPage(0,-4,box,designs,quad);
      expect(0,9);   // Three box faces, one quad and the sky.

      // One chunk and mesh. Groups are 32 studs apart horizontally, 16 vertically.
      const groups = [[8,4,24],[40,4,24],[8,20,24],[8,4,56]];
      const boxes = [], faces = new Uint8Array(16*groups.length);
      groups.forEach(([x,y,z],i) => {
        boxes.push(0,x,y,z-2,4,4,2,1,0,0,0);
        new Int16Array(faces.buffer,i*16,6).set([x+4,3*y,z,5,4,12]);
        faces.set([0,255,0,0],i*16+12);
      });
      r.meshedBrickPage(0,-4,new Float32Array(boxes),designs,faces);
      expect(0,33);  // All four box/quad pairs.
      r.walk([12,6,-222],[12,6,-223],1,1.5,0,[12,0,-222]);
      expect(0,9);   // Only the first pair is in view.
      r.walk([28,14,-222],[28,14,-223],1,1.5,0,[28,8,-222]);
      expect(0,1);   // Even the gap between groups must hide the ridge.
      r.brickPage(0,-4,none,designs);
      expect(0,2);   // Eviction restores the ridge.
    }""")
    print("Verified merged faces, terrain paint, mixed pages and eviction", flush=True)


def check_plastic(renderer, wall):
    """Compare roughness from above and refractive index from the side."""
    renderer.evaluate("""r => {
      const {finishes} = JSON.parse(document.querySelector('#assets').textContent);
      r.scene(new Float32Array([
        0, -4,-1, 0, 8,1,4, 0.02,0.02,0.02, finishes[3][8],  // Plastic, roughness 0.25
        0, -4,-1,-4, 8,1,4, 0.02,0.02,0.02, finishes[3][13], // Plastic, roughness 0.65
        0, -4,-2, 0, 8,1,4, 0.02,0.02,0.02, finishes[0][8],  // IOR 1.00
        0, -4,-3, 0, 8,1,4, 0.02,0.02,0.02, finishes[7][8]   // IOR 2.33
      ]), 3);
    }""")

    def sample(yaw, pitch, focus=(0, 0, 0)):
        renderer.evaluate("""(r, [yaw, pitch, focus]) => {
          r.explore(focus, yaw, pitch, 4, 8/3);
          r.render();
        }""", [yaw, pitch, focus])
        return Image.open(io.BytesIO(wall.screenshot())).convert("L")

    # Rotate away from the reflected sun at constant elevation. The rough
    # tile should have a lower peak and retain a larger fraction of its shine.
    angle = math.tau * 3200 / 9600
    tilt = math.radians(63)
    yaw = math.atan2(-math.cos(angle), -math.sin(angle) * math.cos(tilt))
    pitch = math.asin(math.sin(angle) * math.sin(tilt))
    peak, shoulder, base = [sample(angle, pitch) for angle in (yaw, yaw - 0.75, yaw - 1.9)]

    def highlight(x):
        baseline = base.getpixel((x, 128))
        height = peak.getpixel((x, 128)) - baseline
        return height, (shoulder.getpixel((x, 128)) - baseline) / max(1, height)

    glossy, glossy_spread = highlight(96)
    rough, rough_spread = highlight(288)
    assert glossy > rough + 50 and rough > 10, (glossy, rough)
    assert rough_spread > glossy_spread + 0.15, (glossy_spread, rough_spread)

    # The +X faces receive no direct sunlight and reflect the same horizon
    # at both angles. The IOR 1 control should show no reflections.
    def side(yaw):
        image = sample(yaw, 0, (4, -1.5, 2))
        return [image.getpixel((192, y)) for y in (32, 128, 224)]

    normal, control, high_ior = side(math.pi / 2)
    grazing, grazing_control, _ = side(0.10)
    assert grazing > normal + 50 and normal > control + 10, (normal, grazing, control)
    assert high_ior > normal + 15, (high_ior, normal)
    assert abs(grazing_control - control) <= 2, (control, grazing_control)
    print("GGX highlights and Fresnel reflections verified", flush=True)


def check_id_finishes(renderer, wall):
    """Sample all levels against green, then view two panes from opposite sides."""
    renderer.evaluate("""r => {
      r.setShadows(false,false);
      const rows = [];
      const box = (x,y,z,paint,bits) =>
        rows.push(0,x,y,z,1,1,1,...paint,-128-bits);
      for (let i=0; i<8; i++) {
        const x = i-4, solid = 7<<14;
        const red = [0.20,0,0];
        for (const y of [0,1]) box(x,y,-1,[0,0.65,0],solid);
        if (i) box(x,1,0,red,i<<14);
        box(x,0,0,red,solid | i<<11);
        box(x,-1,0,red,solid | i<<8);
        box(x,-2,0,red,solid | (i%2)<<7);
      }
      r.scene(new Float32Array(rows),3);
      r.explore([0,0,0],0,0,8,16/3);
      r.render();
    }""")
    image = Image.open(io.BytesIO(wall.screenshot())).convert("RGB")

    def samples(y, channel):
        return [image.getpixel((24 + i*48, y))[channel] for i in range(8)]

    # More opacity hides green. Greater transmission reveals it. Emission
    # brightens red independently of the diffuse and specular contributions.
    for values in [samples(56, 1)[::-1], samples(104, 1), samples(152, 0)]:
        assert all(b > a for a, b in zip(values, values[1:])), values
    plastic, metal = samples(200, 0)[:2]
    assert abs(plastic - metal) > 5, (plastic, metal)

    renderer.evaluate("""r => {
      const finish = -128 - ((4<<14) | (3<<8));
      r.scene(new Float32Array([
        0,-1,-1, 0,2,2,1, 0.6,0,0,finish,
        0,-1,-1,-1,2,2,1, 0,0,0.6,finish
      ]),3);
    }""")
    for yaw in [0, math.pi]:
        renderer.evaluate("""(r,yaw) => {
          r.explore([0,0,0],yaw,0,4,8/3);
          r.render();
        }""", yaw)
        red, _, blue = Image.open(io.BytesIO(wall.screenshot())).convert("RGB").getpixel((192,128))
        assert (red > blue if yaw == 0 else blue > red), (yaw, red, blue)
    renderer.evaluate("r => r.setShadows(true,false)")
    print("Opacity, transmission, emission, metal and pane ordering verified", flush=True)


def check_touch_controls(page):
    """Spread two fingers across the HUD, where the canvas has no effect."""
    # Native touch input exercises browser zoom. Scripted DOM events do not.
    session = page.context.new_cdp_session(page)

    def touch(kind, points):
        session.send("Input.dispatchTouchEvent", {"type": kind, "touchPoints": points})

    def center(selector, finger):
        box = page.locator(selector).bounding_box()
        return {
            "id": finger,
            "x": box["x"] + box["width"] / 2,
            "y": box["y"] + box["height"] / 2,
        }

    try:
        for a, b, axis in [("#cameraMode", "#walk", "x"), ("#compass", "#minus", "y")]:
            fingers = [center(a, 1), center(b, 2)]
            touch("touchStart", fingers[:1])
            touch("touchStart", fingers)
            for _ in range(8):
                fingers[0][axis] -= 10
                fingers[1][axis] += 10
                touch("touchMove", fingers)
            touch("touchEnd", [])
            page.evaluate(
                "new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))"
            )
            scale = page.evaluate("visualViewport.scale")
            assert abs(scale - 1) < 0.01, f"Browser zoomed to {scale} on {a} and {b}"
    finally:
        session.detach()
    print("Touch controls kept the page at 1×", flush=True)


def check_touch_diagnostics(page):
    """Keep both panels clear of the controls at the Harbor Row entrance."""
    original = page.viewport_size
    page.locator("#help").click()
    page.locator("#showTriangles").check()
    page.locator("#close").click()
    page.keyboard.press("o")
    page.wait_for_function("/[1-9]/.test(document.querySelector('#diagnosticTriangles').textContent)")
    try:
        for width, height in [(640, 360), (667, 375), (390, 844)]:
            page.set_viewport_size({"width": width, "height": height})
            page.evaluate("""() => {
              const rect = id => {
                const r = document.getElementById(id).getBoundingClientRect();
                if (!r.width || !r.height || r.left < 0 || r.right > innerWidth ||
                    r.top < 0 || r.bottom > innerHeight) throw Error(id+' missing or clipped');
                return r;
              };
              const controls = ['stick','leap','door','compass','reset'];
              for (const id of ['doorLeft','doorRight']) {
                if (!document.getElementById(id).hidden) controls.push(id);
              }
              for (const panel of ['renderLegend','triangleStats']) {
                const a = rect(panel);
                for (const id of controls) {
                  const b = rect(id);
                  if (a.right > b.left && b.right > a.left && a.bottom > b.top && b.bottom > a.top)
                    throw Error(panel+' overlaps '+id+' at '+innerWidth+'×'+innerHeight);
                }
              }
            }""")
    finally:
        page.set_viewport_size(original)
        page.locator("#renderLegend").click()
        page.locator("#showTriangles").evaluate("input => input.click()")
    print("Touch diagnostics cleared the door and movement controls", flush=True)


def check_mouse_look(page):
    """Use a trusted double-click and move with no button held."""
    heading = "document.querySelector('#compass svg').style.transform"
    locked = "document.pointerLockElement === document.querySelector('#scene')"
    page.mouse.dblclick(480, 300)
    page.wait_for_function(locked)
    before = page.evaluate(heading)
    page.mouse.move(544, 318)
    page.wait_for_function(f"old => {heading} !== old", arg=before)
    page.keyboard.press("Escape")
    page.wait_for_function("!document.pointerLockElement")
    assert page.locator("#cameraMode span").inner_text() == "First person"
    print("Double-click captured the mouse, free movement turned the camera and Esc released it", flush=True)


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
    expected = "WebGPU" if backend == "webgpu" else "WebGL 2"
    assert page.locator("#backend").text_content() == "wgpu · " + expected
    assert page.locator("#graphics").inner_text() == expected
    hud = page.locator("#telemetry")
    hud.wait_for()
    canvas.focus()
    camera("Chase")
    landscape = page.locator('#scene[data-landscape="4096"][data-brick-reach="384"]')
    landscape.wait_for(timeout=150000)
    if not args.url:
        position = page.locator("#position")
        assert position.inner_text() == "4, 3, 36"
        page.wait_for_function("""() =>
          /[1-9]/.test(document.querySelector('#fps').textContent) &&
          parseFloat(document.querySelector('#throughput').textContent) > 0""")
        assert page.locator("#throughput").inner_text().endswith(" tri/frame")
        page.keyboard.press("h")
        hud.wait_for(state="hidden")
        page.keyboard.press("h")
        hud.wait_for()
    shot("chase")
    page.keyboard.press("v")
    camera("First person")
    shot("first")
    if backend == "webgl2":
        check_touch_controls(page)

    start = page.locator("#coords").inner_text()
    page.keyboard.down("w")
    try:
        page.wait_for_function("p => document.querySelector('#coords').textContent !== p", arg=start)
        if not args.url:
            page.locator("#door").wait_for()
    finally:
        page.keyboard.up("w")
    if not args.url:
        # A single front door offers one action even on small touch screens.
        assert page.locator("#door span").inner_text() == "Close door"
        for label, name in [("Open door", "closed"), ("Close door", "entrance")]:
            page.keyboard.press("e")
            page.wait_for_function(
                "s => document.querySelector('#door span').textContent === s", arg=label
            )
            assert page.locator("#doorLeft").is_hidden() and page.locator("#doorRight").is_hidden()
            shot(name)
        if backend == "webgl2":
            check_touch_diagnostics(page)
    page.keyboard.press("r")
    page.wait_for_function("p => document.querySelector('#coords').textContent === p", arg=start)

    check_mouse_look(page)
    page.keyboard.press("v")
    camera("Explorer")
    landscape.wait_for(state="detached")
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
        # Reduced motion freezes waves so even a river scene can go idle.
        page.emulate_media(reduced_motion="reduce")
        page.locator("#seed").fill("17427")
        page.locator("#seed").press("Enter")
        page.wait_for_function("document.querySelector('#coords').textContent === 'Plot 0, 0'")
        assert position.inner_text().split(", ")[::2] == ["4", "4"]
        page.wait_for_function("document.querySelector('#fps').textContent === '0 FPS (idle)'")
        assert page.locator("#throughput").inner_text() == "0 tri/frame"
        shot("seed")
        # Destination labels and plots come from this seed's building survey.
        page.locator("#seed").fill("201")
        page.locator("#seed").press("Enter")
        page.locator("#help").click()
        city = page.locator("#buildingDestinations button", has_text="View Minas Tirith")
        approach = city.inner_text().split(" · ")[1]
        city.click()
        page.wait_for_function(
            "p => document.querySelector('#coords').textContent === p", arg="Plot " + approach
        )
        camera("Explorer")
        page.locator("#help").click()
        page.locator("#harbor").click()
        camera("Chase")
        landscape.wait_for(timeout=150000)
        page.wait_for_function("p => document.querySelector('#coords').textContent === p", arg=start)
        shot("return")
        # Stop the chase camera's idle animation while rendering the test wall.
        page.keyboard.press("v")
        camera("First person")
        check_wall(page, args, backend)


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
        touch = backend == "webgl2"
        page = browser.new_page(
            viewport={"width": 960, "height": 600}, is_mobile=touch, has_touch=touch
        )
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
