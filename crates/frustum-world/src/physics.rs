//! World coordinates in studs. Query borrowed plot data directly so walking
//! never builds a chunk, expands a stack of ground bricks or generates a mesh.
use crate::{World, PLOT_STUDS};
use frustum_brick::{architecture::Piece, id::BrickId, Height, Shape};
use frustum_physics::{Collider, Player, Scene, RADIUS};

const SIDE: f64 = PLOT_STUDS as f64;
const EDGE: f64 = -(i32::MIN as f64) * SIDE;
const OVERHANG: f64 = 1.125; // Seated feet past the front of a 2 × 1 mounting grid.

fn body(id: u64, x: f64, layer: i32, z: f64) -> Collider {
    let brick = BrickId::try_from(id)
        .expect("validated pack ID")
        .brick()
        .expect("validated pack shape");
    let [w, d] = Piece::new([0; 3], brick).footprint().map(f64::from);
    let y = f64::from(layer) / 3.;
    if brick.shape == Shape::Minifigure {
        // Conservative bounds for all ID hair styles, in clockwise edge order
        // starting at −X. A single rotation also handles the seated pose.
        let seated = brick.figure.pose.left_leg == 90;
        let front = if seated { OVERHANG } else { 0.43 };
        let mut extra = [0.61, 0.43, 0.61, front];
        extra.rotate_right(usize::from(brick.direction));
        let height = if seated { 5.05 } else { 6.18 };
        return Collider::solid(
            [x - extra[0], y, z - extra[1]],
            [x + w + extra[2], y + height, z + d + extra[3]],
        );
    }
    let layers = if brick.height == Height::Full { 4 } else { 1 };
    Collider::solid([x, y, z], [x + w, f64::from(layer + layers) / 3., z + d])
}

impl Scene for World {
    fn current(&self, xz: [f64; 2]) -> [f64; 2] {
        let plot = xz.map(|s| (s / SIDE).floor() as i32);
        let column = self
            .column(plot)
            .expect("validated world biome and feature");
        let river = match &column.shore {
            Some(shore) => shore.kind == "river" && shore.height_at(xz) < 0,
            None => column.surface.water == Some("river"),
        };
        if river {
            crate::terrain::water_profile(self.generator, plot, "river").current
        } else {
            [0.; 2]
        }
    }

    /// Local collision queries only. Oversized requests fail closed as solid,
    /// as do the outer edges of the signed plot grid.
    fn visit(&self, min: [f64; 2], max: [f64; 2], emit: &mut dyn FnMut(Collider)) {
        let [x0, z0] = min.map(|v| (((v - OVERHANG) / SIDE).ceil() - 1.) as i64);
        let [x1, z1] = max.map(|v| ((v + OVERHANG) / SIDE).floor() as i64);
        let wall = |x, z, u, v| Collider::solid([x, -EDGE, z], [u, EDGE, v]);
        if x1.abs_diff(x0) >= 128 || z1.abs_diff(z0) >= 128 {
            emit(wall(min[0], min[1], max[0], max[1]));
            return;
        }
        let mut visible = |c: Collider| {
            if c.max[0] >= min[0] && c.min[0] <= max[0] && c.max[2] >= min[1] && c.min[2] <= max[1]
            {
                emit(c);
            }
        };
        for j in z0..=z1 {
            for i in x0..=x1 {
                let [x, z] = [i, j].map(|n| n as f64 * SIDE);
                let [Ok(px), Ok(pz)] = [i, j].map(i32::try_from) else {
                    visible(wall(x, z, x + SIDE, z + SIDE));
                    continue;
                };
                let column = self
                    .column([px, pz])
                    .expect("validated world biome and feature");
                let mut ground = |x: f64, z: f64, side: f64, top: i32| {
                    let floor = f64::from(top) / 3.;
                    // Seal the sides of each column below the deepest adjacent bed.
                    visible(Collider::solid(
                        [x, f64::from(crate::BEDROCK) / 3., z],
                        [x + side, floor, z + side],
                    ));
                    if top < 0 {
                        visible(Collider::water([x, floor, z], [x + side, 0., z + side]));
                    }
                };
                if let Some(shore) = &column.shore {
                    for [dx, top, dz] in shore.cells() {
                        ground(x + f64::from(dx), z + f64::from(dz), 2., top);
                    }
                    continue;
                }
                let top = column.floor();
                ground(x, z, SIDE, top);
                if let Some(feature) = column.feature {
                    let [ox, oz] = feature.offset;
                    for p in feature.parts {
                        let [dx, dy, dz] = p.at;
                        visible(body(
                            p.brick_id,
                            x + f64::from(ox + dx),
                            top + dy,
                            z + f64::from(oz + dz),
                        ));
                    }
                }
            }
        }
    }
}

impl World {
    /// Find a nearby dry start in absolute X/Z studs. Search up to 128 plots
    /// outward, with at most 4,096 clearance tests. Keep the entire footprint
    /// on a single plot and prefer the nearest safe candidate to `near`.
    pub fn spawn_player(&self, near: [f64; 2]) -> Result<Player, String> {
        if !near.into_iter().all(|v| (-EDGE..EDGE).contains(&v)) {
            return Err("Spawn point outside the signed plot grid".into());
        }
        let [cx, cz] = near.map(|v| (v / SIDE).floor() as i64);
        let mut best = None;
        let mut distance = f64::INFINITY;
        let mut attempts = 4096;
        'rings: for r in 0i64..=128 {
            for dz in -r..=r {
                // Top and bottom rows in full, just the two sides in between.
                let step = if dz.abs() == r { 1 } else { 2 * r };
                for dx in (-r..=r).step_by(step as usize) {
                    let [Ok(px), Ok(pz)] = [cx + dx, cz + dz].map(i32::try_from) else {
                        continue;
                    };
                    let surface = self.sample([px, pz]);
                    if surface.water.is_some() {
                        continue;
                    }
                    // Project onto the safe interior, then try alternatives
                    // around obstacles. Allow a little room for swinging arms.
                    let candidates = |plot: i32, target: f64| {
                        let start = f64::from(plot) * SIDE;
                        let lo = start + RADIUS + 0.25;
                        let hi = start + SIDE - RADIUS - 0.25;
                        [target.clamp(lo, hi), lo, start + SIDE / 2., hi]
                    };
                    let indoors =
                        self.lots.contains_key(&[px, pz]) || self.home_at([px, pz]).is_some();
                    let floor = if indoors {
                        4 // Every building has a Full foundation.
                    } else if self.edit([px, pz]).is_some_and(|e| e.paving.is_some()) {
                        1
                    } else {
                        0
                    };
                    let y = f64::from(surface.elevation + floor) / 3.;
                    for x in candidates(px, near[0]) {
                        for z in candidates(pz, near[1]) {
                            let d = (x - near[0]).powi(2) + (z - near[1]).powi(2);
                            // Keep the respawn point clear of either door position.
                            if d >= distance || (indoors && self.nearby_door([x, y, z]).is_some()) {
                                continue;
                            }
                            if let Ok(player) = Player::spawn(self, [x, y, z]) {
                                best = Some(player);
                                distance = d;
                            }
                            attempts -= 1;
                            if attempts == 0 {
                                break 'rings;
                            }
                        }
                    }
                }
            }
            // No plot beyond this ring can be closer.
            if (r as f64 * SIDE).powi(2) >= distance {
                break;
            }
        }
        best.ok_or_else(|| "No clear dry spawn found nearby".into())
    }
}
