// The walking worker gets the same chunk packer as the viewer. Only the
// renderer owns GPU mesh IDs, so encode a short local mesh table for each job.
let api, finishes, meshes;
const byDetail = [new Map(), new Map(), new Map(), new Map()];
const decoder = new TextDecoder();

function geometry({meshId}, detail = 0, hidden) {
  const lookup = byDetail[detail];
  const key = hidden ? meshId + '/' + hidden : meshId;
  if (!lookup.has(key)) lookup.set(key, meshes.push([meshId, detail, hidden]));
  return lookup.get(key);
}

self.onmessage = ({data:{init, generation, jobs}}) => {
  if (init) {
    api = workerWorld(init,api);
    finishes = init.finishes;
    designs.clear();
    templates.clear();
  }
  for (const {x,z,cx,cz} of jobs) {
    const start = performance.now();
    const ptr = api.read_scene_chunk(x,z,false);
    // Transfer a copy of the compact tiles for radar, picking and later edits.
    // Wasm owns the original and can overwrite it on its next call.
    const bytes = new Uint8Array(api.memory.buffer,ptr,api.output_len()).slice();
    const tiles = JSON.parse(decoder.decode(bytes));
    if (tiles.error) throw Error(tiles.error);
    const chunk = expandChunk(x,z,tiles);
    updateDetail(chunk,cx,cz,2,3,[32,0,32]);
    meshes = [];
    for (const table of byDetail) table.clear();
    const masks = [];
    const records = chunkRecords(chunk,masks);
    const {selectors,starts} = chunk.packed;
    const {levels} = chunk;
    const workerMs = performance.now()-start;
    self.postMessage({generation,x,z,bytes,meshes,records,selectors,starts,levels,workerMs},
      [bytes.buffer,records.buffer,selectors.buffer,starts.buffer,levels.buffer]);
  }
};
