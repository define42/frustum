// One immutable record per emitter. Keep the five vec4s in sync with
// frustum-renderer/src/particles.rs and the particle vertex shader.
const emitterStride = 20;
const particleShape = {dot:0, mist:1, flake:2, streak:3, leaf:4, glow:5, ring:6};

function particleHash(key) {
  key = Math.imul(key ^ key>>>16, 0x7feb352d);
  key = Math.imul(key ^ key>>>15, 0x846ca68b);
  return (key ^ key>>>16) >>> 0;
}

// Hash absolute signed plot coordinates. Store chunk-local positions to
// preserve precision even at the edge of the signed 32-bit world.
function chunkEmitters(chunk, palette, seed) {
  const sources = [];
  function add(rule,key,x,y,z) {
    const roll = particleHash(key);
    if (!rule.opacity || roll >= rule.density*0x100000000) return;
    const rgb = parseInt(rule.color.slice(1),16);
    const [vx,vy,vz] = rule.velocity;
    sources.push(x,y+rule.offset,z,particleHash(roll^0xb5297a4d)/0x100000000,
      (rgb>>16)/255,((rgb>>8)&255)/255,(rgb&255)/255,rule.opacity,
      vx,vy,vz,rule.lifetime,rule.size,rule.growth,rule.spread,rule.wind,
      particleShape[rule.shape],+rule.emissive,rule.time==='night' ? -1 : rule.time==='day' ? 1 : 0,rule.count);
  }
  for (let i=0; i<chunk.tiles.length; i++) {
    const t = chunk.tiles[i];
    const rules = Object.hasOwn(palette.particles,t.biome) ? palette.particles[t.biome] : null;
    const surface = t.surfaceId && palette.surfaces[t.surfaceId].particles;
    if (!rules && !surface) continue;
    const u = i%8, v = i>>3, x = u*8+4, z = v*8+4;
    const root = Math.imul(chunk.x*8+u,0x9e3779b1) ^ Math.imul(chunk.z*8+v,0x85ebca77) ^ seed;
    const floor = (t.basin ? -t.basin.depth : t.elevation)/3;
    const mount = t.featureY == null ? floor : t.featureY/3;
    const top = t.surfaceId ? mount+1/3 : t.shore ? t.shore.heights[10]/3 : floor;
    for (let j=0; j<surface?.length; j++) {
      add(surface[j],root ^ Math.imul(j+1,0x27d4eb2d),x,top,z);
    }
    for (let j=0; j<rules?.length; j++) {
      const rule = rules[j], key = root ^ Math.imul(j+1,0xc2b2ae35);
      switch (rule.source ?? 'atmosphere') {
        case 'atmosphere':
          // Rain and snow start above their landing height. Keep indoor
          // rooms clear even where the roof covers only part of the plot.
          if (!t.feature?.startsWith('building.')) {
            add(rule,key,x,Math.max(0,top)-Math.min(0,rule.velocity[1]*rule.lifetime),z);
          }
          break;
        case 'terrain':
          if (top>0 && !t.surfaceId && !t.feature?.startsWith('building.') && !t.feature?.startsWith('paving.')) {
            add(rule,key,x,top,z);
          }
          break;
        case 'water':
          if (t.column) {
            for (const w of t.column.water ?? []) {
              if (rule.offset >= (w.bottom-w.top)/3) add(rule,key,x,(w.top-api.sea_level())/3,z);
            }
          } else if (top<0 && rule.offset>=top) add(rule,key,x,0,z);
          break;
        case 'vegetation': {
          if (t.feature !== rule.template) break;
          let height = 0;
          for (const [hex,,py] of t.parts) height = Math.max(height,py/3+design(hex).size[1]);
          if (height>0) add(rule,key,x,mount+height,z);
          break;
        }
        case 'brick': {
          // A dense building cannot monopolize the source upload. Use
          // the first eight matching feature bricks per rule and plot.
          const id = rule.brickId.toLowerCase();
          let matches = 0;
          for (const [hex,px,py,pz] of t.parts) {
            if (hex.toLowerCase() !== id) continue;
            const [w,h,d] = design(hex).size;
            const salt = Math.imul(px,73856093)^Math.imul(py,19349663)^Math.imul(pz,83492791);
            add(rule,key^salt,x-4+px+w/2,mount+py/3+h,z-4+pz+d/2);
            if (++matches===8) break;
          }
          break;
        }
      }
    }
  }
  return new Float32Array(sources);
}

let hasEmitters = false;
function updateParticles(cx,cz) {
  if (!mapColors?.particles) return;
  let length = 0;
  const nearby = [];
  for (const chunk of cache.values()) {
    if (Math.max(Math.abs(chunk.x-cx),Math.abs(chunk.z-cz))>2) continue;
    const emitters = chunk.emitters ??= chunkEmitters(chunk,mapColors,current.seed);
    if (emitters.length) {
      nearby.push(chunk);
      length += emitters.length;
    }
  }
  if (!length && !hasEmitters) return;
  const data = new Float32Array(length);
  let index = 0;
  for (const {x,z,emitters} of nearby) {
    data.set(emitters,index);
    const end = index+emitters.length;
    for (; index<end; index+=emitterStride) {
      data[index] += (x-cx)*64;
      data[index+2] += (z-cz)*64;
    }
  }
  renderer.particleSources(data);
  hasEmitters = length>0;
}
