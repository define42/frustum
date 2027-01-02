// Camera, instances and shadow map are all relative to the central chunk.
struct Frame {
    view_proj: mat4x4f,
    light: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,     // w switches on the walking sky and fog
    foot: vec4f,    // w selects explicit sRGB encoding
    viewport: vec4f, // width, height, water phase, dry / blended / captured / distant
    landscape: vec4f, // xyz are chunk offsets, w is fog reach (zero until ready)
    brick_origin: vec4f, // xz are wrapped studs, y enables chunk offsets, w is the brick radius
    sun: vec4f,   // active light direction, geometry shadows
    orbit: vec4f, // solar direction, cloud occlusion
    cycle: vec4f, // day, twilight, night, direct strength
    liquid: vec4f, // mode (sea, dry, pool), pool top and bottom
    road_lights: array<vec4f,8>, // chunk-relative lamp XYZ, power
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var badge: texture_2d<f32>;
@group(0) @binding(4) var badge_sampler: sampler;
@group(0) @binding(5) var scenery: texture_2d<f32>;
@group(0) @binding(6) var clouds: texture_2d<f32>;
@group(0) @binding(7) var cloud_sampler: sampler;

struct Brick {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) edges: vec4f,
    @location(3) offset: vec3f,
    @location(4) scale: vec3f,
    @location(5) paint: vec3f,
    @location(6) material: f32,
}
struct Surface {
    // Keep opaque depths identical when the mesh inspection pass replays them.
    @invariant @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) normal: vec3f,
    @location(2) albedo: vec3f,
    @location(3) @interpolate(flat) material: vec4f, // roughness, F0, surface type, finish bits
    @location(4) rims: vec4f,
}
fn encode(c: vec3f) -> vec3f {
    // Surface formats vary between browser backends.
    if frame.foot.w == 0.0 { return c; }
    return select(12.92*c, 1.055*pow(max(c, vec3f(0.0)), vec3f(1.0/2.4))-0.055, c > vec3f(0.0031308));
}

fn brick_position(offset: vec3f) -> vec3f {
    if frame.brick_origin.y == 0.0 { return offset; }
    return page_position(offset);
}

@vertex fn shadow_vertex(v: Brick) -> @builtin(position) vec4f {
    return frame.light * vec4f(v.position * v.scale + brick_position(v.offset), 1.0);
}

// Box instances are the fast path for pavers, distant bricks and terrain.
// Measure all four rims in studs *after* scaling the shared unit cube.
fn box_rims(v: Brick) -> vec4f {
    let a = v.position * v.scale;
    let b = v.scale - a;
    let u = select(vec2f(a.x,b.x), vec2f(a.z,b.z), abs(v.normal.x) > 0.5);
    let w = select(vec2f(a.y,b.y), vec2f(a.z,b.z), abs(v.normal.y) > 0.5);
    return vec4f(u,w);
}

// Decode the instance once per vertex. Plastic with IOR 1.50 reflects
// 4% at normal incidence. Other IORs carry their own F0 in the fraction.
const PLASTIC = vec3f(0.25, 0.04, 0.0);
const COLUMN = 1.0;
const PLATE = 3.0;
const STACK = 8.0;
const TERRAIN_WALL = 1u << 20u;
const NO_SEA_TINT = 1u << 19u;
fn plastic(code: f32) -> vec3f {
    if code == PLATE { return vec3f(PLASTIC.xy, PLATE); }
    if code > 0.0 { return vec3f(0.44, PLASTIC.y, COLUMN); }
    if code <= -3.0 {
        let packed = -3.0 - code;
        return vec3f(floor(packed) * 0.01, fract(packed), 0.0);
    }
    if code < 0.0 { return vec3f(-1.0 - code, PLASTIC.y, 0.0); }
    return PLASTIC;
}

// These tables follow the V1 brick ID. Resolve the nonlinear properties per
// vertex, sharing the same instance and varying layout with ordinary plastic.
const ROUGHNESS = array<f32,16>(0.0,0.01,0.02,0.05,0.08,0.12,0.15,0.20,
                                0.25,0.30,0.35,0.40,0.50,0.65,0.80,1.0);
const IOR = array<f32,8>(1.00,1.33,1.49,1.50,1.52,1.59,1.65,2.33);

fn material(code: f32) -> vec4f {
    if code <= -128.0 {
        let bits = u32(-128.0 - code);
        let ior = IOR[(bits >> 4u) & 7u];
        let r = (ior - 1.0) / (ior + 1.0);
        let kind = select(0.0,PLATE,(bits & (1u << 17u)) != 0u);
        return vec4f(ROUGHNESS[bits & 15u], r*r, kind, f32(bits));
    }
    return plastic_material(code);
}

fn plastic_material(code: f32) -> vec4f {
    if code < STACK { return vec4f(plastic(code),0.0); }
    // The merged wall carries the same plastic as the cap and the number
    // of physical Quad layers left below it (see Scene::build).
    let layers = floor((code - STACK) / 128.0);
    let finish = plastic(STACK + layers * 128.0 - code);
    return vec4f(finish.xy, STACK + layers, 0.0);
}

// Door hardware and fixed minifigure colours occupy the unused gap between
// recessed and raised rims. Door panels and shirts retain the instance paint.
fn fixed_paint(v: Brick) -> bool {
    return v.edges.w < 0.0 && v.edges.w > -1.0 / 64.0;
}

fn brick_paint(v: Brick) -> vec3f {
    return select(v.paint, v.edges.xyz, fixed_paint(v));
}

// The compact camera cube marks the first rim gap and stores the opposite
// corner in yzw. Compare against the box centre so both triangles on a face
// pick the same winding. Inside the slab both faces point away, and the
// rasterizer culls the chosen face. Restore the ordinary box rim marker.
fn camera_face(brick_in: Brick, origin: vec3f) -> Brick {
    var v = brick_in;
    if v.edges.x < 0.0 && v.edges.x > -1.0 / 64.0 {
        if dot(frame.eye.xyz - (origin + 0.5*v.scale),v.normal) < 0.0 {
            v.position = v.edges.yzw;
            v.normal = -v.normal;
        }
        v.edges = vec4f(-1.0);
    }
    return v;
}

fn brick_surface(brick_in: Brick, offset: vec3f, finish: vec4f) -> Surface {
    let v = camera_face(brick_in,offset);
    let point = v.position * v.scale + offset;
    let rims = select(64.0 * v.edges, box_rims(v), all(v.edges == vec4f(-1.0)) || (u32(finish.w) & TERRAIN_WALL) != 0u);
    return Surface(frame.view_proj * vec4f(point, 1.0), point,
        normalize(v.normal / v.scale), brick_paint(v), finish,
        select(rims, vec4f(64.0), fixed_paint(v)));
}

// Separate entry points let the GPU omit the finish tables and blending
// calculations for ordinary opaque batches.
@vertex fn plastic_brick(v: Brick) -> Surface {
    return brick_surface(v,brick_position(v.offset),plastic_material(v.material));
}

fn brick_offset(v: Brick) -> vec3f {
    // Bit 18 selects wrapped coordinates on transparent pages.
    let bits = u32(max(0.0,-128.0-v.material));
    if frame.brick_origin.y != 0.0 || (bits & (1u << 18u)) != 0u {
        return page_position(v.offset);
    }
    return v.offset;
}

@vertex fn brick(v: Brick) -> Surface {
    return brick_surface(v,brick_offset(v),material(v.material));
}

// Signed distances are linear on each triangle. Their screen derivatives
// tell us how far a pixel spans and which way the surface curves at a rim.
const RADIUS = 0.045;
struct Finish {
    normal: vec3f,
    occlusion: f32,
}

fn rounded(v: Surface, face: vec3f, detail: f32) -> Finish {
    let dx = dpdx(v.point);
    let dy = dpdy(v.point);
    let sx = dpdx(v.rims);
    let sy = dpdy(v.rims);
    let recess = v.rims < vec4f(-0.5);
    var d = select(v.rims, -v.rims - 1.0, recess);
    let excavation = (u32(v.material.w) & TERRAIN_WALL) != 0u;
    let wall = excavation || (v.material.z >= STACK && abs(face.y) < 0.5);
    if excavation {
        // Sea level is a multiple of four Quads. Use world height so
        // partial cuts and negative elevations share the same joint grid.
        // The surface remainder consists of individual Quad plates.
        let cap = f32((u32(v.material.w) >> 21u) & 3u);
        let pitch = select(4.0, 1.0, v.rims.w * 3.0 < cap);
        let within = fract(v.point.y * 3.0 / pitch) * pitch / 3.0;
        d.z = min(d.z, within);
        d.w = min(d.w, pitch / 3.0 - within);
    } else if wall {
        // Measure up from the base so all thin courses sit above the Full bricks.
        // Fold the distances *after* taking derivatives so both sides of
        // every joint get the same bevel and glint as a real brick edge.
        let layers = v.material.z - STACK;
        let depth = max(0.0, v.rims.w) * 3.0;
        let rise = layers - depth;
        if rise > 0.0 {
            let pitch = select(1.0, 4.0, rise <= 4.0 * floor(layers / 4.0));
            let within = rise - pitch * floor(rise / pitch);
            d.z = within / 3.0;
            d.w = (pitch - within) / 3.0;
        } else {
            // The skirt closing a cliff to bedrock has no extra courses.
            d.w = -rise / 3.0;
        }
    }
    let plate = v.material.z == PLATE;
    let limit = select(0.20,0.65,plate);
    if (!plate && detail <= 0.0) || all(d > vec4f(RADIUS + 0.5*limit)) {
        return Finish(face, 1.0);
    }

    let span = abs(sx) + abs(sy);
    let half_pixel = 0.5 * min(span, vec4f(limit));
    let coverage = 1.0 - smoothstep(-half_pixel,vec4f(RADIUS)+half_pixel,d);
    let weight = detail * coverage * (1.0 - smoothstep(vec4f(0.045),vec4f(0.22),span));

    // Solve for the tangent-space gradient of the weighted distance. The
    // negative encoding of a recessed rim also reverses its lighting tilt.
    let x = cross(dy, face);
    let y = cross(face, dx);
    let area = dot(x, dx);
    // A pixel centered on a joint sees both opposing slopes. Blend
    // their normals across that pixel without losing the joint shadow.
    var slope = weight;
    if wall {
        slope *= min(vec4f(1.0), 2.0 * d / max(span, vec4f(0.00001)));
    }
    let tilt = (x*dot(sx,slope) + y*dot(sy,slope)) * sign(area)/max(abs(area),1e-12);
    let normal = normalize(face - 0.91 * tilt);
    // At medium range the bevel normal can no longer be resolved, but
    // the joint still shades a fraction of a pixel along each plate edge.
    var joint = weight;
    if plate {
        joint = coverage * min(vec4f(1.0), vec4f(0.10) / max(span,vec4f(0.001)));
    }
    let rim = max(max(joint.x,joint.y),max(joint.z,joint.w));
    return Finish(normal, 1.0 - 0.36*rim);
}

// Approximate the real tapered stud at medium range without extra triangles.
// The square narrows from 0.68 to 0.52 studs over a height of 0.22. Integrate
// the four sloping sides independently so an oblique view can still resolve
// the rows running into the distance. The grid repeats at chunk boundaries.
fn studded(finish: Finish, p: vec2f, px: vec2f, sunlight: vec3f, view: vec3f) -> Finish {
    let st = fract(p) - 0.5;
    let half_pixel = 0.5 * px;
    let visible = 1.0 - smoothstep(vec2f(0.15),vec2f(0.65),px);
    let base = 1.0 - smoothstep(vec2f(0.34)-half_pixel,vec2f(0.34)+half_pixel,abs(st));
    // Hide the rear wall behind the cap. Limit parallax to the clearance
    // around the base so grazing views cannot pull studs across joints.
    let top = abs(st + 0.16 * view.xz);
    let cap = 1.0 - smoothstep(vec2f(0.26)-half_pixel,vec2f(0.26)+half_pixel,top);
    let width = mix(vec2f(0.68),base,visible);
    let wall = sign(st) * max(base-cap,vec2f(0.0)) * width.yx * visible;
    let normal = normalize(finish.normal + 2.75 * vec3f(wall.x,0.0,wall.y));

    // Project the cap onto the deck. The medium plate's shadow caster
    // has a flat top regardless of the visible stud detail.
    let projected = abs(st + 0.22 * sunlight.xz / max(sunlight.y,0.07));
    let shade = 1.0 - smoothstep(vec2f(0.26)-half_pixel,vec2f(0.26)+half_pixel,projected);
    let deck = 1.0 - max(base.x*base.y,cap.x*cap.y);
    let shadowed = shade.x * shade.y * deck * min(visible.x,visible.y);
    return Finish(normal, finish.occlusion * (1.0-0.38*shadowed*frame.sun.w*frame.cycle.w));
}

// The same blend weights drive the horizon, ambient bounce and highlights.
fn palette(day: vec3f, twilight: vec3f, night: vec3f) -> vec3f {
    return day*frame.cycle.x + twilight*frame.cycle.y + night*frame.cycle.z;
}

fn ambient_tint() -> vec3f {
    return palette(vec3f(1.0), vec3f(0.68,0.46,0.54), vec3f(0.16,0.24,0.46));
}

fn sky_color(ray: vec3f) -> vec3f {
    let toward = max(dot(ray,frame.orbit.xyz),0.0);
    let sunset = mix(vec3f(0.54,0.29,0.40),vec3f(1.0,0.44,0.13),toward*toward);
    let horizon = palette(vec3f(0.61,0.79,0.86),sunset,vec3f(0.045,0.085,0.18));
    let zenith = palette(vec3f(0.082,0.333,0.79),vec3f(0.058,0.092,0.29),vec3f(0.003,0.008,0.035));
    return mix(horizon,zenith,smoothstep(-0.05,0.72,ray.y));
}

// Project both view and light rays onto one deck 240 studs above sea level.
// The 1024-stud tile divides the wrapped chunk origin exactly.
fn cloud_sample(p: vec3f, ray: vec3f) -> vec4f {
    let origin = p.xz + frame.brick_origin.xz % vec2f(1024.0);
    let hit = origin + ray.xz*((240.0-p.y)/max(0.05,ray.y));
    return textureSampleLevel(clouds,cloud_sampler,hit/1024.0,0.0);
}

fn cloud_light(p: vec3f, to_eye: vec3f) -> f32 {
    if frame.orbit.w == 0.0 || p.y >= 240.0 { return 1.0; }
    let distance = select(0.0,length(to_eye),frame.eye.w > 0.5);
    if distance >= 2007.0 { return 1.0; }
    let fade = 1.0-smoothstep(1606.0,2007.0,distance);
    return 1.0 - fade*frame.orbit.w*cloud_sample(p,frame.sun.xyz).r;
}

fn geometry_light(point: vec3f) -> f32 {
    if frame.sun.w == 0.0 || frame.cycle.w == 0.0 { return 1.0; }
    let light = (frame.light * vec4f(point,1.0)).xyz;
    let uv = light.xy * vec2f(0.5,-0.5) + 0.5;
    // The shadow map has one level. Avoid implicit derivatives when only
    // some water fragments need a shadow lookup.
    let lit = textureSampleCompareLevel(shadow,shadow_sampler,uv,light.z - 0.00015);
    return mix(lit,1.0,smoothstep(0.92,1.0,max(abs(light.x),abs(light.y))));
}

fn cloud_layer(point: vec3f, ray: vec3f, sky: vec3f) -> vec3f {
    if ray.y <= 0.05 || point.y >= 240.0 { return sky; }
    let cell = cloud_sample(point,ray);
    let n = 2.0*cell.ba - 1.0;
    let normal = vec3f(n.x,sqrt(max(0.0,1.0-dot(n,n))),n.y);
    let facing = max(0.0,dot(normal,frame.sun.xyz))*frame.cycle.w;
    let shade = palette(vec3f(0.42,0.55,0.72),vec3f(0.19,0.14,0.26),vec3f(0.018,0.031,0.083));
    let bright = palette(vec3f(1.0,0.98,0.93),vec3f(1.0,0.51,0.23),vec3f(0.12,0.17,0.29));
    let color = mix(shade,bright,0.08 + 0.54*facing + 0.36*cell.g);
    let opacity = (0.92-0.44*frame.cycle.z)*smoothstep(0.05,0.26,ray.y);
    return mix(sky,color,cell.r*opacity);
}

fn stars(ray: vec3f) -> f32 {
    if ray.y <= 0.0 || frame.cycle.z == 0.0 { return 0.0; }
    // A direction-only stereographic grid keeps stars still while walking.
    let p = ray.xz*(155.0/(1.0+ray.y));
    var h = fract(floor(p).xyx * vec3f(0.1031,0.1030,0.0973));
    h += dot(h,h.yzx + 33.33);
    let r = fract((h.xxy + h.yzz)*h.zyx);
    let d = length(fract(p)-0.25-0.5*r.xy);
    return frame.cycle.z*smoothstep(0.0,0.34,ray.y)*smoothstep(0.95,1.0,r.z)
           * (1.0-smoothstep(0.025,0.19,d));
}

fn disc(cosine: f32, tint: vec3f) -> vec3f {
    let edge = smoothstep(0.9988,0.9991,cosine);
    let glow = exp2(75.0*(cosine-1.0)) + 1.5*exp2(560.0*(cosine-1.0));
    return tint*(edge + 0.26*glow);
}

fn schlick(cosine: f32, f0: f32, grazing: f32) -> f32 {
    let x = 1.0 - cosine;
    let x2 = x * x;
    return mix(f0, grazing, x2 * x2 * x);
}

fn daylight(n: vec3f, sun: f32) -> vec3f {
    let ambient = mix(vec3f(0.29,0.255,0.24), vec3f(0.54,0.61,0.71), n.y*0.5+0.5);
    let beam = palette(vec3f(0.69,0.60,0.48),vec3f(0.92,0.37,0.16),vec3f(0.10,0.15,0.25));
    return ambient*ambient_tint() + beam*sun;
}

// Warm downlights have a finite reach and no separate shadow pass.
// The uniform list is empty in daylight outside tunnels.
fn road_light(p: vec3f, n: vec3f) -> vec3f {
    if frame.road_lights[0].w == 0.0 || p.y < 0.0 { return vec3f(0.0); }
    var power = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let lamp = frame.road_lights[i];
        if lamp.w == 0.0 { break; }
        let delta = lamp.xyz - p;
        let r2 = dot(delta,delta);
        let fade = max(0.0,1.0-r2/(24.0*24.0));
        let down = clamp(delta.y*0.25,0.0,1.0);
        let incidence = max(0.0,dot(n,delta));
        power += lamp.w * down * fade * fade * incidence * (30.0/(128.0+r2));
    }
    return vec3f(1.0,0.72,0.38) * min(power,1.35);
}

fn environment(ray: vec3f) -> vec3f {
    let ground = vec3f(0.12,0.085,0.06)*ambient_tint();
    return mix(ground,sky_color(ray),smoothstep(-0.40,0.18,ray.y));
}

// A 256-stud period and integer harmonics preserve phase as the chunk
// origin advances, even across the 16,384-stud GPU coordinate wrap.
fn water_phase(xz: vec2f) -> vec2f {
    return (xz + frame.brick_origin.xz % vec2f(256.0)) * (6.2831853/256.0);
}

const DEEP = vec3f(0.007,0.125,0.19);
// From overhead, let the continuous surface depth drive absorption.
// At swimming height, keep individual reef and bed depths visible.
fn overhead() -> f32 {
    return select(1.0,smoothstep(8.0,38.0,frame.eye.y),frame.eye.w > 0.5);
}

// Water animation is applied after capture. A stationary camera can reuse
// the opaque image without freezing the moving sunlight on the bed.
fn caustics(point: vec3f, path: f32) -> f32 {
    if point.y >= 0.0 || path >= 48.0 { return 1.0; }
    let to_eye = frame.eye.xyz - point;
    let projected = mix(frame.sun.xz/max(frame.sun.y,0.12),to_eye.xz/max(0.1,to_eye.y),overhead());
    let p = water_phase(point.xz - point.y*projected);
    let t = frame.viewport.z;
    let rays = sin(73.0*p.x + 13.0*t + sin(51.0*p.y - 17.0*t)) +
           cos(64.0*p.y - 20.0*t + sin(34.0*p.x + 12.0*t));
    let focus = 1.0-smoothstep(0.0,0.27,abs(rays));
    return 1.0 + 0.52*focus*frame.cycle.w*(1.0-0.9*frame.cycle.z)*(1.0-smoothstep(12.0,48.0,path));
}

fn attenuation(path: f32) -> vec3f {
    return exp(-mix(path,4.0,overhead())*vec3f(0.115,0.046,0.031));
}

fn immersion(color: vec3f, point: vec3f, to_eye: vec3f, captured: bool) -> vec3f {
    // Clip the line of sight against sea level. Submerged parts of the
    // player and the bed share the same light falloff from either side.
    let ends = vec2f(frame.eye.y, point.y);
    let below = max(-ends, vec2f(0.0));
    let path = length(to_eye)*(below.x+below.y)/max(0.0001,abs(ends.x)+abs(ends.y));
    var radiance = color;
    if !captured { radiance *= caustics(point,path); }
    return mix(DEEP*ambient_tint(), radiance, attenuation(path));
}

fn haze(color: vec3f, to_eye: vec3f, depth: f32, ignore_sea_tint: bool) -> vec3f {
    if frame.liquid.x == 2.0 {
        let y = frame.eye.y - to_eye.y;
        let outside = max(0.0,max(y-frame.liquid.y,frame.liquid.z-y));
        let path = length(to_eye)*(1.0-outside/max(abs(to_eye.y),0.0001));
        return mix(DEEP*ambient_tint(),color,attenuation(max(path,0.0)));
    }
    if !ignore_sea_tint && frame.liquid.x == 0.0 && frame.viewport.w > 0.0
        && (frame.eye.y < 0.0 || to_eye.y > frame.eye.y) {
        // Distant sheets are opaque. Preserve the static bed visible at
        // their edges just as the capture pass does, without a screen copy.
        return immersion(color, frame.eye.xyz-to_eye, to_eye, frame.viewport.w == 3.0);
    }
    if frame.eye.w == 0.0 { return color; }
    if frame.landscape.w == 0.0 {
        return mix(color,sky_color(-to_eye/max(length(to_eye),0.001)),smoothstep(56.0,128.0,depth));
    }
    // Sample the height-dependent air density along the horizontal path.
    // At 6 studs density is 1. Its excess above 0.18 halves every 80 studs.
    let path = length(to_eye.xz) - 32.0;
    if path <= 0.0 { return color; }
    let y = frame.eye.y - vec3f(0.0,0.5,1.0)*to_eye.y;
    let excess = exp2(min(vec3f(0.0),(6.0-y)/80.0));
    let density = 0.18 + (0.82/6.0)*dot(excess,vec3f(1.0,4.0,1.0));
    let distance = length(to_eye);
    let fade = smoothstep(0.70*frame.brick_origin.w,0.98*frame.landscape.w,distance);
    let visibility = (1.0-fade) * exp(-0.00085*path*density);
    return mix(sky_color(-to_eye/distance),color,visibility);
}

// GGX microfacets with height-correlated Smith visibility. The caller
// supplies the cosine-weighted, shadowed sunlight exactly once.
fn ggx(n: vec3f, view: vec3f, light: vec3f, nv: f32, roughness: f32, f0: f32) -> f32 {
    let nl = max(dot(n,light),0.0);
    let sum = light + view;
    let halfway = sum * inverseSqrt(max(1e-8,dot(sum,sum)));
    let nh = clamp(dot(n,halfway),0.0,1.0);
    let vh = clamp(dot(view,halfway),0.0,1.0);
    // Broaden the narrowest glints so a small bevel cannot flash white
    // as it moves between pixels. Preserve the order of the ID finishes.
    let alpha = roughness * roughness;
    let a2 = mix(0.012, 1.0, alpha * alpha);
    let d = 1.0 + (a2 - 1.0) * nh * nh;
    let distribution = a2 / (3.141593 * d * d);
    let smith_v = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let smith_l = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let visibility = 0.5 / max(smith_v + smith_l, 1e-6);
    return distribution * visibility * schlick(vh, f0, 1.0);
}

// Distant studs fade into a flat surface before they become subpixel.
fn courses(p: vec3f, normal: vec3f, px: f32) -> f32 {
    if normal.y > 0.9 {
        let st = fract(p.xz) - 0.5;
        let stud = 1.0 - smoothstep(0.29 - px*0.5, 0.29 + px*0.5, max(abs(st.x),abs(st.y)));
        let relief = clamp(dot(st,frame.sun.xz)*6.0*frame.cycle.w,-1.0,1.0);
        let edge = abs(fract(p.xz/8.0) - 0.5)*8.0;
        return (1.0 + (0.09-0.29*relief)*stud*(1.0-smoothstep(0.15,0.55,px))) *
               (1.0 - 0.14*smoothstep(3.92-px*0.4,4.0,max(edge.x,edge.y)));
    }
    return 1.0;
}

// The first 54 alpha codes describe level beds in Quads, down to 18 studs.
// Recovering their exact plane avoids visible steps in the moving light.
// The other codes store logarithmic camera distance. Code 255 excludes
// sky and dry sub-sea faces from the later water lighting pass.
const BED_CODES = 54.0;
const LOG_SCALE = (255.0-BED_CODES)/8.0;

fn opaque_color(color: vec3f, to_eye: vec3f, depth: f32, ignore_sea_tint: bool) -> vec4f {
    var alpha = 1.0;
    if frame.viewport.w == 2.0 {
        if !ignore_sea_tint || to_eye.y < frame.eye.y {
            alpha = min(1.0,(BED_CODES+LOG_SCALE*log2(1.0+length(to_eye)))/255.0);
        }
        if !ignore_sea_tint && frame.liquid.x == 0.0 && (frame.eye.y < 0.0 || to_eye.y > frame.eye.y) {
            let quads = (to_eye.y-frame.eye.y)*3.0;
            let bed = round(quads);
            if bed >= 1.0 && bed <= BED_CODES && abs(quads-bed) < 0.0005 && abs(to_eye.y) > 0.001 {
                alpha = (bed-1.0)/255.0;
            }
            return vec4f(encode(immersion(color,frame.eye.xyz-to_eye,to_eye,true)),alpha);
        }
    }
    return vec4f(encode(haze(color,to_eye,depth,ignore_sea_tint)),alpha);
}

// A conductor reflects its paint colour, with a white grazing reflection.
// Rough surfaces blur the sky into the hemispherical ambient light.
fn metal_color(paint: vec3f, reflected: vec3f, nv: f32, roughness: f32) -> vec3f {
    let light = mix(environment(reflected),daylight(vec3f(0.0),0.0),roughness * roughness);
    return light * mix(paint,vec3f(1.0),schlick(nv,0.0,1.0 - roughness));
}

fn emission(bits: u32) -> f32 {
    return f32((bits >> 8u) & 7u) * (2.0 / 7.0);
}

fn lit_surface(v: Surface, bits: u32) -> vec4f {
    let face = normalize(v.normal);
    let sunlight = frame.sun.xyz;
    let pixel = fwidth(v.point);
    let px = max(vec2f(0.001), pixel.xz);
    let to_eye = frame.eye.xyz - v.point;
    let walking = frame.eye.w > 0.5;
    let ortho = vec3f(frame.view_proj[0].z,frame.view_proj[1].z,frame.view_proj[2].z);
    let view = normalize(select(-ortho,to_eye,walking));
    // Explorer has a fixed, far-away orthographic eye. Pixel footprint
    // governs detail there, while walking also fades it from 36 to 84 studs.
    let detail = 1.0 - select(smoothstep(0.12,0.36,length(pixel)),
                              smoothstep(36.0,84.0,length(to_eye)),walking);
    var finish = rounded(v,face,detail);
    var roughness = v.material.x;
    var gloss = detail;
    if v.material.z == PLATE && face.y > 0.9 {
        if min(px.x,px.y) < 0.65 {
            finish = studded(finish,v.point.xz,px,sunlight,view);
        }
        // Broaden highlights as individual slopes disappear, approaching
        // the roughness of distant terrain before switching to columns.
        let blur = smoothstep(0.04,0.45,max(px.x,px.y));
        roughness = mix(roughness,0.44,blur);
        gloss = max(detail,1.0-blur);
    }
    let n = finish.normal;
    let visibility = geometry_light(v.point + face*0.09)*cloud_light(v.point,to_eye)*frame.cycle.w;
    let sun = max(dot(n,sunlight),0.0) * visibility;
    var color = v.albedo * (daylight(n,sun) + road_light(v.point,n));
    if v.material.z == COLUMN {
        color *= courses(v.point,face,max(px.x,px.y));
    }
    let metal = (bits & 128u) != 0u;
    let f0 = select(v.material.y,1.0,metal);
    let nv = clamp(dot(n,view),0.0,1.0);
    var fresnel = 0.0;
    if f0 > 0.0 {
        let reflected = reflect(-view,n);
        if metal {
            color = metal_color(v.albedo,reflected,nv,roughness);
        } else {
            // Trade diffuse colour for reflected light at grazing angles.
            fresnel = schlick(nv, f0, max(1.0 - roughness, f0));
            color = mix(color, environment(reflected), fresnel);
        }
        if sun > 0.0 && nv > 0.0 && gloss > 0.0 {
            let glint = 2.4 * sun * ggx(n,view,sunlight,nv,roughness,f0);
            let highlight = palette(vec3f(1.0,0.97,0.91),vec3f(1.0,0.68,0.40),vec3f(0.19,0.28,0.48));
            let tint = select(vec3f(1.0),v.albedo,metal);
            color = mix(color, tint * highlight, gloss * glint / (1.0 + glint));
        }
    }
    color *= finish.occlusion;
    if frame.liquid.x == 0.0 && (bits & NO_SEA_TINT) == 0u && frame.viewport.w > 0.0
        && v.point.y < 0.0 && (v.material.z == COLUMN || v.material.z >= STACK) {
        color = mix(color,0.92*v.albedo*ambient_tint(),0.65*overhead());
    }
    let gap = frame.foot.y - v.point.y;
    if gap > -0.12 && gap < 6.0 {
        let delta = v.point.xz - frame.foot.xz + sunlight.xz*(gap+0.6)/max(0.24,sunlight.y);
        let contact = 1.0 - smoothstep(0.5, 2.3+0.24*gap, length(delta*vec2f(0.9,1.15)));
        color *= 1.0 - 0.48*contact*visibility*frame.sun.w*(1.0-gap/6.0);
    }
    if bits != 0u {
        // Emission is independent of sun, contact shadows and the day cycle.
        color += v.albedo * emission(bits);
        let opacity = f32((bits >> 14u) & 7u) / 7.0;
        let transmission = f32((bits >> 11u) & 7u) / 7.0;
        if transmission > 0.0 || opacity < 1.0 {
            // Blend over the finished scene. Retain more tint at moulded
            // rims and scatter more light through rough, frosted surfaces.
            let scatter = 0.16 + 0.55 * roughness;
            let clear = (1.0 - scatter) * (1.0 - fresnel) * finish.occlusion;
            let alpha = opacity * (1.0 - transmission * clear);
            return vec4f(encode(haze(color,to_eye,1.0/v.clip.w,(bits & NO_SEA_TINT) != 0u)), alpha);
        }
    }
    return opaque_color(color,to_eye,1.0/v.clip.w,(bits & NO_SEA_TINT) != 0u);
}

@fragment fn shade_plastic(v: Surface) -> @location(0) vec4f {
    return lit_surface(v,0u);
}

@fragment fn shade(v: Surface) -> @location(0) vec4f {
    return lit_surface(v,u32(v.material.w));
}

struct Distant {
    @invariant @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) @interpolate(flat) normal: vec3f,
    @location(2) @interpolate(flat) paint: vec4f,
}

fn terrain_point(packed: vec4i) -> vec3f {
    return (vec3f(packed.xyz) + vec3f(0.0,20.0,0.0)) * vec3f(1.0,1.0/3.0,1.0) + 64.0 * frame.landscape.xyz;
}

@vertex fn terrain(@location(0) packed: vec4i, @location(1) normal: vec4f,
                   @location(2) paint: vec4f) -> Distant {
    let point = terrain_point(packed);
    return Distant(frame.view_proj * vec4f(point,1.0),point,normal.xyz,paint);
}

// Wrap before applying local vertex offsets so seams stay aligned even
// when a page ends exactly at the coordinate wrap.
fn page_position(position: vec3f) -> vec3f {
    let delta = position.xz - frame.brick_origin.xz;
    let offset = delta - 16384.0 * round(delta / 16384.0);
    return vec3f(offset.x,position.y,offset.y);
}

fn page_surface_vertex(brick_in: Brick) -> Distant {
    let origin = page_position(brick_in.offset);
    let v = camera_face(brick_in,origin);
    let point = v.position * v.scale + origin;
    return Distant(frame.view_proj * vec4f(point,1.0),point,v.normal / v.scale,vec4f(brick_paint(v),v.material));
}

@vertex fn page_brick(v: Brick) -> Distant {
    return page_surface_vertex(v);
}

fn linear_rgb(rgb: vec3f) -> vec3f {
    return select(rgb/12.92,pow((rgb+0.055)/1.055,vec3f(2.4)),rgb > vec3f(0.04045));
}

@vertex fn page_face(@location(0) packed: vec4i, @location(1) span: vec2u,
                     @location(2) paint: vec4f, @builtin(vertex_index) index: u32) -> Distant {
    return face_vertex(packed,span,paint,index);
}

fn face_vertex(packed: vec4i, span: vec2u, paint: vec4f, index: u32) -> Distant {
    // The two in-plane axes cyclically follow the normal axis. Reverse
    // winding on the negative side to retain ordinary back-face culling.
    let direction = packed.w & 7;
    let positive = (direction & 1) != 0;
    let axis = array<vec3f,3>(vec3f(1,0,0),vec3f(0,1,0),vec3f(0,0,1))[direction >> 1u];
    let corner = array<vec2f,6>(vec2f(0,0),vec2f(1,0),vec2f(1,1),
                                vec2f(1,1),vec2f(0,1),vec2f(0,0))[index];
    let uv = select(corner.yx,corner,positive) * vec2f(span);
    let point = (page_position(vec3f(packed.xyz)) + axis.zxy * uv.x + axis.yzx * uv.y)
                * vec3f(1.0,1.0/3.0,1.0);
    let normal = select(-axis,axis,positive);
    let material = u32(round(paint.a*255.0));
    let tint = array<f32,5>(1.0,1.0,0.86,1.16,1.35)[material];
    let color = vec4f(linear_rgb(paint.rgb)*tint,select(0.0,COLUMN,material != 0u));
    return Distant(frame.view_proj * vec4f(point,1.0),point,normal,color);
}

// Both distant layers share diffuse light and broad sky reflections without
// sampling the local shadow map or resolving highlights on individual studs.
fn distant_color(v: Distant, albedo: vec3f, ignore_sea_tint: bool) -> vec4f {
    let n = normalize(v.normal);
    let to_eye = frame.eye.xyz - v.point;
    let sun = max(dot(n,frame.sun.xyz),0.0)*cloud_light(v.point,to_eye)*frame.cycle.w;
    let view = normalize(to_eye);
    let nv = clamp(dot(n,view),0.0,1.0);
    let reflected = reflect(-view,n);
    var color = mix(albedo * daylight(n,sun),environment(reflected),schlick(nv,0.04,0.56));
    var dry = ignore_sea_tint;
    if v.paint.a <= -128.0 {
        let finish = material(v.paint.a);
        let bits = u32(finish.w);
        dry = dry || (bits & NO_SEA_TINT) != 0u;
        if (bits & 128u) != 0u {
            color = metal_color(albedo,reflected,nv,finish.x);
        }
        color += albedo * emission(bits);
    }
    return opaque_color(color,to_eye,1.0/v.clip.w,dry);
}

@fragment fn page_surface(v: Distant) -> @location(0) vec4f {
    let px = fwidth(v.point.xz);
    var paint = v.paint.rgb;
    if v.paint.a == COLUMN {
        paint *= courses(v.point,normalize(v.normal),max(0.001,max(px.x,px.y)));
    }
    return distant_color(v,paint,false);
}

@fragment fn landscape(v: Distant) -> @location(0) vec4f {
    let linear = linear_rgb(v.paint.rgb);
    let code = u32(round(v.paint.a*255.0));
    if code >= 3u && code <= 9u {
        let glow = emission((code-2u) << 8u);
        return opaque_color(linear * (0.45 + glow),frame.eye.xyz-v.point,1.0/v.clip.w,false);
    }
    let water = array<f32,4>(0.86,1.16,1.35,1.0)[min(3u,code)];
    return distant_color(v,linear * water,code == 254u);
}

struct Water {
    @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) albedo: vec3f,
    @location(2) edges: vec4f,
    @location(3) @interpolate(flat) kind_depth: vec2f,
    @location(4) @interpolate(flat) bed: vec4f,
    @location(5) plot_uv: vec2f,
}

// Shared corner depths remove hard color seams without flattening the
// physical steps. Evaluate both axes here to avoid a diagonal per triangle.
fn water_depth(v: Water) -> f32 {
    let rows = mix(v.bed.xz,v.bed.yw,vec2f(v.plot_uv.x));
    return mix(rows.x,rows.y,v.plot_uv.y);
}

@vertex fn water_vertex(v: Brick) -> Water {
    return sheet_vertex(v);
}

fn sheet_vertex(v: Brick) -> Water {
    // The cube's first face spans [0,1]² in XY. Only these six vertices
    // are drawn, with backface culling disabled for underwater viewing.
    let uv = v.position.xy;
    let mask = u32(v.material) >> 3u;
    let kind = f32(u32(v.material) & 7u);
    var local = vec3f(uv.x,1.0,uv.y);
    let border = vec4f(uv.x,1.0-uv.x,uv.y,1.0-uv.y) * v.scale.xxzz;
    let land = (vec4u(mask) & vec4u(1,2,4,8)) != vec4u(0);
    var edges = select(vec4f(1024.0),border,land);
    if kind == 7.0 {
        local = select(vec3f(uv,0.5),vec3f(0.5,uv.y,uv.x),v.scale.x < v.scale.z);
        edges = vec4f(uv,1.0-uv)*vec2f(max(v.scale.x,v.scale.z),v.scale.y).xyxy;
    }
    let offset = brick_position(v.offset);
    var point = offset + v.scale * local;
    var bed = vec4f(v.scale.y);
    var plot_uv = uv;
    if kind != 7.0 && v.offset.y <= -64.0 {
        // A sea-level sheet has no vertical offset to upload. That slot
        // holds four six-bit Quad depths. Small shore tiles share the
        // same coordinate frame as the rest of their eight-stud plot.
        let packed = u32(-v.offset.y-64.0);
        bed = vec4f((vec4u(packed) >> vec4u(0,6,12,18)) & vec4u(63)) / 3.0;
        plot_uv = point.xz/8.0 - floor(offset.xz/8.0);
        point.y = 0.0;
    }
    return Water(frame.view_proj * vec4f(point,1.0),point,v.paint,edges,vec2f(kind,v.scale.y),bed,plot_uv);
}

// Restore the background and discard the packed distances. Underwater,
// sunlight on the visible bed still moves between opaque draws.
@vertex fn copy_vertex(@builtin(vertex_index) i: u32) -> Sky {
    let xy = vec2f(f32((i << 1u) & 2u),f32(i & 2u))*2.0-1.0;
    let point = frame.inverse * vec4f(xy,0.5,1.0);
    return Sky(vec4f(xy,0.0,1.0),point.xyz/point.w - frame.eye.xyz);
}
@fragment fn copy_surface(v: Sky) -> @location(0) vec4f {
    let sample = textureLoad(scenery,vec2i(v.clip.xy),0);
    // Include the narrow strip where the near clip plane cuts away the sheet.
    if frame.liquid.x == 0.0 && frame.eye.y < 0.2 && sample.a < 1.0 {
        let ray = normalize(v.ray);
        let dist = scene_distance(sample,ray.y);
        return vec4f(encode(lit_scenery(sample,ray,dist)),1.0);
    }
    return vec4f(sample.rgb,1.0);
}

fn scene_color(sampled: vec4f) -> vec3f {
    if frame.foot.w == 0.0 { return sampled.rgb; }
    return linear_rgb(sampled.rgb);
}

// Mirror rays pass zero to skip submerged planes.
fn scene_distance(sampled: vec4f, ray_y: f32) -> f32 {
    let code = round(sampled.a*255.0);
    if code < BED_CODES {
        if ray_y == 0.0 { return 255.0; }
        return (-(code+1.0)/3.0-frame.eye.y)/ray_y;
    }
    return exp2((code-BED_CODES)/LOG_SCALE)-1.0;
}

fn lit_scenery(sampled: vec4f, ray: vec3f, dist: f32) -> vec3f {
    let color = scene_color(sampled);
    let point = frame.eye.xyz + ray*dist;
    if frame.liquid.x != 0.0 || point.y >= 0.0 || sampled.a >= 1.0 { return color; }
    let path = dist * (-point.y / (max(0.0,frame.eye.y)-point.y));
    let gain = caustics(point,path)-1.0;
    if gain <= 0.0 { return color; }
    // Focus only the brick's contribution to the captured colour.
    let scatter = DEEP*ambient_tint()*(1.0-attenuation(path));
    return color + gain*max(vec3f(0.0),color-scatter);
}

fn project(clip: vec4f) -> vec2f {
    return clip.xy * vec2f(0.5,-0.5) / clip.w + 0.5;
}

// Trace a short mirror ray through the visible opaque scene. Increasing
// strides cover banks and buildings cheaply. Reject submerged objects,
// foreground silhouettes and empty sky, fading to the sky at screen edges.
fn mirror_ray(origin: vec4f, to_eye: vec3f, ray: vec3f, sky: vec3f) -> vec3f {
    let step = frame.view_proj * vec4f(ray,0.0);
    let start = length(to_eye);
    let size = vec2f(textureDimensions(scenery));
    var previous = 0.0;
    for (var i = 0; i < 6; i++) {
        let travel = array<f32,6>(0.52,3.0,6.5,13.0,24.0,42.0)[i];
        let clip = origin + travel*step;
        if clip.w <= 0.0 { break; }
        let uv = project(clip);
        let edge = min(uv,1.0-uv);
        if min(edge.x,edge.y) <= 0.0 { break; }
        let hit = textureLoad(scenery,vec2i(uv*size),0);
        let dist = scene_distance(hit,0.0);
        let delta = ray*travel - to_eye;
        let expected = length(delta);
        let error = expected-dist;
        // Cover the whole stride plus a little slack for 8-bit depth.
        if dist > start && dist < 255.0 && error > -0.015*expected && error < 1.0+travel-previous {
            // Find the point on the ray at the sampled camera distance,
            // then look up its colour again to avoid bands between steps.
            let along = dot(ray,to_eye);
            let refined = along + sqrt(max(0.0,along*along + dist*dist - start*start));
            let refined_clip = origin + refined*step;
            if refined_clip.w <= 0.0 { break; }
            let refined_uv = project(refined_clip);
            if any(refined_uv < vec2f(0.0)) || any(refined_uv >= vec2f(1.0)) { break; }
            let sample = textureLoad(scenery,vec2i(refined_uv*size),0);
            let range = scene_distance(sample,0.0);
            let height = frame.eye.y + (ray.y*refined-to_eye.y)*(range/dist);
            if height > 0.0 && abs(range-dist) < 1.0+0.12*dist {
                let fade = smoothstep(0.0,0.07,min(edge.x,edge.y)) * (1.0-smoothstep(30.0,54.0,refined));
                return mix(sky,scene_color(sample),fade);
            }
        }
        previous = travel;
    }
    return sky;
}

// From below, the water path ends at the surface, even for a sky sample.
fn transmission(clip: vec4f, slope: vec2f, view: vec3f, dist: f32) -> vec3f {
    let pixel = vec2i(clip.xy);
    let straight = textureLoad(scenery,pixel,0);
    let range = scene_distance(straight,-view.y);
    let behind = range-dist;
    let path = select(dist,behind,view.y >= 0.0);
    if behind > 0.0 && path < 56.0 {
        // Include the change in perspective W so a level camera also sees
        // vertical movement away from the horizon.
        let bend = frame.view_proj[0].xyw*slope.x + frame.view_proj[2].xyw*slope.y;
        let strength = mix(0.55,0.25,abs(view.y)) * min(0.34,min(behind,7.0)*clip.w);
        let size = vec2f(textureDimensions(scenery));
        let offset = bend.xy*vec2f(-0.5,0.5)*size + (clip.xy-0.5*size)*bend.z;
        let pos = clip.xy + offset*strength*(1.0-smoothstep(48.0,56.0,path));
        let shifted = vec2i(pos);
        if any(shifted != pixel) && all(pos >= vec2f(0.0)) && all(pos < size) {
            let sample = textureLoad(scenery,shifted,0);
            let ndc = ((vec2f(shifted)+0.5)/size-0.5)*vec2f(2.0,-2.0);
            let point = frame.inverse*vec4f(ndc,0.5,1.0);
            let ray = normalize(point.xyz-point.w*frame.eye.xyz);
            let depth = scene_distance(sample,ray.y);
            // Test the shifted ray against the water plane. Allow half a
            // log-depth bin of error before accepting a foreground edge.
            let nearest = select(depth, depth-0.014*(depth+1.0), sample.a*255.0 >= BED_CODES-0.5);
            if (dist*view.y + nearest*ray.y)*view.y < 0.0 {
                return lit_scenery(sample,ray,depth);
            }
        }
    }
    return lit_scenery(straight,-view,range);
}

struct Waves {
    slope: vec2f,
    foam: f32,
}

// Each wave train stops once its contribution has faded to zero.
fn waves(v: Water, pixel: f32, above: bool) -> Waves {
    if pixel >= 5.0 { return Waves(vec2f(0.0),0.0); }
    let p = water_phase(v.point.xz);
    let t = frame.viewport.z;
    let swell = sin(vec2f(12.0*p.x+7.0*p.y, 9.0*p.y-5.0*p.x)-vec2f(23.0,17.0)*t);
    var slope = 0.064*swell;
    var foam = 0.0;
    if pixel < 1.0 {
        let ripple = sin(vec2f(43.0*p.y+29.0*p.x, 62.0*p.x-33.0*p.y)+swell+vec2f(39.0,-54.0)*t);
        let detail = 1.0-smoothstep(0.12,1.0,pixel);
        slope += 0.052*detail*ripple;
        var fine = 0.0;
        var chop = vec2f(0.0);
        if pixel < 0.55 {
            // Warp the capillary ripples with both larger wave trains.
            chop = sin(vec2f(326.0*p.x+48.0*p.y, 61.0*p.x-358.0*p.y)
                     + 2.7*ripple + 3.0*swell.yx + vec2f(-76.0,94.0)*t);
            fine = 1.0-smoothstep(0.085,0.55,pixel);
            let cross_wave = sin(212.0*p.x+246.0*p.y + 4.0*ripple.x - 103.0*t);
            slope += fine*(0.050*chop+0.032*cross_wave);
        }
        // The wash reaches at most 0.725 studs, plus a 0.39-stud fringe.
        let nearest = min(min(v.edges.x,v.edges.y),min(v.edges.z,v.edges.w));
        if above && nearest < 1.125 {
            let wash = nearest - (0.32+0.18*swell.x+0.15*ripple.y+0.075*fine*chop.x);
            let bubbles = smoothstep(-0.74,0.64,ripple.x+0.62*swell.y+0.48*fine*chop.y);
            foam = (1.0-smoothstep(0.01,0.39,abs(wash))) * (0.09+0.63*bubbles)*detail;
        }
    }
    slope = slope * select(0.65,1.0,v.kind_depth.x == 4.0) * (1.0-smoothstep(1.0,5.0,pixel));
    return Waves(slope,foam);
}

fn underside(view: vec3f, n: vec3f) -> vec4f {
    // Total internal reflection beyond the cone of light from above.
    let mirror = 1.0-smoothstep(0.61,0.71,-dot(n,view));
    let color = mix(vec3f(0.12,0.65,0.74),DEEP,mirror)*ambient_tint();
    return vec4f(color,mix(0.23,0.97,mirror));
}

fn sunlit_water(v: Water, to_eye: vec3f, view: vec3f, n: vec3f, wave: Waves, sun: f32, white: vec3f) -> vec4f {
    let slope = wave.slope;
    let reflected = reflect(-view,n);
    let glint = pow(max(0.0,dot(reflected,frame.sun.xyz)),180.0)*sun;
    let depth = smoothstep(0.0,12.0,water_depth(v));
    let tint = mix(vec3f(0.012,0.62,0.56),v.albedo*0.68,depth)*ambient_tint()*(0.55+0.45*sun);
    let facing = clamp(dot(n,view),0.0,1.0);
    let fresnel = schlick(facing,0.055,0.77) + 0.12*(1.0-facing);
    var reflection = cloud_layer(v.point,reflected,sky_color(reflected));
    if frame.viewport.w == 2.0 && view.y > 0.0 && view.y < 0.88 {
        let mirror = reflect(-view,normalize(vec3f(slope.x*0.45,1.0,slope.y*0.45)));
        if mirror.y > 0.0 {
            let origin = frame.view_proj * vec4f(v.point,1.0);
            reflection = mirror_ray(origin,to_eye,mirror,reflection);
        }
    }
    // Keep the reflection independent of the transparency of the bed.
    let density = mix(0.31+0.33*depth,0.67+0.25*depth,overhead());
    let coverage = mix(density,1.0,fresnel);
    let highlight = max(wave.foam,glint);
    let opacity = mix(coverage,1.0,highlight);
    let color = mix(mix(tint,reflection,fresnel/coverage),white,highlight/opacity);
    return vec4f(color,opacity);
}

// Keep one composition path for all sheets. A waterfall blends directly
// over the scene instead of sampling a displaced image of it.
fn compose_water(v: Water, to_eye: vec3f, view: vec3f, slope: vec2f, surface: vec4f, falling: bool) -> vec4f {
    var color = haze(surface.rgb,to_eye,1.0/v.clip.w,false);
    var opacity = surface.a;
    if !falling && frame.viewport.w == 2.0 && opacity < 1.0 {
        let bed = transmission(v.clip,slope,view,length(to_eye));
        color = mix(bed,color,opacity);
        opacity = 1.0;
    }
    return vec4f(encode(color),opacity);
}

// When every visible sheet is at sea level, a submerged walking camera
// needs no cloud, shadow or reflection resources in the surface pass.
@fragment fn water_underside(v: Water) -> @location(0) vec4f {
    let to_eye = frame.eye.xyz - v.point;
    let view = normalize(to_eye);
    let slope = waves(v,length(fwidth(v.point)),false).slope;
    let n = normalize(vec3f(slope.x,1.0,slope.y));
    return compose_water(v,to_eye,view,slope,underside(view,n),false);
}

@fragment fn water_surface(v: Water) -> @location(0) vec4f {
    let to_eye = frame.eye.xyz - v.point;
    let ortho = vec3f(frame.view_proj[0].z,frame.view_proj[1].z,frame.view_proj[2].z);
    let view = normalize(select(-ortho,to_eye,frame.eye.w > 0.5));
    let pixel = length(fwidth(v.point));
    let falling = v.kind_depth.x == 7.0;
    let above = view.y >= 0.0;
    let far = select(0.0,smoothstep(70.0,116.0,length(to_eye.xz)),above && frame.eye.w > 0.5);
    var sky_light = 0.0;
    var sun = 0.0;
    var white = vec3f(0.0);
    if falling || above {
        sky_light = cloud_light(v.point,to_eye)*frame.cycle.w;
        if falling || far < 1.0 {
            sun = geometry_light(v.point)*sky_light;
            white = vec3f(0.85,0.97,1.0)*ambient_tint()*(0.57+0.43*sun);
        }
    }

    var slope = vec2f(0.0);
    var surface = vec4f(0.0);
    if falling {
        // Falling streaks, with a denser white boil at the foot.
        let t = frame.viewport.z;
        let u = v.edges.x;
        let y = v.edges.y;
        let ripple = sin(2.9*y + 318.0*t + sin(9.0*u + 19.0*t));
        let jets = 0.5 + 0.5*sin(14.0*u + ripple + 0.6*sin(5.0*u - t*23.0));
        let foam = 1.0-smoothstep(0.1,1.3,y+0.28*ripple);
        let fall = mix(v.albedo*ambient_tint(),white,0.23 + 0.7*max(jets,foam));
        surface = vec4f(fall,0.64+0.32*max(jets,foam));
    } else {
        if far < 1.0 {
            let wave = waves(v,pixel,above);
            slope = wave.slope;
            let n = normalize(vec3f(slope.x,1.0,slope.y));
            if above {
                surface = sunlit_water(v,to_eye,view,n,wave,sun,white);
            } else {
                surface = underside(view,n);
            }
        }
        if far > 0.0 {
            // Match the opaque distant brick layer before its nearest boundary.
            let gloss = schlick(view.y,0.04,0.56);
            let base = v.albedo * daylight(vec3f(0,1,0),frame.sun.y*sky_light);
            let distant = mix(base,environment(vec3f(-view.x,view.y,-view.z)),gloss);
            surface = mix(surface,vec4f(distant,1.0),far);
        }
    }
    return compose_water(v,to_eye,view,slope,surface,falling);
}

struct Sky {
    @builtin(position) clip: vec4f,
    @location(0) ray: vec3f,
}
@vertex fn sky(@builtin(vertex_index) index: u32) -> Sky {
    let xy = vec2f(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    let point = frame.inverse * vec4f(xy,0.5,1.0);
    return Sky(vec4f(xy,1.0,1.0),point.xyz/point.w - frame.eye.xyz);
}
@fragment fn atmosphere(v: Sky) -> @location(0) vec4f {
    let ray = normalize(v.ray);
    let alignment = dot(ray,frame.orbit.xyz);
    var color = sky_color(ray) + vec3f(stars(ray));
    let sun = mix(vec3f(1.0,0.91,0.65),vec3f(1.0,0.58,0.18),frame.cycle.y);
    color += disc(alignment,sun) * smoothstep(-0.065,0.0,frame.orbit.y);
    color += disc(-alignment,vec3f(0.57,0.72,0.96)) * smoothstep(0.0,0.10,-frame.orbit.y);
    color = cloud_layer(frame.eye.xyz,ray,min(color,vec3f(1.0)));
    if frame.liquid.x == 2.0 || (frame.liquid.x == 0.0 && frame.viewport.w > 0.0 && frame.eye.y < 0.0) {
        // The distant surface has no geometry underneath it. Fill any
        // horizon gap with the same deep colour as the submerged landscape.
        color = mix(DEEP*ambient_tint(),color,smoothstep(0.0,0.64,ray.y));
    }
    return vec4f(encode(color),1.0);
}

// One quad per sprite, all materials in the same alpha-blended draw.
// Shape indices follow particleShape in client/particles.mjs.
struct Sprite {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) tint: vec4f,
    @location(2) @interpolate(flat) shape: u32,
}

@vertex fn particle_vertex(@location(0) origin: vec4f, @location(1) paint: vec4f,
        @location(2) motion: vec4f, @location(3) style: vec4f, @location(4) flags: vec4f,
        @builtin(vertex_index) index: u32) -> Sprite {
    let uv = array<vec2f,6>(vec2f(-1,-1),vec2f(-1,1),vec2f(1,-1),
                            vec2f(1,-1),vec2f(-1,1),vec2f(1,1))[index];
    let shape = u32(flags.x);
    let age = flags.z;
    let seed = origin.w;
    let angle = seed*6.2831853;
    let birth = style.z*sqrt(fract(seed*19.73))*vec2f(cos(angle),sin(angle));
    let curl = seed*32.0 + age*6.2831853;
    let drift = birth + style.w*vec2f(sin(curl),cos(curl*0.73))*smoothstep(0.,0.35,age);
    let center = origin.xyz + motion.xyz*(age*motion.w) + vec3f(drift.x,0.,drift.y);
    let radius = style.x*mix(1.,style.y,age);
    let right = normalize(vec3f(frame.view_proj[0].x,frame.view_proj[1].x,frame.view_proj[2].x));
    let up = normalize(vec3f(frame.view_proj[0].y,frame.view_proj[1].y,frame.view_proj[2].y));
    var offset = uv;
    if shape == 3u {
        // Align streaks to the projected travel direction, including crosswind.
        let axis = vec2f(dot(right,motion.xyz), dot(up,motion.xyz));
        let dir = select(vec2f(0.,1.),axis/max(length(axis),0.0001),length(axis)>0.0001);
        offset = dir*uv.y + vec2f(dir.y,-dir.x)*uv.x*0.18;
    } else if shape == 2u || shape == 4u {
        let spin = angle + age*select(2.,5.,shape == 4u);
        if shape == 4u { offset.x *= 0.6+0.4*sin(curl*1.7); }
        offset = mat2x2f(cos(spin),sin(spin),-sin(spin),cos(spin))*offset;
    }
    let point = center + radius*(offset.x*right + offset.y*up);
    let fade = smoothstep(0.,0.10,age)*(1.-smoothstep(select(0.78,0.28,shape==1u),1.,age));
    let light = mix(0.36 + 0.64*frame.cycle.x,1.,flags.y);
    let tint = vec4f(linear_rgb(paint.rgb)*light,paint.a*fade);
    return Sprite(frame.view_proj*vec4f(point,1.),uv,tint,shape);
}

@fragment fn particle_color(v:Sprite) -> @location(0) vec4f {
    let p = v.uv;
    let d = dot(p,p);
    var a = 1.-smoothstep(0.58,0.98,d);
    var rgb = v.tint.rgb;
    switch v.shape {
        case 1u: { // Soft, uneven vapor.
            let edge = d + 0.08*sin(p.x*7.)*sin(p.y*8.);
            a = 1.-smoothstep(0.04,0.95,edge);
        }
        case 2u: { // Three intersecting axes form a six-pointed flake.
            let q = abs(p);
            let spoke = min(q.x,abs(dot(q,vec2f(0.5,-0.8660254))));
            a *= 1.-smoothstep(0.08,0.28,spoke);
        }
        case 3u: { a = (1.-p.x*p.x)*(1.-p.y*p.y); }
        case 4u: {
            let rib = abs(p.x+0.1*(1.-p.y*p.y));
            a = 1.-smoothstep(0.85,1.,p.y*p.y+1.6*rib);
            rgb *= 0.75+0.25*smoothstep(0.,0.10,rib);
        }
        case 5u: { a = 0.8*exp(-22.*d)+0.4*exp(-4.*d); }
        case 6u: { a *= smoothstep(0.28,0.54,d); }
        default: {}
    }
    return vec4f(encode(rgb),v.tint.a*min(a,1.));
}

struct Label {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) opacity: f32,
}
@vertex fn label(@location(0) point: vec3f, @location(1) size: vec2f,
                 @builtin(vertex_index) index: u32) -> Label {
    let uv = array<vec2f,6>(vec2f(0,0),vec2f(0,1),vec2f(1,0),
                            vec2f(1,0),vec2f(0,1),vec2f(1,1))[index];
    var clip = frame.view_proj * vec4f(point,1.0);
    let delta = (vec2f(uv.x,-uv.y)+vec2f(-0.5,1.0))*size*2.0/frame.viewport.xy;
    clip = vec4f(clip.xy + delta*clip.w,clip.zw);
    let opacity = 1.0-smoothstep(60.0,90.0,distance(point,frame.eye.xyz));
    return Label(clip,uv,opacity);
}
@fragment fn lettering(v: Label) -> @location(0) vec4f {
    let texel = textureSample(badge,badge_sampler,v.uv);
    return vec4f(encode(texel.rgb),v.opacity*texel.a);
}

// The neutral type-42 mesh and the pose atlas are shared across players.
@group(1) @binding(0) var poses: texture_2d<f32>;
struct Figure {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) transform: vec4f,
    @location(4) jacket: vec3f,
    @location(5) sleeve: vec3f,
    @location(6) rows: vec4f,
    @location(7) weights: vec4f,
    @location(8) fifth: vec2f,
    @location(9) yaw_influence: f32,
    @location(10) hip_turn: f32,
    @location(11) lean: vec2f,
}

@vertex fn figure(v: Figure, @builtin(vertex_index) index: u32) -> Surface {
    return figure_vertex(v,index);
}

fn figure_vertex(v: Figure, index: u32) -> Surface {
    let width = textureDimensions(poses).x;
    let uv = vec2i(i32((2u*index)%width),i32((2u*index)/width));
    var p = v.position;
    var n = v.normal;
    let rows = array<f32,5>(v.rows.x,v.rows.y,v.rows.z,v.rows.w,v.fifth.x);
    let weights = array<f32,5>(v.weights.x,v.weights.y,v.weights.z,v.weights.w,v.fifth.y);
    for (var i = 0u; i < 5u; i++) {
        if weights[i] == 0.0 { break; }
        let coord = uv + vec2i(0,i32(rows[i]));
        let position = textureLoad(poses,coord,0).xyz;
        let normal = textureLoad(poses,coord+vec2i(1,0),0).xyz;
        p += weights[i]*(position-v.position);
        n += weights[i]*(normal-v.normal);
    }
    // Lean forward from the belt without tipping the planted boots. Use
    // the same precomputed rotation for the jacket, arms, head and hair.
    if v.yaw_influence < 1.0 && v.lean.x != 0.0 {
        let pitch = mat2x2f(v.lean.y,v.lean.x,-v.lean.x,v.lean.y);
        let belt = vec2f(2.0,0.0);
        p = vec3f(p.x, belt + pitch * (p.yz - belt));
        n = vec3f(n.x, pitch * n.yz);
    }
    // Turn the morphed parts about the vertical axis through the boot midpoint.
    let yaw = v.transform.w + v.hip_turn * v.yaw_influence;
    let s = sin(yaw);
    let c = cos(yaw);
    let turn = mat3x3f(vec3f(c,0,-s),vec3f(0,1,0),vec3f(s,0,c));
    let point = v.transform.xyz + turn*p;
    var dye = v.color;
    if dye.r < 0.0 { dye = select(v.jacket,v.sleeve,dye.r < -1.5); }
    return Surface(frame.view_proj * vec4f(point,1.),point,normalize(turn*n),dye,vec4f(PLASTIC,0.),vec4f(64.));
}
