//! Low-detail brick instances for walking beyond the close-up chunk window.
//! Keep all positions page-local, even at the ends of the signed plot grid.
mod greedy;

use crate::{origin, World, PAGE_CHUNKS, PLOTS, PLOT_STUDS, STUDS};
use frustum_brick::{
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{Feature, Placement};
use greedy::Block;
use std::{collections::BTreeMap, sync::LazyLock};

// Bound worker memory even for a custom pack that fills every plot with
// a multi-storey template. The renderer can keep that page as terrain.
const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;

fn linear(rgb: u32) -> [f32; 3] {
    static TABLE: LazyLock<[f32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|i| {
            let c = i as f64 / 255.;
            (if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }) as f32
        })
    });
    let [_, r, g, b] = rgb.to_be_bytes();
    [r, g, b].map(|c| TABLE[c as usize])
}

fn design(id: u64) -> Parameters {
    BrickId::try_from(id)
        .expect("validated world part")
        .decode()
}

fn water_material(kind: &str) -> u8 {
    match kind {
        "ocean" => 2,
        "river" => 4,
        _ => 3,
    }
}

// Ordinary paint can use the coarse diffuse shader and merged faces.
// Other finishes need a full instance, even when the mesh is a box.
fn finish(p: &Parameters) -> f32 {
    if p.metalness == 0 && p.emission == 0 && p.transmission == 0 && p.opacity == 7 {
        0.
    } else {
        // Same exact f32 as frustum_renderer::packed_material.
        -(128. + p.material_bits() as f32)
    }
}

fn exposed_finish(p: &Parameters, bottom: u16) -> f32 {
    if bottom < crate::SEA_LEVEL {
        // Bit 19 keeps dry terrain out of the renderer's sea-plane approximation.
        -(128. + (p.material_bits() | (1 << 19)) as f32)
    } else {
        finish(p)
    }
}

fn rectangular(p: &Parameters) -> bool {
    p.shape_type == Shape::Brick as u8 || p.shape_type == Shape::Tile as u8
}

fn visible(p: &Parameters) -> bool {
    // Keep windows open at long range without drawing every clear pane.
    p.opacity != 0
        && !(p.transmission == 7 && p.metalness == 0 && p.emission == 0 && rectangular(p))
}

fn size(p: &Parameters) -> [i32; 3] {
    let (x, z) = (i32::from(p.studs_x), i32::from(p.studs_z));
    let y = if p.shape_type == Shape::Door as u8 {
        frustum_brick::DOOR_HEIGHT
    } else if p.height == Height::Quad {
        1
    } else {
        4
    };
    if p.direction % 2 == 0 {
        [x, y, z]
    } else {
        [z, y, x]
    }
}

#[derive(Debug, serde::Serialize)]
pub(super) struct Tier {
    min: [i32; 3],
    max: [i32; 3],
    #[serde(skip)]
    area: i32,
    color: u32,
    #[serde(skip_serializing_if = "ordinary")]
    material: f32,
}

fn ordinary(material: &f32) -> bool {
    *material == 0.
}

// The explorer and walking pages use the same plot-local bounds. The largest
// authored piece in each tier supplies its paint, with the first winning ties.
fn tiers(parts: &[Placement], [ox, oz]: [i32; 2]) -> Box<[Tier]> {
    let mut groups = BTreeMap::new();
    for part in parts {
        let p = design(part.brick_id);
        if !visible(&p) {
            continue;
        }
        let [x, y, z] = part.at;
        let at = [x + ox, y, z + oz];
        let level = (1 + (y - 20).div_euclid(12)).max(0);
        let t = groups.entry(level).or_insert(Tier {
            min: at,
            max: at,
            area: 0,
            color: 0,
            material: 0.,
        });
        let extent = size(&p);
        for (i, length) in extent.into_iter().enumerate() {
            t.min[i] = t.min[i].min(at[i]);
            t.max[i] = t.max[i].max(at[i] + length);
        }
        let area = extent[0] * extent[2];
        if area > t.area {
            t.area = area;
            t.color = p.color;
            t.material = finish(&p);
        }
    }
    groups.into_values().collect()
}

#[derive(Default)]
struct Page {
    meshes: BTreeMap<(u8, u8, u64), u32>,
    ids: Vec<u64>,
    bricks: u32,
    records: Vec<u8>,
    // Group by ownership, independently of the order of plot generation.
    blocks: [Vec<Block>; (PAGE_CHUNKS * PAGE_CHUNKS) as usize],
    pending: usize,
}

impl Page {
    fn budget(&self) -> Result<(), String> {
        // Charge a full instance for each candidate until we know how many
        // merged faces it needs. This bounds scratch space for custom packs.
        if 8 + self.ids.len() * 8 + self.records.len() + (self.pending + 1) * 44 > MAX_PAGE_BYTES {
            return Err("Brick page exceeds 4 MiB".into());
        }
        Ok(())
    }

    fn instance(&mut self, b: Block) -> Result<(), String> {
        let tint = [1., 1., 0.86, 1.16, 1.35][b.material as usize];
        self.push(
            0,
            b.at,
            b.size,
            linear(b.color).map(|c| c * tint),
            f32::from(b.material != 0),
        )
    }

    fn block(&mut self, b: Block, merge: bool, finish: f32) -> Result<(), String> {
        if finish != 0. {
            return self.push(0, b.at, b.size, linear(b.color), finish);
        }
        if !merge || !b.fits() {
            return self.instance(b);
        }
        self.budget()?;
        let owner = b.at[0] / STUDS + PAGE_CHUNKS * (b.at[2] / STUDS);
        self.blocks[owner as usize].push(b);
        self.pending += 1;
        Ok(())
    }

    // On excavated banks the coarse 8×8 height field would bridge holes
    // or drop surviving courses. Clip the composite profiles at the original
    // foundation and emit the shared ground beneath them only once.
    fn cut_shore(
        &mut self,
        [u, v]: [i32; 2],
        shore: crate::Shore,
        cells: &[crate::TerrainColumn; 16],
        land: Option<u64>,
        compact: bool,
    ) -> Result<(), String> {
        let dry = crate::Shore::dry_design(land)?;
        let base = crate::absolute_y(shore.base()).unwrap();
        for (cell, [x, h, z]) in cells.iter().zip(shore.cells()) {
            let paint = crate::Shore::cell_design(dry, h);
            for span in cell.solids().chain(cell.water.iter().copied()) {
                let bottom = span.bottom.max(base);
                let water = cell.water.contains(&span);
                if bottom >= span.top || (!water && paint.opacity == 0) {
                    continue;
                }
                self.block(
                    Block {
                        at: [u + x, crate::elevation(bottom), v + z],
                        size: [2, i32::from(span.top - bottom), 2],
                        color: if water { shore.water } else { paint.color },
                        material: if water { water_material(shore.kind) } else { 1 },
                    },
                    compact,
                    if water {
                        0.
                    } else {
                        exposed_finish(&paint, bottom)
                    },
                )?;
            }
        }
        Ok(())
    }

    // All incoming Y values are integer Quad layers until this last step.
    fn push(
        &mut self,
        mesh: u32,
        at: [i32; 3],
        size: [i32; 3],
        color: [f32; 3],
        material: f32,
    ) -> Result<(), String> {
        self.push_offset(mesh, at, size, color, material, [0.; 2])
    }

    fn push_offset(
        &mut self,
        mesh: u32,
        [x, y, z]: [i32; 3],
        [w, h, d]: [i32; 3],
        [r, g, b]: [f32; 3],
        material: f32,
        [dx, dz]: [f64; 2],
    ) -> Result<(), String> {
        self.budget()?;
        for value in [
            mesh as f32,
            (f64::from(x) + dx) as f32,
            y as f32 / 3.,
            (f64::from(z) + dz) as f32,
            w as f32,
            h as f32 / 3.,
            d as f32,
            r,
            g,
            b,
            material,
        ] {
            self.records.extend(value.to_le_bytes());
        }
        Ok(())
    }

    fn part(&mut self, at: [i32; 3], part: &Placement, merge: bool) -> Result<(), String> {
        let (id, delta) = part.posed();
        let p = design(id);
        if !visible(&p) {
            return Ok(());
        }
        if rectangular(&p) {
            return self.block(
                Block {
                    at,
                    size: size(&p),
                    color: p.color,
                    material: 0,
                },
                merge,
                finish(&p),
            );
        }
        // Bits 0–10 include the door design and its handle paint.
        // Paint and finish can vary between instances sharing a mesh.
        let key = (p.shape_type, p.direction, id & 0x7ff);
        let mesh = self.meshes.entry(key).or_insert_with(|| {
            self.ids.push(id);
            self.ids.len() as u32
        });
        let mesh = *mesh;
        // A swung mesh can start outside the page. Keep it with the
        // chunk containing its mount through every change in view distance.
        let mut material = finish(&p);
        if part.swing != 0 {
            let cell = at[0] / STUDS + PAGE_CHUNKS * (at[2] / STUDS);
            // Ordinary doors use -1..-16. Keep the low 18 bits for a
            // packed finish when the door also has a special material.
            let stride = if material == 0. { 1. } else { 262144. };
            material -= (cell + 1) as f32 * stride;
        }
        self.push_offset(mesh, at, [1, 3, 1], linear(p.color), material, delta)
    }

    fn finish(mut self, compact: bool) -> Result<Vec<u8>, String> {
        let mut faces = Vec::new();
        if compact {
            for (owner, blocks) in std::mem::take(&mut self.blocks).into_iter().enumerate() {
                let start = faces.len();
                self.pending -= blocks.len();
                // Reserve room for ordinary instances in all remaining
                // chunks, even if they turn out to be too sparse to merge.
                let reserved = 16 + self.ids.len() * 8 + self.records.len() + self.pending * 44;
                if !greedy::mesh(&blocks, owner as u8, &mut faces)
                    || reserved + faces.len() > MAX_PAGE_BYTES
                {
                    faces.truncate(start);
                    for block in blocks {
                        self.instance(block)?;
                    }
                }
            }
        }
        let mut bytes =
            Vec::with_capacity(16 + self.ids.len() * 8 + self.records.len() + faces.len());
        bytes.extend((self.ids.len() as u32).to_le_bytes());
        bytes.extend(self.bricks.to_le_bytes());
        if compact {
            bytes.extend(((self.records.len() / 44) as u32).to_le_bytes());
            bytes.extend(((faces.len() / 16) as u32).to_le_bytes());
        }
        for id in self.ids {
            bytes.extend(id.to_le_bytes());
        }
        bytes.extend(self.records);
        bytes.extend(faces);
        if bytes.len() > MAX_PAGE_BYTES {
            return Err("Brick page exceeds 4 MiB".into());
        }
        Ok(bytes)
    }
}

impl World {
    pub(super) fn tree_tiers(&self, feature: Feature<'_>) -> &[Tier] {
        self.templates[feature.id].tree.get_or_init(|| {
            let original = self
                .pack
                .resolve(feature.id)
                .expect("validated tree template");
            tiers(original, feature.offset)
        })
    }

    /// Build a square of PAGE_CHUNKS × PAGE_CHUNKS chunks from its northwest
    /// chunk. The little-endian header holds the u32 design count, u32 physical
    /// brick count and u64 design IDs. Each following record contains 11 f32s:
    /// mesh (0 = unit cube, otherwise 1-based design), XYZ and scale in studs,
    /// linear RGB and material (1 = terrain column, 0 = feature, values
    /// below -127 encode individual finishes). Swung doors additionally
    /// carry the cell of their mount, even when crossing a page boundary.
    /// Returns an error for an invalid origin or output above 4 MiB.
    pub fn brick_page(&self, chunk: [i32; 2]) -> Result<Vec<u8>, String> {
        self.build_page(chunk, false, None)
    }

    /// The walking worker's compact version of [Self::brick_page]. Add u32
    /// instance and face counts after the two original counts. The design
    /// table and instances are followed by 16-byte, chunk-ordered rectangles.
    pub fn meshed_brick_page(&self, chunk: [i32; 2]) -> Result<Vec<u8>, String> {
        self.build_page(chunk, true, None)
    }

    /// Rebuild one independently meshed chunk in the original page coordinate
    /// system. Keep the owner index for greedy faces and swinging doors.
    pub fn meshed_brick_cell(&self, chunk: [i32; 2], cell: usize) -> Result<Vec<u8>, String> {
        if cell >= (PAGE_CHUNKS * PAGE_CHUNKS) as usize {
            return Err("Invalid brick page cell".into());
        }
        self.build_page(chunk, true, Some(cell))
    }

    fn build_page(
        &self,
        chunk: [i32; 2],
        compact: bool,
        cell: Option<usize>,
    ) -> Result<Vec<u8>, String> {
        let [ox, oz] = origin(chunk)?;
        let mut page = Page {
            records: Vec::with_capacity(64 * 1024),
            ..Page::default()
        };
        // Each chunk packs its own layers. Count the same physical pieces
        // as a close view while drawing only the coarse height field.
        let mut shores: [crate::shore_layers::Builder; (PAGE_CHUNKS * PAGE_CHUNKS) as usize] =
            std::array::from_fn(|_| Default::default());
        let index = cell.unwrap_or(0) as i32;
        let [sx, sz] = origin([
            chunk[0] + index % PAGE_CHUNKS,
            chunk[1] + index / PAGE_CHUNKS,
        ])?;
        let last = if cell.is_some() {
            PLOTS
        } else {
            PAGE_CHUNKS * PLOTS
        } - 1;
        let width = (sx.saturating_add(last) - sx + 1) as usize;
        let mut columns = Vec::with_capacity(width * (last + 1) as usize);
        for z in sz..=sz.saturating_add(last) {
            for x in sx..=sx.saturating_add(last) {
                columns.push(([x, z], self.column([x, z])?));
            }
        }
        let profiles = crate::section::Profiles::new(
            |p| self.column(p),
            [sx, sz],
            width,
            columns.iter().map(|(_, c)| c),
        )?;
        for (index, &(plot @ [x, z], ref col)) in columns.iter().enumerate() {
            let tone = col.ground_tone(self.seed(), plot)?;
            page.bricks += col.count(&[]) as u32;
            if let Some(shore) = col.shore {
                let i = (z - oz) / PLOTS * PAGE_CHUNKS + (x - ox) / PLOTS;
                shores[i as usize].add(plot, shore, col.surface.water.is_none().then_some(tone))?;
            }
            if let Some(f) = col.feature().filter(|_| self.removed_in(plot, PLOT_STUDS)) {
                page.bricks -= f
                    .parts
                    .iter()
                    .filter(|p| self.missing_part(plot, col.feature_y, f.offset, p))
                    .count() as u32;
            }
            let [u, v] = [x - ox, z - oz].map(|a| a * PLOT_STUDS);
            // A whole hillside can move below the original plot sample.
            let y =
                col.shore
                    .filter(|s| s.smoothing.is_some())
                    .map_or(col.surface.elevation, |s| {
                        if col.feature().is_some() && col.road.is_none() {
                            col.feature_y
                        } else {
                            s.heights[10]
                        }
                    });
            let material = col.surface.water.map_or(1, water_material);
            let ground = design(tone);
            let water = col.surface.water.is_some();
            let foundation = if let (Some(shore), Some(cells)) = (col.shore, &col.shore_profiles) {
                page.cut_shore([u, v], shore, cells, (!water).then_some(tone), compact)?;
                Some(crate::TerrainColumn::flat(
                    crate::absolute_y(shore.base()).unwrap(),
                ))
            } else {
                None
            };
            let profile = col.profile.as_deref().or(foundation.as_ref());
            // A page needs a lower bound for each block, never a list of
            // detailed faces. The first opening on any side exposes the
            // support, even when that opening is a cave under a high deck.
            let adjacent = profiles.adjacent(index);
            let low = adjacent
                .into_iter()
                .flatten()
                .filter_map(|other| {
                    if let Some(profile) = other.profile.as_deref() {
                        Some(crate::elevation(
                            profile
                                .cavities
                                .first()
                                .map_or(profile.top, |gap| gap.bottom),
                        ))
                    } else if other.shore_profiles.is_some() {
                        other.shore.map(|s| s.base())
                    } else if profile.is_some() {
                        Some(other.floor())
                    } else {
                        None
                    }
                })
                .min();
            if let Some(profile) = profile {
                let rock = if let Some(shore) = col.shore {
                    design(shore.support())
                } else if let Some(basin) = col.basin {
                    design(basin.bed())
                } else {
                    ground
                };
                // Keep the underside of an isolated chamber even when all
                // four neighbours are solid up to the surface.
                let first_open = profile
                    .cavities
                    .first()
                    .map_or(profile.top, |gap| gap.bottom);
                let base = low
                    .and_then(crate::absolute_y)
                    .map_or(first_open, |y| y.min(first_open));
                for s in profile.solids().chain(profile.water.iter().copied()) {
                    let liquid = profile.water.contains(&s);
                    if !liquid && rock.opacity == 0 {
                        continue;
                    }
                    let bottom = s.bottom.max(base.min(s.top - 1));
                    page.block(
                        Block {
                            at: [u, crate::elevation(bottom), v],
                            size: [PLOT_STUDS, i32::from(s.top - bottom), PLOT_STUDS],
                            color: if !liquid {
                                rock.color
                            } else if water {
                                ground.color
                            } else {
                                0x409dc8
                            },
                            material: if liquid {
                                col.surface.water.map_or(3, water_material)
                            } else {
                                1
                            },
                        },
                        compact,
                        if liquid {
                            0.
                        } else {
                            exposed_finish(&rock, bottom)
                        },
                    )?;
                }
                if !profile.is_solid(crate::BEDROCK) {
                    page.block(
                        Block {
                            at: [u, crate::elevation(crate::BEDROCK) - 1, v],
                            size: [PLOT_STUDS, 1, PLOT_STUDS],
                            color: rock.color,
                            material: 1,
                        },
                        compact,
                        exposed_finish(&rock, crate::BEDROCK),
                    )?;
                }
            } else if water || ground.opacity != 0 {
                let bottom = low.unwrap_or(-1).min(-1);
                // Keep the coarse sheet opaque, but split off the exposed
                // rock below its bed when a neighbouring plot is deeper.
                let mut base = bottom;
                if let Some(basin) = col.basin {
                    let bed = col.shore.map_or(-basin.depth, |s| s.base() + 1).min(-1);
                    if bottom < bed {
                        let rock = design(col.shore.map_or_else(|| basin.bed(), |s| s.support()));
                        page.block(
                            Block {
                                at: [u, bottom, v],
                                size: [PLOT_STUDS, bed - bottom, PLOT_STUDS],
                                color: rock.color,
                                material: 1,
                            },
                            compact,
                            exposed_finish(&rock, crate::absolute_y(bottom).unwrap()),
                        )?;
                        base = bed;
                    }
                }
                page.block(
                    Block {
                        at: [u, base, v],
                        size: [PLOT_STUDS, y - base, PLOT_STUDS],
                        color: ground.color,
                        material,
                    },
                    compact,
                    if water {
                        0.
                    } else if bottom < -1 {
                        exposed_finish(&ground, crate::absolute_y(bottom).unwrap())
                    } else {
                        finish(&ground)
                    },
                )?;
            }
            // Distant water is opaque. Reefs only appear in the near scene.
            if col.basin.is_some() && col.road.is_none() {
                continue;
            }
            let Some(f) = col.feature() else { continue };
            let y = col.feature_y;
            if !self.removed_in(plot, PLOT_STUDS)
                && f.id.starts_with("tall-")
                && col.building.is_none()
                && self.edit(plot).is_none()
            {
                for t in self.tree_tiers(f) {
                    let extent = std::array::from_fn(|i| t.max[i] - t.min[i]);
                    let [x, h, z] = t.min;
                    page.push(
                        0,
                        [u + x, y + h, v + z],
                        extent,
                        linear(t.color),
                        t.material,
                    )?;
                }
            } else {
                let [a, b] = f.offset;
                let at = |[px, py, pz]: [i32; 3]| [u + a + px, y + py, v + b + pz];
                // Houses, paving and authored templates form solid runs.
                // Sparse seeded plants are cheaper as shared instances.
                let merge = compact
                    && (col.road.is_some()
                        || f.id.starts_with("building.")
                        || self.edit(plot).is_some());
                for part in f.parts {
                    if self.missing_part(plot, col.feature_y, f.offset, part) {
                        continue;
                    }
                    page.part(at(part.at), part, merge)?;
                }
            }
        }
        for (i, s) in shores.into_iter().enumerate() {
            if cell.is_some_and(|c| c != i) {
                continue;
            }
            let owner = [
                chunk[0] + i as i32 % PAGE_CHUNKS,
                chunk[1] + i as i32 / PAGE_CHUNKS,
            ];
            page.bricks += if self.removed_in(owner, crate::STUDS) {
                s.finish(owner)
                    .bricks()
                    .filter(|id| !self.is_removed(*id))
                    .count() as u32
            } else {
                s.count()
            };
        }
        page.finish(compact)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{Paving, Plan, Structure};
    use frustum_content::{Pack, Registry};
    use std::{path::Path, sync::OnceLock};

    fn sample_world(seed: u32, version: u32) -> World {
        static PACK: OnceLock<Vec<u8>> = OnceLock::new();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let bytes = PACK.get_or_init(|| Registry::load(path).unwrap().compile().unwrap());
        World::new_with_version(seed, Pack::from_bytes(bytes).unwrap(), version).unwrap()
    }

    fn decode(world: &World, chunk: [i32; 2]) -> (u32, Vec<u64>, Vec<[f32; 11]>) {
        let bytes = world.brick_page(chunk).unwrap();
        let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        let count = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let (table, data) = bytes[8..].split_at(n * 8);
        let ids = table
            .as_chunks::<8>()
            .0
            .iter()
            .map(|&id| u64::from_le_bytes(id))
            .collect();
        let (records, tail) = data.as_chunks::<44>();
        assert!(tail.is_empty());
        let rows = records
            .iter()
            .map(|row| {
                let values = std::array::from_fn(|i| {
                    f32::from_le_bytes(row[i * 4..i * 4 + 4].try_into().unwrap())
                });
                assert!((0.0..=n as f32).contains(&values[0]));
                values
            })
            .collect();
        (count, ids, rows)
    }

    #[test]
    fn individual_cells_reproduce_the_whole_page_in_page_coordinates() {
        let world = sample_world(42, 2);
        let origin = [-4, -4];
        let whole = world.meshed_brick_page(origin).unwrap();
        let count = |bytes: &[u8], i: usize| {
            u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize
        };
        let split = |bytes: &[u8]| 16 + count(bytes, 0) * 8 + count(bytes, 8) * 44;
        let mut faces = Vec::new();
        let mut bricks = 0;
        let mut records = 0;
        for i in 0..16 {
            let patch = world.meshed_brick_cell(origin, i).unwrap();
            faces.extend_from_slice(&patch[split(&patch)..]);
            bricks += count(&patch, 4);
            records += count(&patch, 8);
        }
        assert_eq!(bricks, count(&whole, 4));
        assert_eq!(records, count(&whole, 8));
        assert_eq!(faces, whole[split(&whole)..]);
        assert!(world.meshed_brick_cell(origin, 16).is_err());
    }

    #[test]
    fn distant_finishes_survive_face_merging() {
        let mut page = Page::default();
        let mut expected = Vec::new();
        for (x, (shape, opacity, transmission, metalness, emission, draw)) in [
            (Shape::Brick, 0, 0, 0, 0, false),
            (Shape::Slope, 0, 0, 0, 0, false),
            (Shape::Brick, 7, 7, 0, 0, false),
            (Shape::Brick, 7, 1, 0, 0, true),
            (Shape::Tile, 6, 0, 0, 0, true),
            (Shape::Brick, 7, 0, 1, 0, true),
            (Shape::Brick, 7, 7, 0, 4, true),
            (Shape::Slope, 7, 7, 0, 0, true),
        ]
        .into_iter()
        .enumerate()
        {
            let p = Parameters {
                shape_type: shape as u8,
                opacity,
                transmission,
                metalness,
                emission,
                ..Parameters::new(1, 1, 0x3399ff)
            };
            let part = Placement {
                key: format!("part-{x}"),
                brick_id: BrickId::encode(p).unwrap().raw(),
                at: [x as i32, 0, 0],
                swing: 0,
            };
            page.part(part.at, &part, true).unwrap();
            if draw {
                expected.push((x as f32, -(128. + p.material_bits() as f32)));
            }
        }
        let data = page.finish(true).unwrap();
        let count = |offset| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
        assert_eq!(count(0), 1); // Only the visible slope needs a mesh.
        assert_eq!(count(8) as usize, expected.len());
        assert_eq!(count(12), 0); // No opaque greedy faces.
        assert_eq!(data.len(), 24 + expected.len() * 44);
        for (row, (x, material)) in data[24..].as_chunks::<44>().0.iter().zip(expected) {
            assert_eq!(f32::from_le_bytes(row[4..8].try_into().unwrap()), x);
            assert_eq!(
                f32::from_le_bytes(row[40..44].try_into().unwrap()),
                material
            );
        }
    }

    #[test]
    fn page_preserves_placed_parts_and_ground_across_negative_chunks() {
        let mut world = sample_world(42, crate::GENERATOR_VERSION);
        world.edit_terrain([-1, -1], 37).unwrap();
        world.place_structure([-1, -1], "cottage").unwrap();
        world.pave([-2, -1], [-2, -1], 27, Paving::Road).unwrap();
        world
            .place_building(Structure {
                template: None,
                id: "house".into(),
                plot: [-9, -9],
                elevation: 22,
                plan: Plan::default(),
            })
            .unwrap();
        let (count, ids, rows) = decode(&world, [-4, -4]);
        let total: usize = (-4..0)
            .flat_map(|x| (-4..0).map(move |z| [x, z]))
            .map(|c| world.chunk(c).unwrap().parts.len())
            .sum();
        assert_eq!(count as usize, total);
        assert_eq!(rows.iter().filter(|r| r[10] == 1.).count(), 1024);
        for p in [[-1, -1], [-2, -1], [-9, -9], [-8, -8], [-7, -7]] {
            let [u, v] = p.map(|a| ((32 + a) * 8) as f32);
            let col = world.column(p).unwrap();
            let parts = world.plot(p).unwrap().parts;
            let mut plot = rows
                .iter()
                .filter(|r| (u..u + 8.).contains(&r[1]) && (v..v + 8.).contains(&r[3]));
            let ground = plot.next().unwrap();
            assert_eq!(ground[5], (col.surface.elevation + 1) as f32 / 3.);
            let n = col.feature.unwrap().parts.len();
            let opaque = parts[parts.len() - n..]
                .iter()
                .filter(|p| design(p.brick_id).transmission != 7);
            assert_eq!(plot.clone().count(), opaque.clone().count());
            for (record, part) in plot.zip(opaque) {
                let [x, y, z] = part.at.map(|a| a as f32);
                let (posed, [dx, dz]) = part.posed();
                assert_eq!(record[1..4], [u + x + dx as f32, y / 3., v + z + dz as f32]);
                let d = design(posed);
                assert_eq!(record[7..10], linear(d.color));
                if matches!(
                    Shape::try_from(d.shape_type).unwrap(),
                    Shape::Brick | Shape::Tile
                ) {
                    assert_eq!(record[0], 0.);
                    let [w, h, l] = size(&d).map(|a| a as f32);
                    assert_eq!(record[4..7], [w, h / 3., l]);
                } else {
                    assert!(record[0] > 0.);
                    let id = ids[record[0] as usize - 1];
                    assert_eq!(design(id).shape_type, d.shape_type);
                    assert_eq!(id & 0x7ff, part.brick_id & 0x7ff);
                    assert_eq!(design(id).direction, d.direction);
                    assert_eq!(record[4..7], [1.; 3]);
                }
            }
        }
    }

    #[test]
    fn parallel_open_leaves_keep_their_own_handle_paint() {
        let building = frustum_architecture::generate(&Plan {
            door_layout: crate::DoorLayout::Double,
            handle_color: 1,
            right_door: Some(crate::DoorOverride {
                handle_color: 6,
                ..Default::default()
            }),
            ..Plan::default()
        })
        .unwrap();
        let mut page = Page::default();
        for leaf in building.parts.iter().filter(|p| p.swing != 0) {
            page.part(leaf.at, leaf, true).unwrap();
        }
        // Both point inward. Only the handle bits distinguish their mesh IDs.
        assert_eq!(page.ids.len(), 2);
        let mut ids = page.ids;
        ids.sort_unstable();
        assert_eq!(ids[0] ^ ids[1], (1 ^ 6) << 5);
        assert_eq!(design(ids[0]).handle_color, 1);
        assert_eq!(design(ids[1]).handle_color, 6);
    }

    fn authored_color(parts: &[Placement], key: &str) -> u32 {
        let part = parts.iter().find(|p| p.key == key).unwrap();
        design(part.brick_id).color
    }

    #[test]
    fn distant_pine_keeps_its_green_lower_branches() {
        // The last 2×2 trunk brick shares a tier with equal-sized pine fans.
        let world = sample_world(201, crate::GENERATOR_VERSION);
        let tree = world.pack().feature("tall-pine").unwrap();
        let pine = world.tree_tiers(tree);
        assert_eq!(pine[0].color, authored_color(tree.parts, "base"));
        assert_eq!(pine[1].color, authored_color(tree.parts, "tier-0-0/base"));
    }

    #[test]
    fn distant_snow_fir_uses_the_authored_mantle_after_merging_fans() {
        let mut world = sample_world(201, crate::GENERATOR_VERSION);
        world.edit_terrain([0, 0], 12).unwrap();
        world.place_structure([0, 0], "tall-snow-fir").unwrap();
        let tree = world.column([0, 0]).unwrap().feature.unwrap();
        let authored = world.pack().resolve(tree.id).unwrap();
        assert!(tree.parts.len() < authored.len());
        let cached = world.tree_tiers(tree);
        assert_eq!(cached[1].color, authored_color(authored, "tier-0-0/hood"));
        assert_eq!(cached[1].min, [0, 20, 0]);
        assert_eq!(cached[1].max, [8, 32, 8]);
        assert!(std::ptr::eq(cached, world.clone().tree_tiers(tree)));
    }

    #[test]
    fn merges_seeded_trees_and_keeps_water_at_zero() {
        let mut world = sample_world(26_289, 1);
        let trees = |world: &World| {
            decode(world, [-1, 0])
                .2
                .into_iter()
                .filter(|r| {
                    (56.0..64.0).contains(&r[1]) && (56.0..64.0).contains(&r[3]) && r[10] == 0.
                })
                .count()
        };
        let tree = world.column([-1, 7]).unwrap().feature.unwrap();
        assert_eq!(tree.id, "tall-oak");
        let n = tree.parts.len();
        assert_eq!(trees(&world), 5);
        world.place_structure([-1, 7], "tall-oak").unwrap();
        assert_eq!(trees(&world), n);
        let sea = sample_world(42, 1);
        let (_, _, rows) = decode(&sea, [0, 0]);
        assert_eq!(rows[0][1..7], [0., -1. / 3., 0., 8., 1. / 3., 8.]);
        let water = design(sea.column([0, 0]).unwrap().ground);
        assert_eq!(rows[0][7..10], linear(water.color).map(|c| c * 0.86));
    }

    #[test]
    fn limit_includes_the_design_table() {
        let mut page = Page {
            ids: vec![0; 8],
            records: vec![0; (MAX_PAGE_BYTES - 72) / 44 * 44],
            ..Page::default()
        };
        assert!(page.push(0, [0; 3], [1; 3], [0.; 3], 0.).is_err());
        page.ids.clear();
        page.push(0, [0; 3], [1; 3], [0.; 3], 0.).unwrap();
    }

    #[test]
    fn isolated_chamber_keeps_its_ceiling_in_a_distant_page() {
        let mut world = sample_world(201, crate::GENERATOR_VERSION);
        let mut column = crate::TerrainColumn::flat(crate::STREET_LEVEL);
        column.cavities.push(crate::Span {
            bottom: 30000,
            top: 30060,
        });
        world.edit_column([0, 0], column).unwrap();
        let (_, _, rows) = decode(&world, [0, 0]);
        assert!(rows.iter().any(|r| r[1] == 0.
            && r[3] == 0.
            && r[2] == crate::elevation(30060) as f32 / 3.
            && r[5] == (crate::STREET_LEVEL - 30060) as f32 / 3.));
    }

    #[test]
    fn distant_shore_keeps_packed_layers_over_an_excavated_foundation() {
        let mut world = sample_world(201, crate::GENERATOR_VERSION);
        let chunk = [1, -4];
        let shore = world.column([15, -30]).unwrap().shore.unwrap();
        let foundation = crate::absolute_y(shore.base()).unwrap();
        let plate = world
            .chunk(chunk)
            .unwrap()
            .brick_ids()
            .find(|b| b.anchor() == (126, 32744, -238))
            .unwrap();
        world.changes.removed.push(plate);
        assert!(
            world
                .mine_cell(126, u32::from(foundation - 1), -238)
                .unwrap()
                > 0
        );

        let (_, _, rows) = decode(&world, chunk);
        // The buried 2×8 plate spans two plots with another plate above.
        // Only the first plot's 8×8 support has been lowered.
        let filled = |z: f32, layer: u16| {
            let y = (crate::elevation(layer) as f32 + 0.5) / 3.;
            rows.iter().any(|r| {
                r[0] == 0.
                    && (r[1]..r[1] + r[4]).contains(&63.)
                    && (r[2]..r[2] + r[5]).contains(&y)
                    && (r[3]..r[3] + r[6]).contains(&z)
            })
        };
        assert!(!filled(19., foundation - 1));
        for z in [19., 25.] {
            assert!(!filled(z, 32744));
            assert!(filled(z, 32745));
            assert!(filled(z, 32746)); // natural water
        }
        let patch = world.meshed_brick_cell(chunk, 0).unwrap();
        let count = u32::from_le_bytes(patch[4..8].try_into().unwrap());
        assert_eq!(
            count as usize,
            world.chunk(chunk).unwrap().brick_ids().len()
        );
    }

    #[test]
    fn river_support_reaches_the_dry_cut_on_both_page_paths() {
        let mut world = sample_world(201, crate::GENERATOR_VERSION);
        let river = [0, 56];
        let depth = world.column(river).unwrap().basin.unwrap().depth;
        world.edit_terrain([1, 56], -600).unwrap();
        for compact in [false, true] {
            let bytes = world.build_page([0, 4], compact, None).unwrap();
            let start = (if compact { 16 } else { 8 })
                + 8 * u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
            let count = if compact {
                u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize
            } else {
                (bytes.len() - start) / 44
            };
            let rows = bytes[start..start + 44 * count].chunks_exact(44);
            assert!(rows.into_iter().any(|r| {
                let read = |n: usize| f32::from_le_bytes(r[n * 4..n * 4 + 4].try_into().unwrap());
                read(1) == 0.
                    && read(3) == 192.
                    && read(2) == -200.
                    && read(5) == (600 - depth) as f32 / 3.
                    && read(10) < -524288.
            }));
        }
    }

    #[test]
    fn clips_pages_at_the_signed_grid_limit() {
        let world = sample_world(42, crate::GENERATOR_VERSION);
        for (c, n) in [(i32::MIN / PLOTS, 1024), (i32::MAX / PLOTS, 64)] {
            let (_, _, rows) = decode(&world, [c, c]);
            assert_eq!(rows.iter().filter(|r| r[10] == 1.).count(), n);
        }
        assert!(world.brick_page([i32::MAX / PLOTS + 1, 0]).is_err());
    }
}
