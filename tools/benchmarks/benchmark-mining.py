"""Measure local mining uploads in the built client with Chromium and Playwright.

Run npm run world first. This replays edits at the server's 20 Hz snapshot
cadence in accelerated time. Rendering, remote players and network are excluded.
"""
import argparse
import json
import shutil
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]

# Hook before Wasm instantiation. Retain the source until after timing so
# comparing byte ranges doesn't distort the measured scene update.
PROBE = """
const probe = window.probe = {writes: [], active: false, elapsed: 0};
const write = GPUQueue.prototype.writeBuffer;
GPUQueue.prototype.writeBuffer = function(buffer, offset, data, start=0, size) {
  if (!probe.active || !(buffer.usage & GPUBufferUsage.VERTEX)) return write.apply(this, arguments);
  const t = performance.now();
  write.apply(this, arguments);
  probe.elapsed += performance.now()-t;
  probe.queue = this;
  if (offset % 40 || !(data instanceof ArrayBuffer)) throw Error('Unexpected WebGPU upload layout');
  probe.writes.push({buffer, offset, bytes:new Uint8Array(data,start,size)});
};
"""

SETUP = """
  if (renderer.backend !== 'webgpu') throw Error('WebGPU required');
  // Use the real snapshot loader, patch generator, walking packer and GPU
  // renderer. No speculative movement or distant worker traffic.
  landscape = {move(){},reset(){}};
  preload = null;
  online = {};
  const seed = shoreBenchmark ? 201 : 42;
  const move = () => shoreBenchmark ? stream(2,-4,2,3,[1,5,20]) : stream(-1,-1,2,3,[54,8,48]);
  const prior = new WeakMap();
  const windowUpdate = renderer.sceneWindow.bind(renderer);
  renderer.sceneWindow = (...args) => {
    probe.active = true;
    try { windowUpdate(...args); } finally { probe.active = false; }
  };
  function collect() {
    let bytes = 0, span = 0, different = 0;
    for (const {buffer,offset,bytes:next} of probe.writes) {
      // Instance is ten f32s. Compare only live rows at the same offset.
      if (next.length % 40) throw Error('Unexpected instance size');
      const prev = prior.get(buffer);
      let first = next.length, end = 0;
      for (let i=0; i<next.length; i+=40) {
        let changed = !prev || offset+i>=prev.length;
        for (let j=i; !changed && j<i+40; j++) changed = next[j] !== prev[offset+j];
        if (changed) {
          different += 40;
          first = Math.min(first,i);
          end = i+40;
        }
      }
      bytes += next.length;
      span += Math.max(0,end-first);
      if (offset) {
        const merged = new Uint8Array(offset+next.length);
        if (prev) merged.set(prev.subarray(0,offset));
        merged.set(next,offset);
        prior.set(buffer,merged);
      } else prior.set(buffer,next);
    }
    const row = {bytes,span,different,writes:probe.writes.length,submit:probe.elapsed};
    probe.writes.length=0;
    probe.elapsed=0;
    return row;
  }
  loadRegion(seed,null);
  move();
  if (!collect().bytes) throw Error('No local WebGPU writes recorded');
"""

SHORE = """
  const {contentChecksum,generatorVersion}=current;
  const base={seed,contentChecksum,generatorVersion,edits:[]};
  loadRegion(seed,base);move();collect();
  const trees=[],bank=[],border=[];
  for(const {x,z,tiles} of cache.values()) {
    tiles.forEach((t,i)=>{
      const u=x*64+(i%8)*8,v=z*64+(i>>3)*8;
      if(t.shore && t.shore.kind !== 'terrain') for(const [brickId,a,y,c] of t.layers.slice(1)){
        const [w,,d]=design(brickId).size;
        const id={x:u+a,y:api.sea_level()+y,z:v+c,brickId};
        const edge = !(id.x%64) || !(id.z%64) || !((id.x+w)%64) || !((id.z+d)%64);
        (edge?border:bank).push(id);
      }
      if(t.feature?.startsWith('tall-')&&t.parts.length) {
        const [brickId,a,y,c]=t.parts[0];
        trees.push({x:u+a,y:api.sea_level()+(t.featureY ?? t.elevation)+y,z:v+c,brickId});
      }
    });
  }
  window.benchmark = async repeats => {
    const results = [];
    const cases = [['tree',trees,1], ['shore',bank,1], ['seam',border,1],
                   ['shore6',bank,6], ['shore20',bank,20]];
    for (const [name,list,batch] of cases) {
      // Stride through this seed's fixtures in the same order on every pass.
      const cuts = Array.from({length:100*batch}, (_,i) => list[i*997 % list.length]);
      if (new Set(cuts).size !== cuts.length) throw Error('Repeated fixture for '+name);
      const rows = [];
      for (let pass=0; pass<=repeats; pass++) {
        loadRegion(seed,base);
        move();
        collect();
        for (let n=0; n<(pass ? 100 : 10); n++) {
          const snap = {...base,removed:cuts.slice(0,(n+1)*batch)};
          const start = performance.now();
          loadRegion(seed,snap);
          const loaded = performance.now();
          move();
          const end = performance.now();
          const row = collect();
          if (!row.bytes) throw Error('Missing upload for '+name);
          if (pass) rows.push({...row,total:end-start,local:end-loaded});
          probe.queue.submit([]);
          if (n%10===9) await probe.queue.onSubmittedWorkDone();
        }
      }
      const pct = (k,q) => rows.map(r=>r[k]).sort((a,b)=>a-b)[Math.ceil(rows.length*q)-1];
      results.push({name,available:list.length,n:rows.length,p50:pct('total',.5),p95:pct('total',.95),
        local95:pct('local',.95),bytes50:pct('bytes',.5),bytes95:pct('bytes',.95),writes95:pct('writes',.95),
        changed:rows.reduce((s,r)=>s+r.different,0)/rows.reduce((s,r)=>s+r.bytes,0)});
    }
    return {results};
  };
"""

RUN = """
  const base = current;
  const trees = [], ground = [];
  for (const {x,z,tiles} of cache.values()) {
    tiles.forEach((t,i) => {
      if (t.shore || t.basin || t.water || t.column) return;
      if (t.feature?.startsWith('tall-')) {
        for (const [brickId,u,y,v] of t.parts)
          trees.push({brickId,x:x*64+(i%8)*8+u,y:api.sea_level()+t.elevation+y,z:z*64+(i>>3)*8+v});
      } else if (!t.feature) {
        ground.push({chunk:[x,z],i,y:api.sea_level()+t.elevation-1});
      }
    });
  }
  let random = 42;
  function shuffle(list) {
    for (let i=list.length-1;i>0;i--) {
      random = (Math.imul(random,1664525)+1013904223)>>>0;
      const j = random%(i+1);
      [list[i],list[j]]=[list[j],list[i]];
    }
  }
  shuffle(trees);
  shuffle(ground);
  // Same ordered set of edits for each load. All masks use absolute Y.
  function snapshots(kind,rate,count) {
    const removed = [], sections = new Map(), frames = [];
    const batch = Math.max(1,rate/20);
    for(let n=0;n<count;n++) {
      if (kind==='trees') removed.push(trees[n]);
      else {
        const {chunk,i,y} = ground[n], section = Math.floor(y/96);
        const key = chunk+':'+section;
        if(!sections.has(key)) sections.set(key,{chunk,section,words:Array(27).fill(0n)});
        sections.get(key).words[y%4===3 ? Math.floor((y%96)/4) : 24+y%4] |= 1n<<BigInt(i);
      }
      if ((n+1)%batch===0) {
        const mined = [...sections.values()].map(({chunk,section,words})=>({
          chunk,section,mask:words.map(w=>w.toString(16).padStart(16,'0')).join('')
        }));
        frames.push({...base,removed:removed.slice(),mined});
      }
    }
    return frames;
  }
  window.benchmark = async (repeats) => {
    const count = 120;
    if (Math.min(trees.length,ground.length)<count)
      throw Error('Not enough fixtures: '+[trees.length,ground.length]);
    // The following render can also upload shared terrain and shadow
    // supports. Capture these separately from the changed chunk buffers.
    renderer.setSolarTick(6720);
    renderer.setShadows(true,false);
    const draw = async () => {
      renderer.walk([54,10,48],[54,10,47],68*rad,16/9,0,[54,8,48]);
      probe.active = true;
      try {
        if (!renderer.render()) throw Error('Could not render probe');
      } finally { probe.active = false; }
      await probe.queue.onSubmittedWorkDone();
      return collect();
    };
    await draw();
    const draws = {};
    for (const kind of ['trees','terrain']) {
      loadRegion(seed,base);
      move();
      collect();
      await draw();
      loadRegion(seed,snapshots(kind,4,1)[0]);
      move();
      draws[kind] = {chunk:collect(),followingDraw:await draw()};
    }
    const results = [];
    for (const kind of ['trees','terrain']) {
      for (const rate of [4,40,120,400]) {
        const frames = snapshots(kind,rate,count);
        const rows = [];
        for(let pass=0;pass<=repeats;pass++) {
          loadRegion(seed,base);
          move();
          collect();
          let tick=0;
          for(const snapshot of pass ? frames : frames.slice(0,8)) {
            const start = performance.now();
            loadRegion(seed,snapshot);
            const loaded = performance.now();
            move();
            const end = performance.now();
            const row = collect();
            if (!row.bytes) throw Error('Edit did not trigger a write');
            if (pass) rows.push({...row,update:end-start,local:end-loaded});
            // Flush actual writes without timing a draw or the GPU fence.
            probe.queue.submit([]);
            if (++tick%12===0 || tick===frames.length || (!pass && tick===8)) await probe.queue.onSubmittedWorkDone();
          }
        }
        const sum = key => rows.reduce((a,r)=>a+r[key],0);
        const p95 = key => rows.map(r=>r[key]).sort((a,b)=>a-b)[Math.ceil(rows.length*.95)-1];
        const perSecond = rate/(count*repeats);
        results.push({kind,rate,updates:rows.length,writesPerSecond:sum('writes')*perSecond,
          MiBPerSecond:sum('bytes')*perSecond/1048576,
          singleSpanPercent:100*sum('span')/sum('bytes'),
          changedRowsPercent:100*sum('different')/sum('bytes'),
          p95UpdateMs:p95('update'),p95LocalMs:p95('local'),p95WriteMs:p95('submit')});
      }
    }
    return {draws,results};
  };
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chromium", default=shutil.which("chromium"))
    parser.add_argument("--hardware", action="store_true", help="Use the system WebGPU adapter")
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--shore", action="store_true", help="Measure shoreline cuts and chunk boundaries")
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("repeats must be positive")
    html = (ROOT / "target/world/index.html").read_text()
    if html.count("  frame(0);") != 1:
        raise ValueError("Rebuild the client with npm run world")
    config = "  const shoreBenchmark = " + json.dumps(args.shore) + ";"
    html = html.replace("  frame(0);", config + SETUP + (SHORE if args.shore else RUN))
    flags = ["--enable-unsafe-webgpu"]
    if not args.hardware:
        flags += ["--enable-unsafe-swiftshader", "--use-angle=swiftshader",
                  "--enable-features=Vulkan,UseSkiaRenderer", "--use-vulkan=swiftshader"]
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=args.chromium, args=flags)
        page = browser.new_page(viewport={"width": 160, "height": 90})
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
        page.add_init_script(PROBE)
        url = "http://127.0.0.1/benchmark"
        page.route(url, lambda route: route.fulfill(body=html, content_type="text/html", headers={
            "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp"
        }))
        page.goto(url)
        page.wait_for_function("typeof window.benchmark === 'function' || document.querySelector('#status').textContent.includes('Unable')", timeout=120000)
        if errors:
            raise RuntimeError(errors)
        report = page.evaluate("n => benchmark(n)", args.repeats)
        if errors:
            raise RuntimeError(errors)
        print(json.dumps({"chromium": browser.version, "adapter": page.evaluate(
            "async () => (await navigator.gpu.requestAdapter()).info.architecture"), **report}, indent=2))
        browser.close()


if __name__ == "__main__":
    main()
