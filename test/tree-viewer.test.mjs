import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

// Exercise the shared MCP / offline viewer. Record triangle ranges in draw order.
const html = readFileSync(new URL('../examples/tree/viewer.html', import.meta.url), 'utf8');
const source = html.slice(html.indexOf('function partitionGlass('), html.indexOf('function renderer()'));

function viewer() {
  const calls = [];
  const gl = {
    enable(){}, disable(){}, depthMask(){},
    drawArrays(mode,first,count) { calls.push([first, count]); },
  };
  const {partitionGlass,drawLayer} = runInNewContext(source + '\n({partitionGlass,drawLayer})', {gl});
  return {
    partitionGlass,
    draw(vertices,glass,[x,y,z]) {
      calls.length = 0;
      drawLayer(vertices,120,glass,[0,0,x,0,0,y,0,0,z]);
      return calls.slice();
    },
  };
}

function pane(start,min,max) {
  return {start,count:30,min,max,center:min.map((v,i)=>(v+max[i])/2)};
}

test('layers below the first visible part draw no floor or contact shadow', () => {
  const {draw} = viewer();
  assert.deepEqual(draw(0,null,[1,1,1]),[]);
  assert.deepEqual(draw(30,null,[1,1,1]),[[0,30],[120,6]]);
});

test('a short pane in front of one end of a long pane stays in front as the camera turns', () => {
  const {partitionGlass,draw} = viewer();
  const wide = pane(0,[0,0,0],[32,1,1]);
  const small = pane(30,[0,0,1],[1,1,2]);
  const glass = partitionGlass([small,wide]);
  // The wide pane's centre projects closer from +X, but the whole pane is behind Z=1.
  assert.deepEqual(draw(0,glass,[.45,.35,.82]),[[120,6],[0,30],[30,30]]);
  assert.deepEqual(draw(0,glass,[-.45,.35,-.82]),[[120,6],[30,30],[0,30]]);
});

test('touching tiles stay in separate bands despite GLB float rounding', () => {
  const {partitionGlass,draw} = viewer();
  // The GLB accessor bounds are single precision, while node translations are doubles.
  const lower = pane(0,[0,0,0],[.32,.013333334,.01]);
  const upper = pane(30,[0,4/300,0],[.01,8/300,.01]);
  const glass = partitionGlass([upper,lower]);
  assert.deepEqual(draw(0,glass,[.45,.35,.82]).slice(1),[[0,30],[30,30]]);
  assert.deepEqual(draw(0,glass,[-.45,-.35,-.82]).slice(1),[[30,30],[0,30]]);
});

test('a later split can expose a gap along an earlier axis', () => {
  const {partitionGlass,draw} = viewer();
  const tall = pane(0,[.01,0,.01],[.99,1,31.99]);
  const short = pane(30,[1.01,0,.01],[1.99,1,.99]);
  const bridge = pane(60,[.01,0,33.01],[1.99,1,33.99]);
  const far = pane(90,[3.01,0,.01],[3.99,1,.99]);
  // The bridge spans both X intervals but separates along Z. An unrelated
  // fourth pane must not change the order of the original pair.
  for (const pieces of [[tall,short,bridge],[tall,short,bridge,far]]) {
    const glass = partitionGlass(pieces);
    const order = draw(0,glass,[.45,.35,.82]).slice(1).map(([start])=>start);
    assert.ok(order.indexOf(0)<order.indexOf(30));
  }
});

test('separated bands can use different axes and overlapping bounds fall back to depth', () => {
  const {partitionGlass,draw} = viewer();
  const glass = partitionGlass([
    pane(30,[0,0,0],[2,1,1]), pane(60,[0,0,2],[2,1,3]),
    pane(90,[3,0,0],[4,1,2]), pane(0,[3,0,1],[4,1,3]),
  ]);
  assert.deepEqual(draw(0,glass,[1,0,-1]).slice(1),[[60,30],[30,30],[0,30],[90,30]]);
  assert.deepEqual(draw(0,glass,[-1,0,1]).slice(1),[[90,30],[0,30],[30,30],[60,30]]);
});
