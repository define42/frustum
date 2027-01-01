import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';

const source = readFileSync(new URL('../client/multiplayer.mjs',import.meta.url),'utf8');

function client(welcome = {}) {
  let socket, heartbeat, now = 0, size;
  const sent = [], steps = [], sync = [], order = [];
  class Socket {
    static OPEN = 1;
    readyState = 1;
    constructor() { socket = this; }
    send(data) { sent.push(JSON.parse(data)); }
  }
  const memory = new WebAssembly.Memory({initial:1});
  const api = {
    memory,
    reserve_input(n) { size = n; return 8; },
    set_flow() {
      order.push(['physics',JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer,8,size)))]);
    },
    reconcile_player(reset,edited) {
      order.push('predict');
      const frame = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer,8,size)));
      sync.push({reset,edited,frame});
      return true;
    },
    predict_player(...args) { steps.push(args); return {}; },
  };
  const report = {open:false};
  const page = {
    api, read:result=>result, pack:{}, TextEncoder, URL, WebSocket:Socket,
    loadRegion:()=>order.push('world'), updateFlow:rows=>order.push(['render',structuredClone(rows)]),
    window:{location:{href:'https://example.test/'}}, history:{},
    document:{addEventListener(){},querySelector:()=>({})},
    $:id=>id==='frameReport'?report:{classList:{add(){}},querySelector:()=>({})},
    performance:{now:()=>now}, setInterval(fn) { heartbeat=fn; },
    notify(){}, lighting:{resync(){}}, createCrowd:()=>({sync(){}}),
    player:{}, current:{seed:201}, avatar:null, firstPerson:false, enterWalk(){},
    clamp:(n,min,max)=>Math.max(min,Math.min(max,n)),
  };
  const online = runInNewContext(source+'\nconnectMultiplayer()',page);
  const receive = message => socket.onmessage({data:JSON.stringify(message)});
  receive({type:'welcome',id:1,...welcome});
  const state = {id:1,position:[0,0,0],distance:0,respawns:0};
  const snapshot = prediction => receive({type:'snapshot',players:[state],revision:1,online:1,prediction});
  const move = (x,z,ticks=1) => online.move(x,z,false,false,now+=17,ticks);
  return {sent,steps,sync,move,snapshot,heartbeat,report,state,online,receive,order};
}

test('flow arrives after terrain and before prediction, including flow-only frames and drainage', () => {
  const {order,state,receive,online,sent} = client();
  const frame = {type:'snapshot',players:[state],revision:7,online:1,prediction:{seq:0,held:0}};
  const flow = [[-2,32740,2,32748]];
  receive({...frame,changes:{seed:201,edits:[]},flow});
  receive(frame);
  receive({...frame,flow:[]});
  assert.deepEqual(order,['world',['physics',flow],['render',flow],'predict','predict',
    ['physics',[]],['render',[]],'predict']);
  assert.equal(online.revision,7);
  assert.deepEqual(sent,[]);
});

test('predict exactly what was sent, including a one-frame press, turns and heartbeats', () => {
  const {sent,steps,sync,move,snapshot,heartbeat} = client();
  snapshot({seq:0,held:0});
  assert.equal(sync[0].reset,true);
  move(0,0,9);
  move(1,0);
  move(0,1);
  move(0,0);
  assert.deepEqual(steps,[
    [1,0,0,false,false,1], [2,1,0,false,false,1],
    [2,1,0,false,false,1], [3,0,0,false,false,1],
  ]);
  assert.equal(sent.length,3);
  assert.deepEqual(sent[1],{type:'input',seq:2,movement:[1,0],jump:false,sprint:false});
  move(0,1);
  heartbeat();
  assert.equal(sent.length,5);
  assert.deepEqual(sent[4],sent[3]);
  move(0,1);
  assert.equal(sent.at(-1).seq,4);
  assert.equal(steps.at(-1)[0],4);
  move(0,0);
  assert.equal(sent.at(-1).seq,5);
});

test('opening the frame report resets pending prediction before walking resumes', () => {
  const {steps,sync,move,snapshot,report} = client();
  snapshot({seq:0,held:0});
  move(1,0);
  report.open = true;
  snapshot({seq:1,held:0});
  report.open = false;
  move(1,0,9);
  assert.equal(sync.at(-1).reset,true);
  assert.equal(steps.at(-1).at(-1),1);
});

test('unpredicted movement interpolates visual lift separately from physical height', () => {
  const {snapshot,move,state} = client();
  snapshot();
  state.soleLift = .22;
  snapshot();
  const frame = move(0,0);
  assert.equal(frame.position[1],0);
  assert.equal(frame.soleLift,.22 * (17/50));
});

test('wait for walking-region data after Explore and accept legacy snapshots', () => {
  const {sent,steps,sync,move,snapshot} = client();
  snapshot();
  move(0,0);
  assert.ok(!('seq' in sent[0]));
  snapshot({seq:0,held:2});
  move(0,1);
  snapshot({seq:1,held:1});
  snapshot();
  move(0,0);
  assert.equal(steps.length,1);
  snapshot({seq:0,held:1});
  move(0,0);
  assert.deepEqual(sync.map(s=>s.reset),[true,false,true]);
  assert.equal(steps.length,2);
  assert.equal(steps[1][0],sent.at(-1).seq);
});

test('mining sends only the target and waits for the terrain snapshot', () => {
  const legacy = client();
  legacy.snapshot({seq:0,held:0});
  assert.equal(legacy.online.mine(0,100,0),false);
  const {sent,online,receive,sync,snapshot} = client({miningReach:12,miningCooldownTicks:15});
  snapshot({seq:0,held:0});
  assert.equal(online.mine(4,-1,9),false);
  let confirmed;
  assert.equal(online.mine(4,32766,9,ok=>confirmed=ok),true);
  assert.deepEqual(sent,[{type:'mine',x:4,y:32766,z:9}]);
  receive({type:'mineAck',x:4,y:32766,z:9,revision:2,removedQuads:1});
  assert.equal(sync.length,1);
  assert.equal(online.revision,1);
  assert.equal(confirmed,undefined);
  receive({type:'snapshot',players:[online.self],revision:2,online:1,prediction:{seq:0,held:0}});
  assert.equal(confirmed,true);
  snapshot();
  assert.equal(online.mine(4,32763,9),false);
});

test('brick requests share the terrain acknowledgement and cooldown gate',()=>{
  const {sent,online,receive,snapshot}=client({miningReach:12,miningCooldownTicks:15});
  snapshot({seq:0,held:0});
  const brick={x:-1,y:32768,z:9,brickId:'0xFFEEDDCCABCD1234'},point=[-1,7,9];
  assert.ok(online.mine(-1,32768,9,undefined,brick,point));
  assert.deepEqual(sent,[{type:'mineBrick',brick,point}]);
  assert.equal(online.mine(2,32760,9),false);
  receive({type:'mineAck',brick,revision:2});
  assert.equal(online.mine(2,32760,9),false);
  receive({type:'snapshot',players:[online.self],revision:2,online:1,prediction:{seq:0,held:0}});
  assert.ok(online.mine(2,32760,9));
});
