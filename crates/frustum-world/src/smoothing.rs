//! A shared 2-stud height field for rendering, mining and walking. Only the
//! initial targets use local interpolation. Neighbouring plots then constrain
//! each other's heights, even across a streaming boundary.
use crate::{chunk_of, grid::COMPACT_ELEVATION, Column, Shore, World, PLOTS};
use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Feature, TerrainSmoothing};
use std::{collections::BTreeMap, sync::Mutex};

const SIDE: usize = PLOTS as usize;
type Heights = [i32; 16];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Patch {
    heights: Heights,
    mount: Option<i32>,
}

// This cache belongs to one generator and pack. Survey only natural terrain:
// player edits and the order in which chunks arrive must not move any bricks.
#[derive(Debug, Default)]
pub(super) struct Cache(Mutex<BTreeMap<[i32; 2], Vec<Patch>>>);

impl World {
    pub(super) fn terraces(&self, plot: [i32; 2], col: &mut Column<'_>) -> Result<(), String> {
        let settings = self
            .pack
            .biome(col.surface.biome)
            .unwrap()
            .terrain_smoothing;
        if !settings.enabled || settings.min_plate_size == 8 || col.surface.elevation <= 0 {
            return Ok(());
        }
        let chunk = chunk_of(plot);
        let [x, z] = plot.map(|p| p.rem_euclid(PLOTS) as usize);
        let index = z * SIDE + x;
        let cached = self
            .slopes
            .0
            .lock()
            .unwrap()
            .get(&chunk)
            .map(|patches| patches[index]);
        let patch = if let Some(patch) = cached {
            patch
        } else {
            let patches = self.solve_slopes(chunk)?;
            let patch = patches[index];
            let mut cache = self.slopes.0.lock().unwrap();
            if cache.len() >= 256 {
                // Evict from the far end even when travelling west.
                if cache.first_key_value().unwrap().0[0].abs_diff(chunk[0])
                    < cache.last_key_value().unwrap().0[0].abs_diff(chunk[0])
                {
                    cache.pop_last();
                } else {
                    cache.pop_first();
                }
            }
            cache.insert(chunk, patches);
            patch
        };
        let heights = patch.heights;
        if heights[0] == 0 {
            return Ok(());
        }
        if let Some(y) = patch.mount {
            col.feature_y = y;
        }
        // Preserve the coarse sample for surveys. A whole plot may have
        // moved, in which case it still needs a single resolved top plate.
        if heights != [col.surface.elevation; 16] {
            col.shore = Some(Shore {
                kind: "terrain",
                heights,
                water: 0,
                smoothing: Some(settings),
                finish: Some(col.ground_tone(self.seed(), plot)?),
            });
        }
        Ok(())
    }

    fn solve_slopes(&self, chunk: [i32; 2]) -> Result<Vec<Patch>, String> {
        let origin = crate::origin(chunk)?;
        let mut margin = 4;
        loop {
            let side = SIDE + 2 * margin;
            let mut field = Field::new(self, origin, side, margin)?;
            field.relax();
            let result = field.interior(margin);
            // Even the lowest possible terrain outside the window must not
            // affect the answer. If it can, repeat with more real neighbours.
            // Every plot crossing costs at least one Quad, so this terminates
            // even for an uninterrupted chain of level plant bases.
            field.lower_border();
            field.relax();
            if result == field.interior(margin) {
                return Ok(result);
            }
            margin *= 2;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Cell {
    height: i32,
    step: i32,
    size: usize,
    clearance: i32,
}

struct Field {
    width: usize,
    cells: Vec<Cell>,
    // Bucketed shortest paths. Heights only decrease, and an edge costs
    // either zero (one plate), a step, or a plant's clearance above its base.
    queue: Vec<Vec<usize>>,
}

impl Field {
    fn new(world: &World, origin: [i32; 2], side: usize, margin: usize) -> Result<Self, String> {
        // One extra ring supplies the same interpolation samples at every scale.
        let stride = side + 2;
        let position = |x: usize, z: usize| {
            let coord = |n: i32, i: usize| n.saturating_add(i as i32 - margin as i32 - 1);
            [coord(origin[0], x), coord(origin[1], z)]
        };
        let samples: Vec<_> = (0..stride * stride)
            .map(|i| world.generated_surface(position(i % stride, i / stride)))
            .collect();
        // A zero-height sentinel ring and inactive cells never enter the queue.
        let width = side * 4 + 2;
        let mut field = Self {
            width,
            cells: vec![Cell::default(); width * width],
            queue: vec![Vec::new(); COMPACT_ELEVATION as usize + 1],
        };
        for z in 0..side {
            for x in 0..side {
                let p = position(x + 1, z + 1);
                let surface = samples[(z + 1) * stride + x + 1];
                let settings = world.pack.biome(surface.biome).unwrap().terrain_smoothing;
                if !settings.enabled
                    || settings.min_plate_size == 8
                    || surface.needs_profile()
                    || surface.water.is_some()
                    || surface.surface_id.is_some()
                {
                    continue;
                }
                let mut h = [surface.elevation; 9];
                let mut spring = false;
                for (i, y) in h.iter_mut().enumerate() {
                    let u = x + i % 3;
                    let v = z + i / 3;
                    let other = samples[v * stride + u];
                    if other.water == Some("river") {
                        let q = position(u, v);
                        spring |= crate::terrain::waterfall(world.generator, q, &world.pack)
                            == Some([p[0] - q[0], p[1] - q[1]]);
                    } else if other.water.is_none() && !other.needs_profile() {
                        *y = other.elevation;
                    }
                }
                if spring {
                    continue;
                }
                let feature = world
                    .natural(p, surface)?
                    .0
                    .feature
                    .filter(|f| !world.is_large_template(f.id));
                let step = i32::from(settings.max_step_height);
                let low = *h.iter().min().unwrap();
                let high = *h.iter().max().unwrap();
                let mut grid = settings;
                if feature.is_none() && (high - h[4]).max(h[4] - low) <= 2 * step {
                    grid.min_plate_size = 4;
                }
                let mut heights = if high - low <= step {
                    [h[4]; 16]
                } else {
                    interpolate(h, grid)
                };
                let clearance = if let Some(f) = feature {
                    fit_base(&mut heights, settings, f, h[4])
                } else {
                    [i32::MAX; 16]
                };
                let size = usize::from(settings.min_plate_size / 2);
                for (i, height) in heights.into_iter().enumerate() {
                    let index = (1 + 4 * z + i / 4) * width + 1 + 4 * x + i % 4;
                    field.cells[index] = Cell {
                        height,
                        step,
                        size,
                        clearance: clearance[i / 4 / size * 4 + i % 4 / size],
                    };
                    field.queue[height as usize].push(index);
                }
            }
        }
        Ok(field)
    }

    fn lower(&mut self, i: usize, h: i32) {
        if h < self.cells[i].height {
            self.cells[i].height = h;
            self.queue[h as usize].push(i);
        }
    }

    fn lower_border(&mut self) {
        let w = self.width;
        for i in 1..w - 1 {
            for j in [w + i, (w - 2) * w + i, i * w + 1, i * w + w - 2] {
                self.lower(j, 1);
            }
        }
    }

    fn relax(&mut self) {
        let w = self.width;
        for h in 1..self.queue.len() {
            while let Some(i) = self.queue[h].pop() {
                let cell = self.cells[i];
                if cell.height != h as i32 {
                    continue;
                }
                let x = i % w - 1;
                let z = i / w - 1;
                for (j, edge) in [(i - 1, x), (i + 1, x + 1), (i - w, z), (i + w, z + 1)] {
                    // A 4-stud plate links its four cells at zero cost. At a
                    // biome edge the tighter of the two limits wins.
                    let step = if edge % cell.size == 0 {
                        cell.step.min(self.cells[j].step)
                    } else {
                        0
                    };
                    self.lower(j, cell.height + step);
                }
                if cell.clearance == 0 {
                    let start = i - x % 4 - z % 4 * w;
                    for k in 0..16 {
                        let j = start + k / 4 * w + k % 4;
                        self.lower(j, cell.height.saturating_add(self.cells[j].clearance));
                    }
                }
            }
        }
    }

    fn interior(&self, margin: usize) -> Vec<Patch> {
        (0..SIDE * SIDE)
            .map(|p| {
                let mut mount = None;
                let heights = std::array::from_fn(|i| {
                    let x = 1 + (margin + p % SIDE) * 4 + i % 4;
                    let z = 1 + (margin + p / SIDE) * 4 + i / 4;
                    let cell = self.cells[z * self.width + x];
                    if cell.clearance == 0 {
                        mount = Some(cell.height);
                    }
                    cell.height
                });
                Patch { heights, mount }
            })
            .collect()
    }
}

// Start with level roots. If a neighbour later lowers a root cell, relax()
// lowers the whole base and keeps the clearance below overhanging parts.
fn fit_base(
    heights: &mut [i32; 16],
    settings: TerrainSmoothing,
    feature: Feature<'_>,
    mount: i32,
) -> Heights {
    let size = i32::from(settings.min_plate_size);
    let step = i32::from(settings.max_step_height);
    let mut clearance = [i32::MAX; 16];
    let [ox, oz] = feature.offset;
    for part in feature.parts {
        let [x, y, z] = part.at;
        if y >= 6 * step {
            continue;
        }
        let brick = BrickId::try_from(part.brick_id).unwrap().brick().unwrap();
        let [w, d] = Piece::new(part.at, brick).footprint();
        for row in (oz + z) / size..=(oz + z + d - 1) / size {
            for col in (ox + x) / size..=(ox + x + w - 1) / size {
                let cell = &mut clearance[(row * 4 + col) as usize];
                *cell = (*cell).min(y);
            }
        }
    }
    // A bound at one cell relaxes by one step per grid edge. Applying
    // these bounds to the whole slope preserves the step limit in both axes.
    for (i, bottom) in clearance.iter().copied().enumerate() {
        if bottom == i32::MAX {
            continue;
        }
        for (j, h) in heights.iter_mut().enumerate() {
            let dx = (j as i32 % 4 * 2 / size - i as i32 % 4).abs();
            let dz = (j as i32 / 4 * 2 / size - i as i32 / 4).abs();
            let rise = step * (dx + dz);
            *h = (*h).min(mount + bottom + rise);
            if bottom == 0 {
                *h = (*h).max(mount - rise);
            }
        }
    }
    clearance
}

fn interpolate(mut h: [i32; 9], settings: TerrainSmoothing) -> [i32; 16] {
    let n = 8 / i32::from(settings.min_plate_size);
    let rise = n * i32::from(settings.max_step_height);
    // Bound each edge of the sample lattice before interpolation. A corner
    // must satisfy both incident edges. Their intervals overlap at h[4].
    for i in [1, 3, 5, 7] {
        h[i] = h[i].clamp(h[4] - rise, h[4] + rise);
    }
    for (i, a, b) in [(0, 1, 3), (2, 1, 5), (6, 3, 7), (8, 5, 7)] {
        h[i] = h[i].clamp(h[a].max(h[b]) - rise, h[a].min(h[b]) + rise);
    }
    // Bilinear interpolation at plate centres. Keep the denominator until
    // the final rounding so the rise limit holds on both axes.
    let scale = 2 * n;
    let offset = |cell| 2 * (cell * n / 4) + 1 - n;
    std::array::from_fn(|i| {
        let x: i32 = offset(i as i32 % 4);
        let z: i32 = offset(i as i32 / 4);
        let a = 4 + x.signum();
        let b = 4 + 3 * z.signum();
        let blend = |p, q, d: i32| p * (scale - d.abs()) + q * d.abs();
        let near = blend(h[4], h[a as usize], x);
        let far = blend(h[b as usize], h[(a + b - 4) as usize], x);
        (blend(near, far, z) + scale * scale / 2) / (scale * scale)
    })
}
