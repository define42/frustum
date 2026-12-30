// Camera, instances and shadow map are all relative to the central chunk.
struct Frame {
    view_proj: mat4x4f,
    light: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,     // w switches on the walking sky and fog
    foot: vec4f,    // w selects explicit sRGB encoding
    viewport: vec4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var badge: texture_2d<f32>;
@group(0) @binding(4) var badge_sampler: sampler;

struct Brick {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) offset: vec3f,
    @location(4) scale: vec3f,
    @location(5) paint: vec3f,
    @location(6) terrain: f32,
}
struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) normal: vec3f,
    @location(2) albedo: vec3f,
    @location(3) terrain: f32,
}
const HORIZON = vec3f(0.61, 0.79, 0.86);
fn encode(c: vec3f) -> vec3f {
    // Surface formats vary between browser backends.
    if frame.foot.w == 0.0 { return c; }
    return select(12.92*c, 1.055*pow(max(c, vec3f(0.0)), vec3f(1.0/2.4))-0.055, c > vec3f(0.0031308));
}

@vertex fn shadow_vertex(v: Brick) -> @builtin(position) vec4f {
    return frame.light * vec4f(v.position * v.scale + v.offset, 1.0);
}

@vertex fn brick(v: Brick) -> Surface {
    let point = v.position * v.scale + v.offset;
    return Surface(frame.view_proj * vec4f(point, 1.0), point,
        normalize(v.normal / v.scale), v.color * v.paint, v.terrain);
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
    let n = normalize(v.normal);
    let sunlight = normalize(vec3f(-185.0,325.0,145.0));
    let px = max(vec2f(0.001), fwidth(v.point.xz));
    let light = (frame.light * vec4f(v.point + n * 0.09,1.0)).xyz;
    let uv = light.xy * vec2f(0.5,-0.5) + 0.5;
    let lit = textureSampleCompare(shadow,shadow_sampler,uv,light.z - 0.00015);
    let fade = smoothstep(0.92,1.0,max(abs(light.x),abs(light.y)));
    let sun = max(dot(n,sunlight),0.0) * mix(lit,1.0,fade);
    let ambient = mix(vec3f(0.34,0.39,0.45), vec3f(0.53,0.53,0.54), n.y*0.5+0.5);
    var color = v.albedo * (ambient + vec3f(0.69,0.60,0.48)*sun);
    if v.terrain > 0.5 {
        color *= courses(v.point,n,max(px.x,px.y));
    }
    let gap = frame.foot.y - v.point.y;
    if gap > -0.12 && gap < 6.0 {
        let delta = v.point.xz - frame.foot.xz - vec2f(0.45,-0.35)*(gap+0.6);
        let contact = 1.0 - smoothstep(0.5, 2.3+0.24*gap, length(delta*vec2f(0.9,1.15)));
        color *= 1.0 - 0.48*contact*(1.0-gap/6.0);
    }
    let half_vector = normalize(sunlight + normalize(frame.eye.xyz - v.point));
    color += vec3f(0.048*sun*pow(max(dot(half_vector,n),0.0),14.0));
    let fog = frame.eye.w * smoothstep(56.0,128.0,1.0 / v.clip.w);
    return vec4f(encode(mix(color,HORIZON,fog)),1.0);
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
    let t = smoothstep(-0.05,0.72,normalize(v.ray).y);
    return vec4f(encode(mix(HORIZON,vec3f(0.082,0.333,0.79),t)),1.0);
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
    return Surface(frame.view_proj * vec4f(point,1.),point,normalize(turn*n),dye,0.);
}
