//! World coordinates in studs. Query borrowed plot data directly so walking
//! never builds a chunk, expands a stack of ground bricks or generates a mesh.
use crate::{homestead, World, PLOT_STUDS};
use frustum_brick::{
    architecture::Piece, id::BrickId, Brick, Incline, Shape, DEFAULT_STUD_HEIGHT, DOOR_HEIGHT,
};
use frustum_content::Placement;
use frustum_physics::{Collider, Player, Scene, Uphill};

const SIDE: f64 = PLOT_STUDS as f64;
const EDGE: f64 = -(i32::MIN as f64) * SIDE;
const SPAWN_MARGIN: f64 = 1.75; // Leave room for both arms at a new or restored spawn.

// An outward leaf extends 4 - .15 studs from a pivot 1.5 studs
// behind the lot boundary. Keep it collidable from the approach as well.
const QUERY_MARGIN: f64 = 2.35;
const OVERHANG: f64 = 1.125; // Seated feet past the front of a 2 × 1 mounting grid.

#[derive(Clone, Copy)]
pub(super) enum Query<'a> {
    Solids,
    // Source volumes and solid geometry only. Flow must not feed itself.
    #[cfg(not(target_arch = "wasm32"))]
    Sources,
    // Preserve ownership through the same query used for walking, including
    // swung doors and fragments whose mounting plot is outside the ray.
    Pick(&'a dyn Fn(Collider, crate::WorldBrickId)),
    Player,
    Door {
        id: &'a str,
        sill: i32,
    },
}

impl Query<'_> {
    // Studs are shorter than a Quad. Only decks level with the sill can
    // catch a moving panel without their solid body already blocking it.
    fn check_studs(self, top: i32) -> bool {
        matches!(self, Self::Door { sill, .. } if top == sill)
    }
}

// Use the square base of each tapered stud. A corner can catch the leaf
// even when the centre misses it. Positions are relative to the turned deck.
fn studs(brick: &Brick, x: f64, y: f64, z: f64, emit: &mut impl FnMut(Collider, Option<Uphill>)) {
    let d = brick.dimensions;
    let half = d.base_size / (2. * d.pitch);
    let tip = y + d.stud_height / d.pitch;
    for i in 0..brick.studs_x {
        for j in 0..brick.studs_z {
            if !brick.has_stud(i, j) {
                continue;
            }
            let (dx, dz) = brick.rotate_cell(i32::from(i), i32::from(j));
            let u = x + f64::from(dx) + 0.5;
            let v = z + f64::from(dz) + 0.5;
            emit(
                Collider::solid([u - half, y, v - half], [u + half, tip, v + half]),
                None,
            );
        }
    }
}

// A leaf sweeps the same arc at every height. Project only material in its
// vertical span onto the ground. A sloping body needs at most two rectangles.
fn door_obstacle(
    brick: &Brick,
    bounds: Collider,
    sill: i32,
    emit: &mut impl FnMut(Collider, Option<Uphill>),
) {
    let bottom = f64::from(sill) / 3.;
    let top = f64::from(sill + DOOR_HEIGHT - 1) / 3.;
    if bounds.max[1] <= bottom || bounds.min[1] >= top {
        return;
    }
    let Some(slope) = brick.slope_profile() else {
        return emit(bounds, None);
    };

    // Measure the required thickness from the flat face. For an inverted
    // part the top of the door can pass under the sloping underside.
    let thickness = if slope.inverted {
        bounds.max[1] - top
    } else {
        bottom - bounds.min[1]
    };
    let d = brick.dimensions;
    let gap = d.clearance / (2. * d.pitch);
    let rise = (thickness - slope.toe / d.pitch).max(0.);
    let cut = |axis: Incline| gap + rise / axis.grade;
    // Insets from local −X, −Z, +X and +Z rotate with the brick.
    let mut section = |mut inset: [f64; 4]| {
        inset.rotate_right(usize::from(brick.direction));
        let mut c = bounds;
        c.min[0] += inset[0];
        c.min[2] += inset[1];
        c.max[0] -= inset[2];
        c.max[2] -= inset[3];
        emit(c, None);
    };
    let z = cut(slope.z);
    match slope.x {
        Some(x) if slope.convex => section([cut(x), z, gap, gap]),
        Some(x) => {
            // Either arm of the valley can reach the panel.
            section([cut(x), gap, gap, gap]);
            section([gap, z, gap, gap]);
        }
        None if brick.shape == Shape::RidgeTile => section([gap, z, gap, z]),
        None => section([gap, z, gap, gap]),
    }
}

// A flat connector grid has a central stud if it has any, including on
// round parts. Fully transmissive rectangular panes render as smooth boxes.
fn studded_deck(id: BrickId, brick: &Brick) -> bool {
    brick.has_stud(brick.studs_x / 2, brick.studs_z / 2)
        && !(brick.shape == Shape::Brick && id.decode().transmission == 7)
}

// Split the upper surface into the same inclined faces and level rear
// rows as the mesh. The controller takes the highest point reached by
// the circular footprint, so two overlapping ramps form an inner valley.
pub(super) fn player_ramp(
    brick: &Brick,
    bounds: Collider,
    emit: &mut impl FnMut(Collider, Option<Uphill>),
) {
    let slope = brick.slope_profile().expect("inclined surface");
    let d = brick.dimensions;
    let gap = d.clearance / (2. * d.pitch);
    let extent = |n: u8| (f64::from(n) * d.pitch - d.clearance) / d.pitch;
    let (w, depth) = (extent(brick.studs_x), extent(brick.studs_z));
    let toe = bounds.min[1] + slope.toe / d.pitch;
    let mut base = bounds;
    for axis in [0, 2] {
        base.min[axis] += gap;
        base.max[axis] -= gap;
    }
    base.max[1] = toe;
    emit(base, None);

    let turn = usize::from(brick.direction);
    let directions = [Uphill::South, Uphill::West, Uphill::North, Uphill::East];
    let up_z = directions[turn];
    let up_x = directions[(turn + 3) % 4];
    let mut face = |x0: f64, z0: f64, x1: f64, z1: f64, uphill: Option<Uphill>| {
        // A one-stud run has no flat row beyond its crest.
        if x0 >= x1 || z0 >= z1 {
            return;
        }
        let mut inset = [x0, z0, w - x1, depth - z1];
        inset.rotate_right(turn);
        let min = [base.min[0] + inset[0], toe, base.min[2] + inset[1]];
        let max = [
            base.max[0] - inset[2],
            bounds.max[1],
            base.max[2] - inset[3],
        ];
        let mut face = Collider::solid(min, max);
        // Only the flat rear row or corner of a slope carries studs.
        if uphill.is_none() {
            face.sole_lift = DEFAULT_STUD_HEIGHT;
        }
        emit(face, uphill);
    };
    let z = slope.z.run / d.pitch;
    if let Some(x) = slope.x.filter(|_| slope.convex) {
        let x = x.run / d.pitch;
        let corner = Uphill::Corner {
            east: turn == 0 || turn == 3,
            south: turn < 2,
        };
        face(0., 0., x, z, Some(corner));
        face(x, 0., w, z, Some(up_z));
        face(0., z, x, depth, Some(up_x));
        face(x, z, w, depth, None);
    } else {
        face(0., 0., w, z, Some(up_z));
        let back = (brick.shape == Shape::RidgeTile).then_some(directions[(turn + 2) % 4]);
        face(0., z, w, depth, back);
        if let Some(x) = slope.x {
            let x = x.run / d.pitch;
            face(0., 0., x, z, Some(up_x));
            face(x, 0., w, z, None);
        }
    }
}

pub(super) fn door_body(part: &Placement, x: f64, layer: i32, z: f64) -> Collider {
    let (lo, hi) = part.door_bounds().expect("valid door");
    let translate = |[u, h, v]: [f64; 3]| [x + u, f64::from(layer) / 3. + h, z + v];
    Collider::solid(translate(lo), translate(hi))
}

fn body(part: &Placement, brick: Brick, x: f64, layer: i32, z: f64) -> Collider {
    if brick.shape == Shape::Door {
        return door_body(part, x, layer, z);
    }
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
    let top = f64::from(layer + brick.height_layers()) / 3.;
    Collider::solid([x, y, z], [x + w, top, z + d])
}

impl Scene for World {
    fn vertical_limits(&self) -> [f64; 2] {
        [crate::BEDROCK, crate::SKY_LIMIT].map(|y| f64::from(crate::elevation(y)) / 3.)
    }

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
        self.contacts(min, max, Query::Solids, &mut |c, _| emit(c));
    }

    fn visit_player(
        &self,
        min: [f64; 2],
        max: [f64; 2],
        emit: &mut dyn FnMut(Collider, Option<Uphill>),
    ) {
        self.contacts(min, max, Query::Player, emit);
    }
}

impl World {
    // Architecture splits every course at plot boundaries. Reassemble the
    // continuous stair surface from the plan without expanding a building.
    fn flights(&self, feature: &str, coord: [i32; 2], top: i32) -> [Option<(Collider, Uphill)>; 2] {
        let mut flights = [None; 2];
        let Some(id) = feature.strip_prefix(homestead::NATURAL) else {
            return flights;
        };
        let building = if id.is_empty() {
            self.home_at(coord)
                .filter(|h| h.procedural(&self.pack))
                .map(|h| (h.plot, h.plan()))
        } else {
            self.structure(id)
                .filter(|b| b.procedural(&self.pack))
                .map(|b| (b.plot, b.plan.clone()))
        };
        let Some((plot, plan)) = building else {
            return flights;
        };
        let [u, v] = plot.map(|p| f64::from(p) * SIDE);
        let point =
            |[a, h, b]: [i32; 3]| [u + f64::from(a), f64::from(top + h) / 3., v + f64::from(b)];
        for (slot, f) in flights.iter_mut().zip(plan.flights()) {
            let mut bounds = Collider::solid(point(f.min), point(f.max));
            // The continuous flight replaces studded brick and Quad treads.
            bounds.sole_lift = DEFAULT_STUD_HEIGHT;
            let uphill = [Uphill::North, Uphill::East, Uphill::South, Uphill::West]
                [usize::from(f.direction)];
            // Do not bridge a missing stair with the smooth ramp collider.
            if !self.changes.removed.iter().any(|id| {
                let y = f64::from(crate::elevation(id.y as u16)) / 3.;
                (bounds.min[1]..bounds.max[1]).contains(&y)
                    && (bounds.min[0]..bounds.max[0]).contains(&(id.x as f64))
                    && (bounds.min[2]..bounds.max[2]).contains(&(id.z as f64))
            }) {
                *slot = Some((bounds, uphill));
            }
        }
        flights
    }

    pub(super) fn contacts(
        &self,
        min: [f64; 2],
        max: [f64; 2],
        query: Query,
        emit: &mut dyn FnMut(Collider, Option<Uphill>),
    ) {
        // Generated buildings start closed or open inward. Only saved plans can project
        // past the usual overhang, so avoid sampling more terrain in open land.
        let margin = if self.lots.is_empty() {
            OVERHANG
        } else {
            QUERY_MARGIN
        };
        let [x0, z0] = min.map(|v| (((v - margin) / SIDE).ceil() - 1.) as i64);
        let [x1, z1] = max.map(|v| ((v + margin) / SIDE).floor() as i64);
        let wall = |x, z, u, v| Collider::solid([x, -EDGE, z], [u, EDGE, v]);
        if x1.abs_diff(x0) >= 128 || z1.abs_diff(z0) >= 128 {
            emit(wall(min[0], min[1], max[0], max[1]), None);
            return;
        }
        let overlaps = |c: Collider| {
            c.max[0] >= min[0] && c.min[0] <= max[0] && c.max[2] >= min[1] && c.min[2] <= max[1]
        };
        let mut visible = |c: Collider, uphill: Option<Uphill>| {
            if overlaps(c) {
                emit(c, uphill);
            }
        };
        let mut packed_shores = std::collections::BTreeSet::new();
        for j in z0..=z1 {
            for i in x0..=x1 {
                let [x, z] = [i, j].map(|n| n as f64 * SIDE);
                let [Ok(px), Ok(pz)] = [i, j].map(i32::try_from) else {
                    visible(wall(x, z, x + SIDE, z + SIDE), None);
                    continue;
                };
                if (x + SIDE + OVERHANG < min[0]
                    || x - OVERHANG > max[0]
                    || z + SIDE + OVERHANG < min[1]
                    || z - OVERHANG > max[1])
                    && !self.lots.contains_key(&[px, pz])
                {
                    continue;
                }
                if let Query::Door { id, .. } = query {
                    if self.lots.get(&[px, pz]).is_some_and(|lot| lot.id() == id) {
                        continue;
                    }
                }
                // Packed shore contacts below already supply the exact solids.
                let column = self
                    .unpacked_column([px, pz])
                    .expect("validated world biome and feature");
                let flow = match query {
                    #[cfg(not(target_arch = "wasm32"))]
                    Query::Sources => None,
                    _ => self.flow.get(&[px, pz]),
                };
                if let Some(spans) = flow {
                    for dz in (0..8).step_by(2) {
                        for dx in (0..8).step_by(2) {
                            let (u, v) = (x + f64::from(dx), z + f64::from(dz));
                            if u + 2. < min[0] || u > max[0] || v + 2. < min[1] || v > max[1] {
                                continue;
                            }
                            let mut profile = column.terrain_at([dx, dz]).into_owned();
                            profile.add_flow(spans, [u as i64, v as i64]);
                            for s in profile.water {
                                visible(
                                    Collider::water(
                                        [u, f64::from(crate::elevation(s.bottom)) / 3., v],
                                        [u + 2., f64::from(crate::elevation(s.top)) / 3., v + 2.],
                                    ),
                                    None,
                                );
                            }
                        }
                    }
                }
                let mut ground = |x: f64, z: f64, cells: u8, bottom: i32, top: i32, wet: bool| {
                    let side = f64::from(cells);
                    let floor = f64::from(top) / 3.;

                    let mut bed = Collider::solid(
                        [x, f64::from(bottom) / 3., z],
                        [x + side, floor, z + side],
                    );
                    if matches!(query, Query::Player) {
                        bed.sole_lift = DEFAULT_STUD_HEIGHT;
                    }
                    visible(bed, None);
                    if query.check_studs(top) {
                        // Ground and shoreline cells have full stud grids.
                        studs(&Brick::new(cells, cells), x, floor, z, &mut visible);
                    }
                    if flow.is_none() && wet && top < 0 {
                        visible(
                            Collider::water([x, floor, z], [x + side, 0., z + side]),
                            None,
                        );
                    }
                };
                let base = crate::elevation(crate::BEDROCK);
                if let Some(shore) = &column.shore {
                    let chunk = crate::chunk_of([px, pz]);
                    if column.profile.is_none()
                        && !matches!(query, Query::Pick(_))
                        && !self.removed_in(chunk, crate::STUDS)
                    {
                        for [dx, top, dz] in shore.cells() {
                            ground(x + f64::from(dx), z + f64::from(dz), 2, base, top, true);
                        }
                    } else {
                        // Packed courses may extend across plot boundaries. Emit
                        // them once, even when only their far end touches the query.
                        if let Some(foundation) = column.profile.as_deref() {
                            if !foundation.is_solid(crate::BEDROCK) {
                                ground(x, z, 8, base - 1, base, false);
                            }
                            for s in foundation.solids() {
                                ground(
                                    x,
                                    z,
                                    8,
                                    crate::elevation(s.bottom),
                                    crate::elevation(s.top),
                                    false,
                                );
                            }
                        } else {
                            ground(x, z, 8, base, shore.base(), false);
                        }
                        for [dx, top, dz] in shore.cells() {
                            if flow.is_none() && top < 0 {
                                let (u, v) = (x + f64::from(dx), z + f64::from(dz));
                                visible(
                                    Collider::water(
                                        [u, f64::from(top) / 3., v],
                                        [u + 2., 0., v + 2.],
                                    ),
                                    None,
                                );
                            }
                        }
                        if packed_shores.insert(chunk) {
                            for id in self.shore_contacts(chunk).layers.bricks() {
                                let brick =
                                    BrickId::try_from(id.brick_id).unwrap().brick().unwrap();
                                let [w, d] = Piece::new([0; 3], brick).footprint().map(f64::from);
                                let h = crate::elevation(id.y as u16);
                                let (u, v) = (id.x as f64, id.z as f64);
                                let mut c = Collider::solid(
                                    [u, f64::from(h) / 3., v],
                                    [u + w, f64::from(h + brick.height_layers()) / 3., v + d],
                                );
                                if !overlaps(c) {
                                    continue;
                                }
                                if let Query::Pick(pick) = query {
                                    pick(c, id);
                                    continue;
                                }
                                if matches!(query, Query::Player) {
                                    c.sole_lift = DEFAULT_STUD_HEIGHT;
                                }
                                if query.check_studs(h + brick.height_layers()) {
                                    studs(&brick, u, c.max[1], v, &mut visible);
                                }
                                visible(c, None);
                            }
                        }
                    }
                } else if let Some(profile) = column.profile.as_deref() {
                    if !profile.is_solid(crate::BEDROCK) {
                        ground(x, z, PLOT_STUDS as u8, base - 1, base, false);
                    }
                    for span in profile.solids() {
                        ground(
                            x,
                            z,
                            PLOT_STUDS as u8,
                            crate::elevation(span.bottom),
                            crate::elevation(span.top),
                            false,
                        );
                    }
                    for water in profile.water.iter().filter(|_| flow.is_none()) {
                        visible(
                            Collider::water(
                                [x, f64::from(crate::elevation(water.bottom)) / 3., z],
                                [
                                    x + SIDE,
                                    f64::from(crate::elevation(water.top)) / 3.,
                                    z + SIDE,
                                ],
                            ),
                            None,
                        );
                    }
                } else {
                    ground(
                        x,
                        z,
                        PLOT_STUDS as u8,
                        base,
                        column.floor(),
                        column.basin.is_some(),
                    );
                }
                let top = column.feature_y;
                let modified = self.removed_in([px, pz], PLOT_STUDS);
                // The pack guarantees a complete, level Quad deck. Use one
                // continuous contact for movement, including across tile seams.
                if let Some(id) = column
                    .surface
                    .surface_id
                    .filter(|_| !modified && matches!(query, Query::Player))
                {
                    let mut deck = Collider::solid(
                        [x, f64::from(top) / 3., z],
                        [x + SIDE, f64::from(top + 1) / 3., z + SIDE],
                    );
                    let surface = self.pack.surface(id).expect("validated surface");
                    deck.damage_per_second = surface.damage_per_second;
                    deck.blocks_spawn = !surface.allow_spawn;
                    visible(deck, None);
                    continue;
                }
                if let Some(feature) = column.feature() {
                    let [ox, oz] = feature.offset;
                    let flights = if matches!(query, Query::Player) {
                        self.flights(feature.id, [px, pz], top)
                    } else {
                        [None; 2]
                    };
                    // A flight can span several plots. Emit it once at the
                    // northwest corner shared by its bounds and the query.
                    for &(bounds, uphill) in flights.iter().flatten() {
                        let a = bounds.min[0].max(min[0]);
                        let b = bounds.min[2].max(min[1]);
                        if (x..x + SIDE).contains(&a) && (z..z + SIDE).contains(&b) {
                            visible(bounds, Some(uphill));
                        }
                    }
                    let incoming = column.building.map_or(&[][..], |g| g.incoming.as_slice());
                    let scenery = column.building.is_some() && self.is_large_template(feature.id);
                    for p in feature.parts.iter().chain(incoming) {
                        if self.missing_part([px, pz], top, feature.offset, p) {
                            continue;
                        }
                        let [dx, dy, dz] = p.at;
                        let id = BrickId::try_from(p.brick_id).expect("validated pack ID");
                        let brick = id.brick().expect("validated pack shape");
                        let u = x + f64::from(ox + dx);
                        let v = z + f64::from(oz + dz);
                        let mut c = body(p, brick, u, top + dy, v);
                        // Query a spanning brick once, from the first plot
                        // shared by its footprint and the query. A swung leaf
                        // always uses its original hinge plot.
                        if column.building.is_some()
                            && (scenery || matches!(brick.shape, Shape::Brick | Shape::Tile))
                        {
                            let skip = |axis: usize, start: f64, near: f64| {
                                (c.min[axis] < start && near < start)
                                    || (c.max[axis] > start + SIDE && near >= start + SIDE)
                            };
                            if skip(0, x, min[0]) || skip(2, z, min[1]) {
                                continue;
                            }
                        }
                        if let Query::Pick(pick) = query {
                            if overlaps(c) {
                                pick(
                                    c,
                                    crate::WorldBrickId::mounted([px, pz], top, feature.offset, p),
                                );
                            }
                            continue;
                        }
                        if query.check_studs(top + dy + brick.height_layers()) {
                            studs(&brick, u, c.max[1], v, &mut visible);
                        }
                        if let Query::Door { sill, .. } = query {
                            door_obstacle(&brick, c, sill, &mut visible);
                            continue;
                        }
                        // Only the enclosed tread courses are replaced.
                        // Leave the deck, newels and any ceilings as exact boxes.
                        if flights.iter().flatten().any(|(f, _)| {
                            c.max[1] < f.max[1]
                                && c.min[1] >= f.min[1]
                                && [0, 2]
                                    .into_iter()
                                    .all(|i| c.min[i] >= f.min[i] && c.max[i] <= f.max[i])
                        }) {
                            continue;
                        }
                        if matches!(query, Query::Player) {
                            if !overlaps(c) {
                                continue;
                            }
                            if matches!(
                                brick.shape,
                                Shape::Slope
                                    | Shape::RidgeTile
                                    | Shape::InnerCorner
                                    | Shape::ConvexCorner
                            ) {
                                player_ramp(&brick, c, &mut visible);
                                continue;
                            }
                            if let Some(surface) = column
                                .surface
                                .surface_id
                                .and_then(|id| self.pack.surface(id))
                            {
                                c.damage_per_second = surface.damage_per_second;
                                c.blocks_spawn = !surface.allow_spawn;
                            }
                            if studded_deck(id, &brick) {
                                c.sole_lift = DEFAULT_STUD_HEIGHT;
                            }
                        }
                        visible(c, None);
                    }
                }
            }
        }
    }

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
                    let road = self.road([px, pz]);
                    if (surface.water.is_some() && road.is_none())
                        || surface
                            .surface_id
                            .is_some_and(|id| !self.pack.surface(id).unwrap().allow_spawn)
                    {
                        continue;
                    }
                    // Project onto the safe interior, then try alternatives
                    // around obstacles. Allow a little room for swinging arms.
                    let candidates = |plot: i32, target: f64| {
                        let start = f64::from(plot) * SIDE;
                        let lo = start + SPAWN_MARGIN;
                        let hi = start + SIDE - SPAWN_MARGIN;
                        [target.clamp(lo, hi), lo, start + SIDE / 2., hi]
                    };
                    let indoors =
                        self.lots.contains_key(&[px, pz]) || self.home_at([px, pz]).is_some();
                    let floor = if indoors {
                        4 // Every building has a Full foundation.
                    } else if surface.surface_id.is_some()
                        || self.edit([px, pz]).is_some_and(|e| e.paving.is_some())
                    {
                        1
                    } else {
                        0
                    };
                    // A suspended deck or building still supports its original starts.
                    let base = if floor != 0 && self.has_mining([px, pz]) {
                        self.column([px, pz])?.feature_y
                    } else {
                        surface.elevation
                    };
                    let slope = if road.is_none()
                        && floor == 0
                        && self
                            .pack
                            .biome(surface.biome)
                            .unwrap()
                            .terrain_smoothing
                            .enabled
                    {
                        self.column([px, pz])?
                            .shore
                            .filter(|s| s.smoothing.is_some())
                    } else {
                        None
                    };
                    for x in candidates(px, near[0]) {
                        for z in candidates(pz, near[1]) {
                            let height = if let Some(deck) = &road {
                                let [u, v] = [x, z]
                                    .map(|n| n.floor() as i64)
                                    .map(|n| n.rem_euclid(8) as i32);
                                let covered = deck.feature().parts.iter().any(|part| {
                                    let [a, y, b] = part.at;
                                    // A girder, post or overhead light is not a paving tile.
                                    if y + deck.base != deck.heights[(v / 2 * 4 + u / 2) as usize] {
                                        return false;
                                    }
                                    let brick = BrickId::try_from(part.brick_id).unwrap().decode();
                                    (a..a + i32::from(brick.studs_x)).contains(&u)
                                        && (b..b + i32::from(brick.studs_z)).contains(&v)
                                        && !self.missing_part([px, pz], deck.base, [0, 0], part)
                                });
                                deck.heights[(v / 2 * 4 + u / 2) as usize] + i32::from(covered)
                            } else {
                                slope.map_or(base + floor, |s| s.height_at([x, z]))
                            };
                            let y = f64::from(height) / 3.;
                            let d = (x - near[0]).powi(2) + (z - near[1]).powi(2);
                            // Leave room to pull the door from the new start.
                            if d >= distance
                                || (indoors && self.nearby_door([x, y, z]).is_some())
                                || self.door_sweeps_spawn([x, y, z])
                            {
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

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_brick::{Height, Lod};
    use frustum_physics::RADIUS;

    #[test]
    fn flat_support_matches_the_rendered_deck() {
        use frustum_brick::id::Parameters;
        for (shape, transmission, expected) in [
            (Shape::Brick, 0, true),
            (Shape::Brick, 7, false),
            (Shape::Tile, 0, false),
            (Shape::InvertedSlope, 0, true),
            (Shape::RoundBrick, 0, true),
        ] {
            let id = BrickId::encode(Parameters {
                shape_type: shape as u8,
                transmission,
                ..Parameters::new(4, 4, 0)
            })
            .unwrap();
            assert_eq!(studded_deck(id, &id.brick().unwrap()), expected);
        }
    }

    #[test]
    fn standing_height_follows_the_highest_point_under_the_rotated_footprint() {
        struct Ramp(Brick);
        impl Scene for Ramp {
            fn visit(&self, _: [f64; 2], _: [f64; 2], emit: &mut dyn FnMut(Collider)) {
                let top = f64::from(self.0.height_layers()) / 3.;
                emit(Collider::solid([0.; 3], [8., top, 8.]));
            }

            fn visit_player(
                &self,
                min: [f64; 2],
                max: [f64; 2],
                mut emit: &mut dyn FnMut(Collider, Option<Uphill>),
            ) {
                self.visit(min, max, &mut |c| player_ramp(&self.0, c, &mut emit));
            }
        }

        for height in [Height::Full, Height::Quad] {
            for shape in [
                Shape::Slope,
                Shape::ConvexCorner,
                Shape::InnerCorner,
                Shape::RidgeTile,
            ] {
                for direction in 0..4 {
                    let brick = Brick {
                        height,
                        shape,
                        direction,
                        ..Brick::new(8, 8)
                    };
                    let slope = brick.slope_profile().unwrap();
                    let pitch = brick.dimensions.pitch;
                    let gap = brick.dimensions.clearance / (2. * pitch);
                    // On the convex diagonal, the highest reachable point
                    // advances equally far on X and Z within the same radius.
                    let reach = if slope.convex {
                        RADIUS / 2_f64.sqrt()
                    } else {
                        RADIUS
                    };
                    for t in [1.5_f64, 6.5] {
                        let run = if shape == Shape::RidgeTile {
                            t.min(8. - t)
                        } else {
                            t
                        };
                        let top = f64::from(brick.height_layers()) / 3.;
                        let y = (slope.toe / pitch + (run + reach - gap) * slope.z.grade).min(top);
                        let (mut x, mut z) = (t, t);
                        for _ in 0..direction {
                            (x, z) = (8. - z, x);
                        }
                        let ramp = Ramp(brick);
                        let p = Player::spawn(&ramp, [x, y, z]).unwrap();
                        assert!(p.has_clearance(&ramp));
                        let on_row = t == 6.5 && shape != Shape::RidgeTile;
                        assert_eq!(p.state().sole_lift, if on_row { 0.22 } else { 0. });
                        assert!(Player::spawn(&ramp, [x, y - 0.01, z]).is_err());
                    }
                }
            }
        }
    }

    fn check_profile(brick: Brick) {
        // The medium mesh has the same inclined faces without studs or pockets.
        let mesh = brick.mesh_lod(Lod::Medium).unwrap();
        let inverted = mesh.slope.unwrap().inverted;
        let [w, d] = Piece::new([0; 3], brick).footprint().map(f64::from);
        let bounds = Collider::solid([0.; 3], [w, 4. / 3., d]);
        for layer in 1..4 {
            // Test the sill on a raised approach and the top under a low overhang.
            let sill = if inverted {
                layer - (DOOR_HEIGHT - 1)
            } else {
                layer
            };
            let mut sections = Vec::new();
            door_obstacle(&brick, bounds, sill, &mut |c, _| sections.push(c));
            let (triangles, _) = mesh.positions.as_chunks::<3>();
            for (face, n) in triangles.iter().zip(mesh.normals.iter().step_by(3)) {
                if n[1] == 0. || (n[1] < 0.) != inverted {
                    continue;
                }
                // Sample inside each triangle, close to each corner and its centre.
                for weights in [[8., 1., 1.], [1., 8., 1.], [1., 1., 8.], [3., 3., 4.]] {
                    let [x, y, z] = std::array::from_fn(|i| {
                        face.iter()
                            .zip(weights)
                            .map(|(p, k)| f64::from(p[i]) * k)
                            .sum::<f64>()
                            / (10. * brick.dimensions.pitch)
                    });
                    let covered = sections.iter().any(|c| {
                        (c.min[0]..c.max[0]).contains(&(x + w / 2.))
                            && (c.min[2]..c.max[2]).contains(&(z + d / 2.))
                    });
                    assert_eq!(
                        covered,
                        (y * 3. > f64::from(layer)) != inverted,
                        "{:?} turn {}, layer {layer}, sample {x},{y},{z}",
                        brick.shape,
                        brick.direction
                    );
                }
            }
        }
    }

    #[test]
    fn door_obstacles_follow_rotated_inclines_above_and_below_the_panel() {
        for shape in [
            Shape::Slope,
            Shape::InnerCorner,
            Shape::ConvexCorner,
            Shape::RidgeTile,
            Shape::InvertedSlope,
            Shape::InvertedInnerCorner,
            Shape::ConvexInvertedSlope,
        ] {
            for direction in 0..4 {
                for (width, depth) in [(1, 1), (3, 5)] {
                    let brick = Brick {
                        shape,
                        direction,
                        ..Brick::new(width, depth)
                    };
                    check_profile(brick);
                }
            }
        }
    }
}
