//! Cached, visual-only horizon for a snapshot of a world.
//! Keep integer coordinates until the last subtraction, including at the grid limits.

mod features;

use crate::{origin, Surface, World, PLOTS, PLOT_STUDS, STUDS};
use frustum_brick::id::BrickId;
use std::collections::BTreeMap;

/// Walking horizon in studs. Keep the last mesh usable as the camera moves
/// up to four chunks from its center while a replacement is prepared.
pub const LANDSCAPE_REACH: i32 = 4096;
pub const LANDSCAPE_DRIFT: i32 = 4;
const REACH: i32 = LANDSCAPE_REACH / STUDS;
const SIDE: usize = PLOTS as usize;

/// A visual snapshot with cached geometry for the current horizon.
pub struct Landscape {
    world: World,
    chunks: BTreeMap<([i32; 2], i32), Mesh>,
}

impl World {
    /// Capture the current seed, pack and edits. The landscape owns its cache,
    /// leaving the gameplay world's chunk and physics queries unchanged.
    pub fn landscape(&self) -> Landscape {
        Landscape {
            world: self.clone(),
            chunks: BTreeMap::new(),
        }
    }
}

// Keep a complete fallback under the streamed bricks. The outermost cells
// cover 2 × 2 chunks. Test their aligned pair as a unit so the transition
// always covers the grid, even when the center is negative or odd.
fn step(center: [i32; 2], chunk: [i32; 2]) -> Option<i32> {
    let pair = chunk.map(|n| n.div_euclid(2) * 2);
    let [x, z] = std::array::from_fn(|i| {
        let start = pair[i] - center[i];
        start.max(-start - 1)
    });
    let nearest = |d: i32| (d - LANDSCAPE_DRIFT - 1).max(0);
    if nearest(x).pow(2) + nearest(z).pow(2) > REACH.pow(2) {
        return None;
    }
    match x.max(z) {
        0..=3 => Some(1),
        4..=7 => Some(2),
        8..=17 => Some(4),
        18..=31 => Some(8),
        _ if pair == chunk => Some(16),
        _ => None,
    }
}

impl Landscape {
    /// A little-endian triangle list, relative to the center chunk's origin.
    /// Each 16-byte vertex has i16 X, street-relative Y, Z, two i8 chunk offsets, a signed
    /// normalized byte normal and a double-width flag, then sRGB and a water code.
    /// X and Z are studs and Y is Quad layers, just like local placements.
    pub fn mesh(&mut self, center: [i32; 2]) -> Result<Vec<u8>, String> {
        origin(center)?;
        let radius = REACH + LANDSCAPE_DRIFT + 2;
        let mut next = BTreeMap::new();
        let mut count = 0;
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                let chunk = [center[0] + dx, center[1] + dz];
                let Some(size) = step(center, chunk) else {
                    continue;
                };
                if origin(chunk).is_err() {
                    continue;
                }
                let key = (chunk, size);
                let mesh = match self.chunks.remove(&key) {
                    Some(m) => m,
                    None => tile(&self.world, chunk, size)?,
                };
                count += mesh.vertices.len();
                next.insert(key, mesh);
            }
        }
        self.chunks = next;
        // A dry depression can continue into a neighbour at a different
        // resolution. Index just the below-sea perimeter samples, in plots
        // relative to the camera chunk, so neither tile needs regeneration.
        let mut lows = std::collections::HashMap::new();
        for (([cx, cz], _), mesh) in &self.chunks {
            for edge in &mesh.low_edges {
                lows.insert(edge.cell([cx - center[0], cz - center[1]]), edge.a[1]);
            }
        }
        let mut seam = Mesh::default();
        let mut bytes = Vec::with_capacity(count * 16);
        for (([cx, cz], size), mesh) in &self.chunks {
            let (dx, dz) = (cx - center[0], cz - center[1]);
            seam.vertices.clear();
            for edge in &mesh.low_edges {
                let [x, z] = edge.cell([dx, dz]);
                let [u, v] = edge.outward();
                let top = lows.get(&[x + u, z + v]).copied().unwrap_or(0);
                if top > edge.a[1] {
                    let [a, b] = [edge.a, edge.b];
                    seam.quad(b, a, [a[0], top, a[2]], [b[0], top, b[2]], edge.color);
                    if *size > PLOTS {
                        for v in seam.vertices.iter_mut().rev().take(6) {
                            v.attributes[3] = 2;
                        }
                    }
                }
            }
            for v in mesh.vertices.iter().chain(&seam.vertices) {
                let [x, y, z] = v.point;
                for n in [
                    x + dx * STUDS,
                    y.clamp(crate::MIN_ELEVATION, crate::MAX_ELEVATION)
                        - crate::elevation(crate::STREET_LEVEL),
                    z + dz * STUDS,
                ] {
                    bytes.extend(
                        i16::try_from(n)
                            .expect("packed landscape coordinate")
                            .to_le_bytes(),
                    );
                }
                bytes.extend([dx as u8, dz as u8]);
                bytes.extend(v.attributes);
            }
        }
        Ok(bytes)
    }
}

struct Vertex {
    // Building roofs can exceed 255 Quad layers. Match the packed grid.
    point: Point,
    attributes: [u8; 8],
}

#[derive(Default)]
struct Mesh {
    vertices: Vec<Vertex>,
    low_edges: Vec<LowEdge>,
}

// One plot-wide segment, directed clockwise around its owner.
struct LowEdge {
    a: Point,
    b: Point,
    color: u32,
}

impl LowEdge {
    fn outward(&self) -> [i32; 2] {
        [
            (self.a[2] - self.b[2]) / PLOT_STUDS,
            (self.b[0] - self.a[0]) / PLOT_STUDS,
        ]
    }

    fn cell(&self, chunk: [i32; 2]) -> [i32; 2] {
        let outward = self.outward();
        std::array::from_fn(|i| {
            chunk[i] * PLOTS + self.a[i * 2].min(self.b[i * 2]) / PLOT_STUDS - outward[i].max(0)
        })
    }
}

type Point = [i32; 3];

impl Mesh {
    // All four vertices of a quad share a normal. The vertical grid has
    // three times the resolution of the horizontal grid.
    fn face(&mut self, points: &[Point], rgb: u32, water: u8) {
        let [x, y, z] = points[0];
        let edge = |[u, v, w]: Point| [3 * (u - x), v - y, 3 * (w - z)];
        let [a, b, c] = edge(points[1]);
        let [d, e, f] = edge(points[2]);
        let n = [b * f - c * e, c * d - a * f, a * e - b * d].map(|v| v as f32);
        let length = n.iter().map(|v| v * v).sum::<f32>().sqrt();
        debug_assert!(length > 0.);
        let [u, v, w] = n.map(|v| (127. * v / length).round() as i8 as u8);
        let [_, r, g, b] = rgb.to_be_bytes();
        // Regular dry land is 255. Code 254 exempts the face from sea tint
        // when a dry cut below sea level appears in the coarse landscape.
        let water = if water == 255 && points.iter().any(|p| p[1] < 0) {
            254
        } else {
            water
        };
        let indices = [0, 1, 2, 0, 2, 3];
        for &i in &indices[..3 * (points.len() - 2)] {
            self.vertices.push(Vertex {
                point: points[i],
                attributes: [u, v, w, 0, r, g, b, water],
            });
        }
    }

    fn triangle(&mut self, a: Point, b: Point, c: Point, color: u32) {
        self.face(&[a, b, c], color, 255);
    }

    fn quad(&mut self, a: Point, b: Point, c: Point, d: Point, color: u32) {
        self.face(&[a, b, c, d], color, 255);
    }

    fn block(&mut self, [x, y, z]: Point, [u, top, v]: Point, color: u32) {
        let corners = [[x, top, z], [x, top, v], [u, top, v], [u, top, z]];
        self.face(&corners, color, 255);
        self.walls(corners, [y; 4], color);
    }

    fn ground_walls(&mut self, corners: [Point; 4], levels: [i32; 4], color: u32, side: i32) {
        self.walls(corners, levels, color);
        if corners[0][1] >= 0 {
            return;
        }
        for i in 0..4 {
            let mut a = corners[i];
            let end = corners[(i + 1) % 4];
            let axis = if a[0] == end[0] { 0 } else { 2 };
            if a[axis] != 0 && a[axis] != side {
                continue;
            }
            let step = (end[2 - axis] - a[2 - axis]).signum() * PLOT_STUDS;
            while a != end {
                let mut b = a;
                b[2 - axis] += step;
                self.low_edges.push(LowEdge { a, b, color });
                a = b;
            }
        }
    }

    fn walls(&mut self, corners: [Point; 4], levels: [i32; 4], color: u32) {
        for (i, bottom) in levels.into_iter().enumerate() {
            let a = corners[i];
            let b = corners[(i + 1) % 4];
            if a[1] > bottom {
                self.quad(b, a, [a[0], bottom, a[2]], [b[0], bottom, b[2]], color);
            }
        }
    }
}

// Four taps keep snowy summits from vanishing and let narrow channels
// continue through coarser terrain. Select a real plot, including its biome.
fn representative<'a>(
    world: &'a World,
    mesh: &mut Mesh,
    [x, z]: [i32; 2],
    size: i32,
) -> ([i32; 2], Surface<&'a str>, bool, i32) {
    // At strides one and two every plot is sampled exactly once. Draw a
    // clipped silhouette there and suppress any tree replaced by the site.
    let mut sample = |p: [i32; 2]| {
        let (mut surface, site) = world.surface_at(p, world.home_at(p));
        let mount = surface.elevation;
        if world.has_mining(p) {
            surface = world.sample(p);
        }
        if size <= 2 {
            if let Some(s) = site {
                features::scenery(mesh, world.scenery_geometry(s, p), p, mount);
            }
        }
        (p, surface, site.is_some(), mount)
    };
    if size == 1 {
        return sample([x, z]);
    }
    let a = size / 4;
    let b = size - 1 - a;
    let mut samples = [[a, a], [b, a], [a, b], [b, b]].map(|[dx, dz]| sample([x + dx, z + dz]));
    samples.sort_unstable_by_key(|(_, s, _, _)| s.elevation);
    if world
        .pack()
        .biome(samples[3].1.biome)
        .unwrap()
        .preserve_peaks
    {
        samples[3]
    } else {
        samples[1]
    }
}

// Keep the emission of a representative tile on the horizon. Codes 0–2
// identify water, 3–9 carry emission levels 1–7 and 255 is ordinary land.
fn paint_top(col: &crate::Column<'_>, tone: u64) -> Result<(u32, u8), String> {
    if col.surface.lake_level.is_some() {
        return Ok((0x409dc8, 1));
    }
    if col.surface.surface_id.is_some() {
        let tiles = col.feature.expect("validated surface deck").parts;
        let p = BrickId::try_from(tiles[tiles.len() / 2].brick_id)
            .map_err(|e| e.to_string())?
            .decode();
        return Ok((p.color, if p.emission == 0 { 255 } else { 2 + p.emission }));
    }
    let rgb = BrickId::try_from(tone)
        .map_err(|e| e.to_string())?
        .decode()
        .color;
    Ok((rgb, water_code(col.surface)))
}

fn water_code(surface: Surface<&str>) -> u8 {
    match surface.water {
        Some("ocean") => 0,
        Some("lake") => 1,
        Some("river") => 2,
        _ => 255,
    }
}

fn tile(world: &World, chunk: [i32; 2], size: i32) -> Result<Mesh, String> {
    let [ox, oz] = origin(chunk)?;
    let mut mesh = Mesh::default();
    if size > PLOTS {
        // Keep the paired cell's ownership and bounds even when just one
        // of its four chunks needs the fine silhouette of a large building.
        let members =
            [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[dx, dz]| [chunk[0] + dx, chunk[1] + dz]);
        if members.iter().any(|&c| features::has_skyline(world, c)) {
            for c in members {
                let mut part = tile(world, c, PLOTS)?;
                for v in &mut part.vertices {
                    v.point[0] += (c[0] - chunk[0]) * STUDS;
                    v.point[2] += (c[1] - chunk[1]) * STUDS;
                    v.attributes[3] = 2;
                }
                for edge in &mut part.low_edges {
                    for p in [&mut edge.a, &mut edge.b] {
                        p[0] += (c[0] - chunk[0]) * STUDS;
                        p[2] += (c[1] - chunk[1]) * STUDS;
                    }
                }
                mesh.vertices.append(&mut part.vertices);
                mesh.low_edges.append(&mut part.low_edges);
            }
            return Ok(mesh);
        }
        // At two thousand studs and beyond, represent a whole group of
        // four chunks by one terrain sample and its dominant tree crown.
        let (p, surface, scenery, mount) = representative(world, &mut mesh, [ox, oz], size);
        let col = world.ground(
            p,
            Surface {
                elevation: mount,
                ..surface
            },
        )?;
        let y = surface.lake_level.unwrap_or(surface.elevation)
            + i32::from(surface.surface_id.is_some());
        let edge = PLOT_STUDS * size;
        let (rgb, material) = paint_top(&col, col.ground)?;
        let corners = [[0, y, 0], [0, y, edge], [edge, y, edge], [edge, y, 0]];
        mesh.face(&corners, rgb, material);
        mesh.ground_walls(corners, [0; 4], rgb, edge);
        if let Some(tree) = col.feature.filter(|_| !scenery) {
            features::tree(&mut mesh, tree, [edge / 2, mount, edge / 2], size);
        }
        for vertex in &mut mesh.vertices {
            vertex.attributes[3] = 2;
        }
        return Ok(mesh);
    }
    let mut heights = [[0; SIDE]; SIDE];
    let mut paint = [[(0, 0); SIDE]; SIDE];
    // Feed the roofline directly into the terrain mesher. It drops interior
    // walls and joins equal tops, including when one building spans many chunks.
    let skyline = features::has_skyline(world, chunk);
    let size = if skyline { 1 } else { size };
    let stride = size as usize;
    for z in (0..SIDE).step_by(stride) {
        for x in (0..SIDE).step_by(stride) {
            let plot = [ox + x as i32, oz + z as i32];
            if skyline {
                if let Some((top, rgb)) = features::roof(world, plot) {
                    heights[z][x] = top;
                    paint[z][x] = (rgb, 255);
                    continue;
                }
            }
            let (p, surface, scenery, mount) = representative(world, &mut mesh, plot, size);
            // Project the same road network on the fine terrain fallback.
            // At coarser steps a whole street would be thinner than one sample.
            if let Some(road) = (size <= 2)
                .then(|| world.road(p))
                .flatten()
                .filter(|d| d.id != "paving.tunnel")
            {
                for row in &mut heights[z..z + stride] {
                    row[x..x + stride].fill(road.heights[10] + 1);
                }
                paint[z][x] = (road.color, 255);
                continue;
            }
            let col = world.ground(
                p,
                Surface {
                    elevation: mount,
                    ..surface
                },
            )?;
            let y = surface.lake_level.unwrap_or(surface.elevation)
                + i32::from(surface.surface_id.is_some());
            let tone = if world.lots.contains_key(&p) || world.home_at(p).is_some() {
                col.ground
            } else {
                if let Some(tree) = col.feature.filter(|_| !scenery) {
                    let center = |i| (i as i32 * 2 + size) * PLOT_STUDS / 2;
                    features::tree(&mut mesh, tree, [center(x), mount, center(z)], size);
                }
                col.ground_tone(world.seed(), p)?
            };
            paint[z][x] = paint_top(&col, tone)?;
            for row in &mut heights[z..z + stride] {
                row[x..x + stride].fill(y);
            }
        }
    }

    // Only the higher cell emits a wall. Chunk boundaries extend to sea
    // level so any two resolutions meet without requiring a neighbour.
    for z in (0..SIDE).step_by(stride) {
        let mut start = 0;
        for x in (0..SIDE).step_by(stride) {
            let (rgb, water) = paint[z][x];
            let y = heights[z][x];
            let [u, v, right, back] = [x, z, x + stride, z + stride].map(|i| i as i32 * PLOT_STUDS);
            let levels = [
                if x > 0 { heights[z][x - 1] } else { 0 },
                if z + stride < SIDE {
                    heights[z + stride][x]
                } else {
                    0
                },
                if x + stride < SIDE {
                    heights[z][x + stride]
                } else {
                    0
                },
                if z > 0 { heights[z - 1][x] } else { 0 },
            ];
            mesh.ground_walls(
                [[u, y, v], [u, y, back], [right, y, back], [right, y, v]],
                levels,
                rgb,
                STUDS,
            );
            // Merge consecutive identical tops, particularly on open water.
            if x + stride == SIDE
                || heights[z][x + stride] != y
                || paint[z][x + stride] != (rgb, water)
            {
                mesh.face(
                    &[
                        [start, y, v],
                        [start, y, back],
                        [right, y, back],
                        [right, y, v],
                    ],
                    rgb,
                    water,
                );
                start = right;
            }
        }
    }
    features::buildings(&mut mesh, world, chunk, &heights);
    Ok(mesh)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
