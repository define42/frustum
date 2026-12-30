// The offline HTML has no worker URL or network dependency. Share the
// compiled world module, but give the landscape its own Wasm memory/cache.
function landscapeWorker() {
  let world;
  self.onmessage = ({data: {init, cx, cz, request}}) => {
    if (init) {
      const {module, seed, content, save} = init;
      world = new WebAssembly.Instance(module).exports;
      const ptr = world.reserve_input(content.length + save.length);
      if (!ptr) throw Error('Landscape content is too large');
      const input = new Uint8Array(world.memory.buffer, ptr, content.length + save.length);
      input.set(content);
      input.set(save, content.length);
      const result = world.init_world(seed, content.length);
      const json = new Uint8Array(world.memory.buffer, result, world.output_len());
      const {error} = JSON.parse(new TextDecoder().decode(json));
      if (error) throw Error(error);
    }
    const ptr = world.read_landscape(cx, cz);
    const bytes = new Uint8Array(world.memory.buffer, ptr, world.output_len()).slice();
    self.postMessage({cx, cz, request, bytes}, [bytes.buffer]);
  };
}

function createLandscape(module) {
  let worker, init, shown, failed = false, request = 0;

  function clear() {
    if (shown) renderer.landscape(new Uint8Array());
    shown = null;
    delete canvas.dataset.landscape;
  }

  function fallback(error) {
    // A browser that disallows blob workers can still play the local scene.
    console.warn('Distant landscape unavailable', error);
    failed = true;
    worker?.terminate();
    clear();
    dirty = true;
  }

  function start() {
    const source = new Blob(['(', landscapeWorker.toString(), ')()'], {type:'text/javascript'});
    const url = URL.createObjectURL(source);
    try {
      worker = new Worker(url);
    } finally {
      URL.revokeObjectURL(url);
    }
    worker.onerror = fallback;
    worker.onmessage = ({data}) => {
      if (failed || stopped || data.request !== request || !player) return;
      try {
        renderer.landscape(data.bytes);
        shown = {cx:data.cx, cz:data.cz, seed:current.seed, checksum:current.contentChecksum};
        canvas.dataset.landscape = api.landscape_reach();
        dirty = true;
      } catch (e) { fallback(e); }
    };
  }

  return {
    reset(seed, content, save) {
      ++request;
      init = {module, seed, content, save};
      // A multiplayer snapshot can change edits without changing the
      // landscape seed. Keep the old horizon up while the worker refreshes it.
      if (shown && shown.seed === seed && shown.checksum === current.contentChecksum) shown.stale = true;
      else clear();
    },
    move(cx, cz, walking) {
      ++request;
      if (!walking || failed) return clear();
      if (shown) {
        const dx = shown.cx - cx, dz = shown.cz - cz;
        if (Math.max(Math.abs(dx), Math.abs(dz)) > 1) clear();
        else {
          renderer.landscapeOffset(dx, dz);
          if (!dx && !dz && !shown.stale) return;
        }
      }
      try {
        if (!worker) start();
        worker.postMessage({init, cx, cz, request});
        init = null;
      } catch (e) { fallback(e); }
    }
  };
}
