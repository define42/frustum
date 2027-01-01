import assert from 'node:assert/strict';
import test from 'node:test';
import {readFileSync} from 'node:fs';
import {runInNewContext} from 'node:vm';

const source = readFileSync(new URL('../client/mining.mjs',import.meta.url),'utf8');
const camera = {eye:[4,8,4],target:[4,8,3],shift:0,fov:Math.PI/2};

function harness(multiplayer = false) {
  const elements = {}, cuts = [];
  const $ = id => elements[id] ??= {style:{}, dataset:{}, setAttribute(k,v){this[k]=v;}};
  const dig = {pointer:null};
  const cell = {x:4,y:32767,z:-4,min:[0,5,-8],max:[8,6,0]};
  const api = {
    mining_target(...args){api.ray=args;return cell;},
    mine_local(...args){cuts.push(args);return {edits:[]};},
  };
  const online = multiplayer && {mine(...args){cuts.push(args);return true;}};
  const scope = {$,dig,api,current:{},player:{position:[4,3,4]},read:v=>v,document:{},dirty:false,
    online:online||null,innerWidth:1000,innerHeight:500,TextEncoder,pack:{},
    refreshRegion(){api.updated=true;},notify(e){throw Error(e);}};
  const mining=runInNewContext(source+'\ncreateMining()',scope);
  mining.aim(camera,0,0);
  return {mining,api,cell,cuts,dig,scope,$};
}

test('center ray follows the shifted chase projection across signed chunks',()=>{
  const {mining,api,$}=harness();
  assert.deepEqual(api.ray.slice(3),[4,8,4,0,0,-1]);
  mining.aim({...camera,shift:.24},-1,2);
  assert.deepEqual(api.ray.slice(3,6),[-60,8,132]);
  assert.ok(Math.abs(api.ray[7]-.24)<1e-10);
  assert.doesNotMatch($('mineEdges').d,/NaN|Infinity/);
});

test('release, changing cell and protected surfaces cancel progress',()=>{
  const {mining,api,cell,cuts,$,scope}=harness();
  mining.press(1);
  mining.step(0);
  mining.release(1);
  mining.step(260);
  mining.press(2);
  mining.step(300);
  cell.y-=4;
  cell.min[1]-=4/3; cell.max[1]-=4/3;
  scope.current={};
  mining.aim(camera,0,0);
  mining.step(550);
  assert.equal(cuts.length,0);
  mining.step(800);
  assert.deepEqual(cuts,[[4n,32763,-4n]]);
  assert.ok(api.updated);
  cell.protected=true;
  mining.aim(camera,0,0);
  assert.equal($('mining').dataset.state,'protected');
  mining.step(1000);
  mining.step(1400);
  assert.equal(cuts.length,1);
});

test('a held touch waits for confirmation and a fresh aim between cuts',()=>{
  const {mining,cell,cuts,dig}=harness(true);
  dig.pointer=42;
  for (const t of [0,250,500,700]) mining.step(t);
  assert.equal(cuts.length,1);
  cuts[0][3](true);
  cell.y-=4;
  cell.min[1]-=4/3; cell.max[1]-=4/3;
  mining.aim(camera,0,0);
  mining.step(720);
  mining.step(970);
  assert.equal(cuts.length,2);
  cuts[1][3](false);
  assert.equal(dig.pointer,null);
  mining.step(1500);
  assert.equal(cuts.length,2);
});

test('two bricks in one terrain cell require separate holds and retain the full design',()=>{
  const {mining,cell,cuts,scope}=harness(true);
  cell.brick={x:1,y:32766,z:-4,brickId:'0xFFEEDDCCABCD1234'};
  cell.point=[1,6,-3];
  scope.current={};
  mining.aim(camera,0,0);
  mining.press(9);
  mining.step(0);
  cell.brick={...cell.brick,x:3};
  scope.current={};
  mining.aim(camera,0,0);
  mining.step(250);
  assert.equal(cuts.length,0);
  mining.step(500);
  assert.equal(cuts.length,1);
  assert.deepEqual(cuts[0].slice(4),[cell.brick,cell.point]);
});

test('moving between plates inside one cell restarts the mining hold',()=>{
  const {mining,cell,cuts,scope}=harness();
  cell.y=32766;
  cell.min[1]=6;
  cell.max[1]=19/3;
  scope.current={};
  mining.aim(camera,0,0);
  mining.press(1);
  mining.step(0);
  cell.y--;
  cell.min[1]=17/3;
  cell.max[1]=6;
  scope.current={};
  mining.aim(camera,0,0);
  mining.step(250);
  assert.equal(cuts.length,0);
  mining.step(500);
  assert.deepEqual(cuts,[[4n,32765,-4n]]);
});
