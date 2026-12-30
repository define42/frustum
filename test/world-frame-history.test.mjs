import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../client/diagnostics.mjs',import.meta.url),'utf8');

test('a hitch stays inspectable after small overruns displace it from recent history', () => {
  const log = runInNewContext(source+'\ncreateFrameLog(2)');
  const gpu = {renderWidth:1024,renderHeight:768,shadowTriangles:0,shadowCpuMs:0};
  log.begin(0);
  log.finish(5,true,'Chase',gpu);
  log.begin(110);
  const hitch = log.worst;
  assert.equal(hitch,log.records()[0]);
  log.resetInterval();
  for (const start of [110,127,144]) {
    log.finish(start+2,true,'Map',gpu);
    log.begin(start+17);
  }
  assert.deepEqual(Array.from(log.records(),f => f.frame),[4,3]);
  assert.equal(log.worst,hitch);
  assert.equal(hitch.frameMs,110);
  assert.equal(hitch.camera,'Chase');
  assert.equal(log.peak.frameMs,17);
  log.finish(300,false,'Map',gpu);
  assert.equal(log.worst.frameMs,139);
  assert.equal(log.worst.submitted,false);
  log.clear();
  assert.equal(log.worst,null);
  assert.equal(log.records().length,0);
});
