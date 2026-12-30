// Camera, instances and shadow map are all relative to the central chunk.
struct Frame {
    view_proj: mat4x4f,
    light: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,     // w switches on the walking sky and fog
    foot: vec4f,    // w selects explicit sRGB encoding
    viewport: vec4f,
    landscape: vec4f, // xyz are chunk offsets, w is fog reach (zero until ready)
    brick_origin: vec4f, // xyz are wrapped studs, w is the brick radius
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var badge: texture_2d<f32>;
@group(0) @binding(4) var badge_sampler: sampler;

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
    @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) normal: vec3f,
    @location(2) albedo: vec3f,
    @location(3) @interpolate(flat) material: vec3f, // roughness, F0, surface type
    @location(4) rims: vec4f,
}
const HORIZON = vec3f(0.61, 0.79, 0.86);
const SUN = vec3f(-185.0,325.0,145.0);
fn encode(c: vec3f) -> vec3f {
    // Surface formats vary between browser backends.
    if frame.foot.w == 0.0 { return c; }
    return select(12.92*c, 1.055*pow(max(c, vec3f(0.0)), vec3f(1.0/2.4))-0.055, c > vec3f(0.0031308));
}

@vertex fn shadow_vertex(v: Brick) -> @builtin(position) vec4f {
    return frame.light * vec4f(v.position * v.scale + v.offset, 1.0);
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
fn material(code: f32) -> vec3f {
    if code == PLATE { return vec3f(PLASTIC.xy, PLATE); }
    if code > 0.0 { return vec3f(0.44, PLASTIC.y, COLUMN); }
    if code <= -3.0 {
        let packed = -3.0 - code;
        return vec3f(floor(packed) * 0.01, fract(packed), 0.0);
    }
    if code < 0.0 { return vec3f(-1.0 - code, PLASTIC.y, 0.0); }
    return PLASTIC;
}

@vertex fn brick(v: Brick) -> Surface {
    let point = v.position * v.scale + v.offset;
    let rims = select(64.0 * v.edges, box_rims(v), all(v.edges == vec4f(-1.0)));
    return Surface(frame.view_proj * vec4f(point, 1.0), point,
        normalize(v.normal / v.scale), v.paint, material(v.material), rims);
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
    let d = select(v.rims, -v.rims - 1.0, recess);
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
    let tilt = (x*dot(sx,weight) + y*dot(sy,weight)) * sign(area)/max(abs(area),1e-12);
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

    // Project the cap onto the deck. Real mesh studs cast these shadows
    // in the close view, but the medium plate is a box in the shadow map.
    let projected = abs(st + 0.22 * sunlight.xz / sunlight.y);
    let shade = 1.0 - smoothstep(vec2f(0.26)-half_pixel,vec2f(0.26)+half_pixel,projected);
    let deck = 1.0 - max(base.x*base.y,cap.x*cap.y);
    let shadowed = shade.x * shade.y * deck * min(visible.x,visible.y);
    return Finish(normal, finish.occlusion * (1.0-0.38*shadowed));
}

fn sky_color(elevation: f32) -> vec3f {
    return mix(HORIZON,vec3f(0.082,0.333,0.79),smoothstep(-0.05,0.72,elevation));
}

fn schlick(cosine: f32, f0: f32, grazing: f32) -> f32 {
    let x = 1.0 - cosine;
    let x2 = x * x;
    return mix(f0, grazing, x2 * x2 * x);
}

fn daylight(n: vec3f, sun: f32) -> vec3f {
    let ambient = mix(vec3f(0.29,0.255,0.24), vec3f(0.54,0.61,0.71), n.y*0.5+0.5);
    return ambient + vec3f(0.69,0.60,0.48)*sun;
}

fn environment(elevation: f32) -> vec3f {
    return mix(vec3f(0.12,0.085,0.06),sky_color(elevation),smoothstep(-0.40,0.18,elevation));
}

fn haze(color: vec3f, to_eye: vec3f, depth: f32) -> vec3f {
    if frame.eye.w == 0.0 { return color; }
    if frame.landscape.w == 0.0 {
        return mix(color,HORIZON,smoothstep(56.0,128.0,depth));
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
    return mix(sky_color(-to_eye.y/distance),color,visibility);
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
        let relief = clamp((st.y - st.x)*2.5,-1.0,1.0);
        let edge = abs(fract(p.xz/8.0) - 0.5)*8.0;
        return (1.0 + (0.09-0.29*relief)*stud*(1.0-smoothstep(0.15,0.55,px))) *
               (1.0 - 0.14*smoothstep(3.92-px*0.4,4.0,max(edge.x,edge.y)));
    }
    let seam = abs(fract((p.y*3.0+1.0)/4.0+0.5)-0.5);
    return 0.91 - 0.13*(1.0-smoothstep(0.0,0.075,seam));
}

@fragment fn shade(v: Surface) -> @location(0) vec4f {
    let face = normalize(v.normal);
    let sunlight = normalize(SUN);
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
    let light = (frame.light * vec4f(v.point + face * 0.09,1.0)).xyz;
    let uv = light.xy * vec2f(0.5,-0.5) + 0.5;
    let lit = textureSampleCompare(shadow,shadow_sampler,uv,light.z - 0.00015);
    let fade = smoothstep(0.92,1.0,max(abs(light.x),abs(light.y)));
    let sun = max(dot(n,sunlight),0.0) * mix(lit,1.0,fade);
    var color = v.albedo * daylight(n,sun);
    if v.material.z == COLUMN {
        color *= courses(v.point,face,max(px.x,px.y));
    }
    let f0 = v.material.y;
    if f0 > 0.0 {
        let nv = clamp(dot(n,view),0.0,1.0);
        // Trade diffuse colour for reflected light at grazing angles.
        // The broad sky reflection stays visible as fine bevels fade.
        let elevation = reflect(-view,n).y;
        color = mix(color, environment(elevation), schlick(nv, f0, max(1.0 - roughness, f0)));
        if sun > 0.0 && nv > 0.0 && gloss > 0.0 {
            let glint = 2.4 * sun * ggx(n,view,sunlight,nv,roughness,f0);
            // Compress the direct reflection into the display range.
            color = mix(color, vec3f(1.0,0.97,0.91), gloss * glint / (1.0 + glint));
        }
    }
    color *= finish.occlusion;
    let gap = frame.foot.y - v.point.y;
    if gap > -0.12 && gap < 6.0 {
        let delta = v.point.xz - frame.foot.xz - vec2f(0.45,-0.35)*(gap+0.6);
        let contact = 1.0 - smoothstep(0.5, 2.3+0.24*gap, length(delta*vec2f(0.9,1.15)));
        color *= 1.0 - 0.48*contact*(1.0-gap/6.0);
    }
    return vec4f(encode(haze(color,to_eye,1.0/v.clip.w)),1.0);
}

struct Distant {
    @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) @interpolate(flat) normal: vec3f,
    @location(2) @interpolate(flat) paint: vec4f,
}

@vertex fn terrain(@location(0) packed: vec4i, @location(1) normal: vec4f,
                   @location(2) paint: vec4f) -> Distant {
    let point = vec3f(packed.xyz) * vec3f(1.0,1.0/3.0,1.0) + 64.0 * frame.landscape.xyz;
    return Distant(frame.view_proj * vec4f(point,1.0),point,normal.xyz,paint);
}

// Wrap before applying local vertex offsets so seams stay aligned even
// when a page ends exactly at the coordinate wrap.
fn page_position(position: vec3f) -> vec3f {
    let delta = position.xz - frame.brick_origin.xz;
    let offset = delta - 16384.0 * round(delta / 16384.0);
    return vec3f(offset.x,position.y,offset.y);
}

@vertex fn page_brick(v: Brick) -> Distant {
    let point = v.position * v.scale + page_position(v.offset);
    return Distant(frame.view_proj * vec4f(point,1.0),point,v.normal / v.scale,vec4f(v.paint,v.material));
}

fn linear_rgb(rgb: vec3f) -> vec3f {
    return select(rgb/12.92,pow((rgb+0.055)/1.055,vec3f(2.4)),rgb > vec3f(0.04045));
}

@vertex fn page_face(@location(0) packed: vec4i, @location(1) span: vec2u,
                     @location(2) paint: vec4f, @builtin(vertex_index) index: u32) -> Distant {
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
fn distant_color(v: Distant, albedo: vec3f) -> vec4f {
    let n = normalize(v.normal);
    let sun = max(dot(n,normalize(SUN)),0.0);
    let to_eye = frame.eye.xyz - v.point;
    let view = normalize(to_eye);
    let gloss = schlick(clamp(dot(n,view),0.0,1.0),0.04,0.56);
    let color = mix(albedo * daylight(n,sun),environment(reflect(-view,n).y),gloss);
    return vec4f(encode(haze(color,to_eye,1.0/v.clip.w)),1.0);
}

@fragment fn page_surface(v: Distant) -> @location(0) vec4f {
    let px = fwidth(v.point.xz);
    var paint = v.paint.rgb;
    if v.paint.a == COLUMN {
        paint *= courses(v.point,normalize(v.normal),max(0.001,max(px.x,px.y)));
    }
    return distant_color(v,paint);
}

@fragment fn landscape(v: Distant) -> @location(0) vec4f {
    let linear = linear_rgb(v.paint.rgb);
    let water = array<f32,4>(0.86,1.16,1.35,1.0)[min(3u,u32(round(v.paint.a*255.0)))];
    return distant_color(v,linear * water);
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
    return vec4f(encode(sky_color(normalize(v.ray).y)),1.0);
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
}

@vertex fn figure(v: Figure, @builtin(vertex_index) index: u32) -> Surface {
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
    let s = sin(v.transform.w);
    let c = cos(v.transform.w);
    let turn = mat3x3f(vec3f(c,0,-s),vec3f(0,1,0),vec3f(s,0,c));
    let point = v.transform.xyz + turn*p;
    var dye = v.color;
    if dye.r < 0.0 { dye = select(v.jacket,v.sleeve,dye.r < -1.5); }
    return Surface(frame.view_proj * vec4f(point,1.),point,normalize(turn*n),dye,PLASTIC,vec4f(64.));
}
