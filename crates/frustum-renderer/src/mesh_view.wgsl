// These entry points share the world's position calculations and vertex
// buffers. All the drawing paths use unindexed lists of triangles.
struct Triangle {
    @invariant @builtin(position) clip: vec4f,
    @location(0) corner: vec3f,
}

fn triangle(clip: vec4f, index: u32) -> Triangle {
    let weights = array<vec3f,3>(vec3f(1,0,0),vec3f(0,1,0),vec3f(0,0,1));
    // Undo perspective correction in the fragment stage. This also keeps
    // the edge widths constant on WebGL 2 without noperspective varyings.
    // A vertex behind the eye can still contribute to a clipped triangle.
    // Keep its weight positive or the entire visible face becomes an edge.
    return Triangle(clip,weights[index % 3u] * max(abs(clip.w),0.08));
}

@vertex fn mesh_brick(v: Brick, @builtin(vertex_index) i: u32) -> Triangle {
    let p = v.position * v.scale + brick_offset(v);
    return triangle(frame.view_proj * vec4f(p,1.0),i);
}

@vertex fn mesh_page(v: Brick, @builtin(vertex_index) i: u32) -> Triangle {
    let p = v.position * v.scale + page_position(v.offset);
    return triangle(frame.view_proj * vec4f(p,1.0),i);
}

@vertex fn mesh_face(@location(0) packed: vec4i, @location(1) span: vec2u,
                     @location(2) paint: vec4f, @builtin(vertex_index) i: u32) -> Triangle {
    return triangle(face_vertex(packed,span,paint,i).clip,i);
}

@vertex fn mesh_land(@location(0) packed: vec4i, @builtin(vertex_index) i: u32) -> Triangle {
    return triangle(frame.view_proj * vec4f(terrain_point(packed),1.0),i);
}

@vertex fn mesh_water(v: Brick, @builtin(vertex_index) i: u32) -> Triangle {
    return triangle(sheet_vertex(v).clip,i);
}

@vertex fn mesh_figure(v: Figure, @builtin(vertex_index) i: u32) -> Triangle {
    return triangle(figure_vertex(v,i).clip,i);
}

// Convert the three barycentric coordinates to distances from the edges in
// screen pixels. Dampen subpixel triangles to keep distant detail readable.
fn edge_coverage(v: Triangle) -> f32 {
    let w = v.corner * v.clip.w;
    let dx = dpdx(w);
    let dy = dpdy(w);
    let gradient = sqrt(max(dx*dx+dy*dy,vec3f(1e-12)));
    let d = w / gradient;
    let line = 1.0-smoothstep(0.06,1.04,min(d.x,min(d.y,d.z)));
    return line * min(1.0,1.0/max(gradient.x,max(gradient.y,gradient.z)));
}

@fragment fn visible_mesh(v: Triangle) -> @location(0) vec4f {
    let line = edge_coverage(v);
    return vec4f(encode(mix(vec3f(0.003,0.015,0.025),vec3f(0.35,1.0,0.75),line)),0.76+0.24*line);
}

@fragment fn transparent_mesh(v: Triangle) -> @location(0) vec4f {
    return vec4f(encode(vec3f(0.35,1.0,0.75)),0.09+0.91*edge_coverage(v));
}

// Many projected layers can converge at the horizon. Keep their edges
// visible without letting the distant skyline obscure nearby parts.
fn hidden_opacity(v: Triangle) -> f32 {
    let distance = max(0.0,1.0/v.clip.w-10.0)/12.0;
    return 0.06 + 0.94/(1.0+distance*distance);
}

@fragment fn hidden_mesh(v: Triangle) -> @location(0) vec4f {
    return vec4f(encode(vec3f(1.0,0.42,0.025)),hidden_opacity(v)*(0.025+0.58*edge_coverage(v)));
}

@fragment fn hidden_transparent(v: Triangle) -> @location(0) vec4f {
    return vec4f(encode(vec3f(0.02,0.80,1.0)),hidden_opacity(v)*(0.08+0.78*edge_coverage(v)));
}

// Draw both windings, including the far side of the nearest brick. Edge
// colour distinguishes a back face even when both sides project together.
@fragment fn full_wire(v: Triangle, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let tint = select(vec3f(0.75,0.32,1.0),vec3f(0.20,1.0,0.86),front);
    let strength = 0.94*hidden_opacity(v);
    return vec4f(encode(tint),strength*edge_coverage(v));
}

// Each fragment adds one unit to an R8Unorm attachment. Counts above
// 255 saturate in the highest band. No fragment readback required.
@fragment fn count_layer(v: Triangle) -> @location(0) vec4f {
    return vec4f(1.0/255.0,0.0,0.0,1.0);
}

// Reuse the water copy pass's pixel coordinates and texture binding.
@fragment fn overdraw_map(v: Sky) -> @location(0) vec4f {
    let layers = round(textureLoad(scenery,vec2i(v.clip.xy),0).r*255.0);
    var color = vec3f(12,21,32);
    if layers >= 1.0 { color = vec3f(89,159,250); }
    if layers >= 2.0 { color = vec3f(39,195,191); }
    if layers >= 3.0 { color = vec3f(155,224,106); }
    if layers >= 5.0 { color = vec3f(244,219,86); }
    if layers >= 9.0 { color = vec3f(255,144,61); }
    if layers >= 17.0 { color = vec3f(255,75,90); }
    if layers >= 33.0 { color = vec3f(255,139,214); }
    // The legend is specified in sRGB. Only convert on surfaces that
    // apply their own sRGB transfer, as in encode() in world.wgsl.
    let srgb = color/255.0;
    if frame.foot.w == 0.0 { return vec4f(linear_rgb(srgb),1.0); }
    return vec4f(srgb,1.0);
}
