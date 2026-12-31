//! Build in local coordinates at f64 precision. Match Studio's f32 vertex
//! buffers, including rounding the Round Brick rim before computing normals.

mod arch;
mod deck;
mod door;
mod round;

use crate::{Brick, Dimensions, Error, Height, Incline, Lod, Mesh, Shape, Slope};

// An arch samples a half circle. Lower levels use subsets of the full rim
// so the end points and crown coincide across all three levels.
impl Lod {
    const fn circle_sides(self) -> usize {
        match self {
            Self::Full => 64,
            Self::Medium => 16,
            Self::Low => 8,
        }
    }
}

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
    z: f64,
}

fn point(x: f64, y: f64, z: f64) -> Point {
    Point { x, y, z }
}

impl Point {
    fn turned(self, direction: u8) -> [f32; 3] {
        let (x, y, z) = (self.x as f32, self.y as f32, self.z as f32);
        match direction {
            0 => [x, y, z],
            1 => [-z, y, x],
            2 => [-x, y, -z],
            _ => [z, y, -x],
        }
    }
}

fn normal(a: Point, b: Point, c: Point) -> Point {
    let (u, v, w) = (b.x - a.x, b.y - a.y, b.z - a.z);
    let (r, s, t) = (c.x - a.x, c.y - a.y, c.z - a.z);
    let (x, y, z) = (v * t - w * s, w * r - u * t, u * s - v * r);
    let scale = 1.0 / (x * x + y * y + z * z).sqrt();
    point(x * scale, y * scale, z * scale)
}

pub(super) fn face_normal([a, b, c]: [[f64; 3]; 3], direction: u8) -> [f32; 3] {
    let p = |[x, y, z]: [f64; 3]| point(x, y, z);
    normal(p(a), p(b), p(c)).turned(direction)
}

pub(super) fn turned([x, y, z]: [f64; 3], direction: u8) -> [f32; 3] {
    point(x, y, z).turned(direction)
}

type Quad = [Point; 4];

fn corners(x0: f64, x1: f64, z0: f64, z1: f64, y: f64) -> Quad {
    [
        point(x0, y, z0),
        point(x1, y, z0),
        point(x1, y, z1),
        point(x0, y, z1),
    ]
}

#[derive(Clone, Copy)]
struct Axis {
    count: usize,
    pitch: f64,
    half: f64,
}

impl Axis {
    fn new(count: u8, d: Dimensions) -> Self {
        Self {
            count: count as usize,
            pitch: d.pitch,
            half: (count as f64 * d.pitch - d.clearance) / 2.0,
        }
    }

    fn center(self, i: usize) -> f64 {
        (i as f64 + 0.5 - self.count as f64 / 2.0) * self.pitch
    }

    // Only the two outside edges have clearance.
    fn edge(self, i: usize) -> f64 {
        if i == 0 {
            -self.half
        } else if i == self.count {
            self.half
        } else {
            (i as f64 - self.count as f64 / 2.0) * self.pitch
        }
    }

    fn incline(self, drop: f64, centered: bool) -> Incline {
        let ridge = if centered {
            0.0
        } else {
            self.edge((self.count - 1).max(1))
        };
        let run = ridge + self.half;
        Incline {
            ridge,
            run,
            grade: drop / run,
        }
    }
}

impl Brick {
    /// Inclined faces of a valid part in local millimetres, before rotation.
    /// Uses the same profile as the mesh without allocating vertex buffers.
    pub fn slope_profile(&self) -> Option<Slope> {
        use Shape::*;
        if self.studs_x == 0
            || self.studs_z == 0
            || matches!(
                self.shape,
                Brick | Tile | RoundBrick | ArchBrick | Door | Minifigure
            )
        {
            return None;
        }
        let d = self.dimensions;
        let full = 4.0 * (d.pitch / 3.0);
        let height = f64::from(self.height_layers()) * (d.pitch / 3.0);
        let inverted = matches!(
            self.shape,
            InvertedSlope | ConvexInvertedSlope | InvertedInnerCorner
        );
        let convex = matches!(self.shape, ConvexCorner | ConvexInvertedSlope);
        // Keep the 25° reference slope's end heights as the run changes.
        // Leave material above the pocket ceilings, even on Quad parts.
        let drop = (2.0 * d.pitch - d.clearance / 2.0) * 25_f64.to_radians().tan() * height / full;
        let mut toe = height - drop;
        if !inverted && d.include_bottom_pockets {
            toe = toe.max(d.stud_height + (0.04 * d.pitch).min((height - d.stud_height) / 2.0));
        }
        Some(crate::Slope {
            toe,
            z: Axis::new(self.studs_z, d).incline(height - toe, self.shape == RidgeTile),
            x: (convex || matches!(self.shape, InnerCorner | InvertedInnerCorner))
                .then(|| Axis::new(self.studs_x, d).incline(height - toe, false)),
            inverted,
            convex,
        })
    }
}

struct Builder {
    x: Axis,
    z: Axis,
    shape: Shape,
    height: f64,
    d: Dimensions,
    inset: f64,
    direction: u8,
    compact: bool,
    hidden: [u32; 32],
    mesh: Mesh,
}

pub(super) fn generate(
    brick: &Brick,
    lod: Lod,
    compact: bool,
    parts: Option<&mut Vec<crate::FigurePart>>,
    hidden: &[u32],
) -> Result<Mesh, Error> {
    use Shape::*;
    if !(1..=32).contains(&brick.studs_x) || !(1..=32).contains(&brick.studs_z) {
        return Err(Error::InvalidSize);
    }
    if brick.direction > 3 {
        return Err(Error::InvalidDirection);
    }
    let d = brick.dimensions;
    if ![d.pitch, d.stud_height, d.base_size]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
        || !(0.0..d.pitch).contains(&d.clearance)
        || !(0.0..90.0).contains(&d.angle_degrees)
    {
        return Err(Error::InvalidDimensions);
    }

    let x = Axis::new(brick.studs_x, d);
    let z = Axis::new(brick.studs_z, d);
    let quad = d.pitch / 3.0;
    let full = 4.0 * quad;
    let height = match brick.height {
        Height::Full => full,
        Height::Quad => quad,
    };
    let span = x.count.max(z.count) as f64 * d.pitch;
    if !(span as f32).is_finite()
        || !(height as f32).is_finite()
        || ((d.pitch - d.clearance) as f32) < f32::MIN_POSITIVE
    {
        return Err(Error::InvalidDimensions);
    }

    // Counts determine which dimensions matter. A tile has no stud tips to fit
    // and a one-row inverted slope has no level seats for pockets.
    let grid = x.count * z.count;
    let row = if z.count > 1 { x.count } else { 0 };
    let corner = usize::from(x.count > 1 && z.count > 1);
    let arms = grid - (x.count - 1).max(1) * (z.count - 1).max(1);
    let (stud_count, seats) = match brick.shape {
        // Validate the requested square profiles before clipping them to a round rim.
        Brick | RoundBrick => (grid, grid),
        Tile | RidgeTile | Minifigure => (0, grid),
        Door => (0, 0),
        Slope => (row, grid),
        InnerCorner => (arms, grid),
        ConvexCorner => (corner, grid),
        InvertedSlope => (grid, row),
        ConvexInvertedSlope => (grid, corner),
        InvertedInnerCorner => (grid, arms),
        ArchBrick => (grid, if x.count >= 3 { 2 * z.count } else { 0 }),
    };
    let pocket_count = if d.include_bottom_pockets { seats } else { 0 };
    let inset = d.stud_height * d.angle_degrees.to_radians().tan();
    let resolution = span * f32::EPSILON as f64;
    let fits =
        |base: f64| base - 2.0 * inset > resolution && d.pitch - d.clearance - base > resolution;
    let tip = (height + d.stud_height) as f32;
    if stud_count > 0 && (!fits(d.base_size) || !tip.is_finite() || tip <= height as f32) {
        return Err(Error::StudFit);
    }
    if pocket_count > 0
        && (!fits(d.pocket_base_size)
            || d.stud_height as f32 <= 0.0
            || d.stud_height as f32 >= height as f32)
    {
        return Err(Error::PocketFit);
    }

    if brick.shape == Minifigure {
        return crate::figure::generate(brick, inset, lod, parts);
    }

    if brick.shape == Door {
        if (brick.studs_x, brick.studs_z, brick.height) != (4, 1, Height::Full)
            || brick.door_design as usize >= crate::DOOR_DESIGNS.len()
            || brick.handle_color as usize >= crate::id::HANDLE_COLORS.len()
        {
            return Err(Error::InvalidDoor);
        }
        if !((crate::DOOR_HEIGHT as f64 * quad) as f32).is_finite() {
            return Err(Error::InvalidDimensions);
        }
    }

    let slope = brick.slope_profile();
    if let Some(s) = slope {
        if !s.inverted
            && pocket_count > 0
            && (s.toe as f32 <= d.stud_height as f32 || s.toe as f32 >= height as f32)
        {
            return Err(Error::PocketFit);
        }
    }

    // Validate the original part and compute its profile first. A Quad slope's
    // toe must stay at the same height even when the pockets disappear.
    let (stud_count, pocket_count) = if lod == Lod::Full {
        (stud_count, pocket_count)
    } else {
        (0, 0)
    };
    let sides = lod.circle_sides();
    let round =
        (brick.shape == RoundBrick && lod == Lod::Full).then(|| round::Profile::new(brick, x, z));
    let (mut stud_count, pocket_count, shell) = if let Some(profile) = &round {
        let n = profile.connector_count();
        let pockets = if d.include_bottom_pockets { n } else { 0 };
        (n, pockets, 4 * profile.rim_len())
    } else if brick.shape == RoundBrick {
        (0, 0, 4 * sides - 4)
    } else if brick.shape == ArchBrick {
        (stud_count, pocket_count, 2 * sides + 16)
    } else {
        (stud_count, pocket_count, 20)
    };
    // Convert once to local coordinates. Only actual connectors affect the
    // count, so fully covered slopes and round rims can use their bare cap.
    let mut local = [0u32; 32];
    if stud_count > 0 && !hidden.is_empty() {
        for iz in 0..brick.studs_z {
            for ix in 0..brick.studs_x {
                let (dx, dz) = brick.rotate_cell(ix.into(), iz.into());
                if hidden
                    .get(dz as usize)
                    .is_some_and(|row| row & (1 << dx) != 0)
                    && brick.has_stud(ix, iz)
                {
                    local[iz as usize] |= 1 << ix;
                    stud_count -= 1;
                }
            }
        }
    }
    let capacity = 3 * (shell + 16 * (stud_count + pocket_count));
    let mesh = Mesh {
        positions: Vec::with_capacity(capacity),
        normals: Vec::with_capacity(capacity),
        uvs: Vec::with_capacity(capacity),
        colors: Vec::new(),
        stud_count,
        pocket_count,
        partial_pocket_count: 0,
        slope,
    };
    let mut builder = Builder {
        x,
        z,
        shape: brick.shape,
        height,
        d,
        inset,
        direction: brick.direction,
        compact,
        hidden: local,
        mesh,
    };
    if brick.shape == Door {
        builder.door(brick.door_design, brick.handle_color, lod);
    } else if let Some(profile) = round {
        builder.round_body(&profile);
    } else if brick.shape == RoundBrick {
        builder.simple_round_body(sides);
    } else if brick.shape == ArchBrick {
        builder.arch_body(sides / 2);
    } else {
        builder.body();
    }
    Ok(builder.mesh)
}

impl Builder {
    fn vertex(&mut self, p: Point, n: Point, u: f64, v: f64) {
        self.mesh.positions.push(p.turned(self.direction));
        self.mesh.normals.push(n.turned(self.direction));
        self.mesh.uvs.push([u as f32, v as f32]);
    }

    fn quad(&mut self, [a, b, c, d]: Quad) {
        let n = normal(a, b, c);
        for (p, u, v) in [
            (a, 0., 0.),
            (b, 1., 0.),
            (c, 1., 1.),
            (a, 0., 0.),
            (c, 1., 1.),
            (d, 0., 1.),
        ] {
            self.vertex(p, n, u, v);
        }
    }

    // The local XZ ordering faces down. Reverse it for upward surfaces.
    fn surface(&mut self, underside: bool, a: Point, b: Point, c: Point) {
        let (b, c) = if underside { (b, c) } else { (c, b) };
        let n = normal(a, b, c);
        for p in [a, b, c] {
            let u = (p.x + self.x.half) / (2.0 * self.x.half);
            let v = (p.z + self.z.half) / (2.0 * self.z.half);
            self.vertex(p, n, u, v);
        }
    }

    fn wall_triangle(&mut self, a: Point, b: Point, c: Point) {
        let n = normal(a, b, c);
        for p in [a, b, c] {
            let (axis, t) = if n.x == 0.0 {
                (self.x, p.x)
            } else {
                (self.z, p.z)
            };
            self.vertex(p, n, p.y / self.height, (t + axis.half) / (2.0 * axis.half));
        }
    }

    fn body(&mut self) {
        let rim = |y| corners(-self.x.half, self.x.half, -self.z.half, self.z.half, y);
        let mut deck = rim(self.height);
        let mut bottom = rim(0.0);
        let mut bends = [None; 4]; // −Z, +X, +Z, −X
        let inverted = self.mesh.slope.is_some_and(|s| s.inverted);
        if let Some(slope) = self.mesh.slope {
            self.flat_deck(!inverted, 0, 0);
            let face = if inverted { &mut bottom } else { &mut deck };
            self.inclines(slope, face, &mut bends);
        }
        for i in 0..4 {
            let j = (i + 1) % 4;
            if let Some(bend) = bends[i] {
                // A five-sided wall needs three triangles. Keep its long,
                // straight edge whole by fanning from the bend.
                let [a, b, c, d] = if inverted {
                    [deck[j], bottom[j], bottom[i], deck[i]]
                } else {
                    [bottom[i], deck[i], deck[j], bottom[j]]
                };
                self.wall_triangle(a, b, bend);
                self.wall_triangle(a, bend, d);
                self.wall_triangle(d, bend, c);
            } else {
                self.quad([bottom[i], deck[i], deck[j], bottom[j]]);
            }
        }
        if self.mesh.slope.is_none() {
            self.flat_deck(false, 0, 0);
            self.flat_deck(true, 0, 0);
        }
    }

    fn inclines(&mut self, slope: Slope, face: &mut Quad, bends: &mut [Option<Point>; 4]) {
        let down = slope.inverted;
        let toe = if down {
            self.height - slope.toe
        } else {
            slope.toe
        };
        face[0].y = toe;
        if slope.x.is_none() || slope.convex {
            face[1].y = toe;
        }
        if slope.convex {
            face[3].y = toe;
        }
        let [a, b, _, d] = *face;
        let y = if down { 0.0 } else { self.height };
        let left = point(-self.x.half, y, slope.z.ridge);
        let right = point(self.x.half, y, slope.z.ridge);
        let (nx, nz) = (self.x.count, self.z.count);
        let Some(x) = slope.x else {
            // A straight slope spans the whole width.
            self.surface(down, a, b, right);
            self.surface(down, a, right, left);
            if self.shape == Shape::RidgeTile {
                // The second plane descends from the centre to the opposite eave.
                face[2].y = toe;
                face[3].y = toe;
                self.surface(down, left, right, face[2]);
                self.surface(down, left, face[2], face[3]);
            } else if nz > 1 {
                self.flat_deck(down, 0, nz - 1);
            } else {
                return;
            }
            bends[1] = Some(right);
            bends[3] = Some(left);
            return;
        };

        // Both corner profiles share a single uninterrupted diagonal.
        let joint = point(x.ridge, y, slope.z.ridge);
        if slope.convex {
            self.surface(down, a, b, joint);
            self.surface(down, a, joint, d);
            let rear = point(x.ridge, y, self.z.half);
            if nx > 1 {
                self.surface(down, b, right, joint);
                bends[2] = Some(rear);
            }
            if nz > 1 {
                self.surface(down, d, joint, rear);
                bends[1] = Some(right);
            }
            if nx > 1 && nz > 1 {
                self.flat_deck(down, nx - 1, nz - 1);
            }
        } else {
            let front = point(x.ridge, y, -self.z.half);
            self.surface(down, a, front, joint);
            self.surface(down, a, joint, left);
            if nx > 1 {
                bends[0] = Some(front);
            }
            if nz > 1 {
                bends[3] = Some(left);
            }
            if nx > 1 && nz > 1 {
                self.inner_deck(down, front, joint, left, *face);
            } else if nx > 1 || nz > 1 {
                // Narrow valleys reach a straight wall. The print mesh
                // needs an extra vertex there to pair every edge exactly.
                if !self.compact {
                    bends[if nx > 1 { 2 } else { 1 }] = Some(joint);
                }
                self.flat_deck(down, nx - 1, nz - 1);
            }
        }
    }
}
