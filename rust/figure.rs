//! Articulated figures use the same local XZ stud grid as all other parts.
use crate::id::HAIR_COLORS;
use crate::{Brick, Error, Height, Lod, Mesh};
use std::f64::consts::PI;

/// Hair style codes in ID order. Code 1 preserves the original bare head.
pub const HAIR_STYLES: [&str; 5] = ["short", "none", "swept", "bob", "bun"];

/// Preset names accepted by [Pose::named].
pub const POSES: [&str; 5] = ["standing", "waving", "walking", "sitting", "cheering"];

/// Rigid groups in a full-detail minifigure. Accessories follow their part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FigurePart {
    Pelvis,
    Torso,
    RightLeg,
    RightArm,
    LeftLeg,
    LeftArm,
    Head,
}

/// Joint angles in degrees. A figure faces local +Z, with its left side at +X.
/// Positive limb angles swing forward. A zero-angle leg seats on a stud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pose {
    /// Clockwise yaw, −90 to 90.
    pub head: i16,
    /// Left shoulder, −90 to 180.
    pub left_arm: i16,
    /// Right shoulder, −90 to 180.
    pub right_arm: i16,
    /// Left hip, −60 to 90.
    pub left_leg: i16,
    /// Right hip, −60 to 90.
    pub right_leg: i16,
}

impl Pose {
    /// Resolve a named pose, or return None for an unrecognized name.
    pub fn named(name: &str) -> Option<Self> {
        let [head, left_arm, right_arm, left_leg, right_leg] = match name {
            "standing" => [0, 0, 0, 0, 0],
            "waving" => [12, 8, 153, 0, 0],
            "walking" => [-8, -30, 38, 34, 0],
            "sitting" => [0, 22, 22, 90, 90],
            "cheering" => [0, 158, 158, 0, 0],
            _ => return None,
        };
        Some(Self {
            head,
            left_arm,
            right_arm,
            left_leg,
            right_leg,
        })
    }
}

/// Secondary sRGB colors, indexed hair options, and articulated joints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Figure {
    /// Head, ears and neck.
    pub head_color: u32,
    /// Sleeve color. None uses the torso color.
    pub arm_color: Option<u32>,
    /// Hands and thumbs.
    pub hand_color: u32,
    /// Trousers and pelvis.
    pub leg_color: u32,
    /// Index into [HAIR_STYLES].
    pub hair_style: u8,
    /// Index into the 32-entry hair palette.
    pub hair_color: u8,
    /// Local joint angles applied before the part direction.
    pub pose: Pose,
}

impl Default for Figure {
    fn default() -> Self {
        Self {
            head_color: 0xffbd45,
            arm_color: None,
            hand_color: 0xffbd45,
            leg_color: 0x234875,
            hair_style: 1,
            hair_color: 0,
            pose: Pose::default(),
        }
    }
}

impl Figure {
    /// Check the sRGB colors, hair indices and angular limits of all five joints.
    pub fn validate(&self) -> Result<(), Error> {
        if usize::from(self.hair_style) >= HAIR_STYLES.len() {
            return Err(Error::InvalidFigure);
        }
        self.validate_id()
    }

    // The ID codec preserves unassigned five-bit style codes. Generating a
    // mesh additionally requires the style to have an implementation.
    pub(crate) fn validate_id(&self) -> Result<(), Error> {
        let p = self.pose;
        if [
            self.head_color,
            self.hand_color,
            self.leg_color,
            self.arm_color.unwrap_or(0),
        ]
        .iter()
        .any(|&v| v > 0xffffff)
            || self.hair_style >= 32
            || usize::from(self.hair_color) >= HAIR_COLORS.len()
            || !(-90..=90).contains(&p.head)
            || [p.left_arm, p.right_arm]
                .iter()
                .any(|v| !(-90..=180).contains(v))
            || [p.left_leg, p.right_leg]
                .iter()
                .any(|v| !(-60..=90).contains(v))
        {
            return Err(Error::InvalidFigure);
        }
        Ok(())
    }
}

type Tint = Option<u32>;
type Point = [f64; 3];
type Section = [f64; 5];
const INK: Tint = Some(0x182338);
const SOLE: Tint = Some(0x273650);
const MILK: Tint = Some(0xfffcf1);
const BRASS: Tint = Some(0xffcf56);

#[derive(Clone, Copy)]
enum Axis {
    Up,
    Front,
    Right,
}
use Axis::*;

// Profiles are in millimetres at a 10 mm pitch. A section gives its center
// and two radii. Powers below one flatten the sides of the superellipse.
fn ring(axis: Axis, n: usize, power: f64, [x, y, z, a, b]: Section) -> Vec<Point> {
    let scale = (PI / n as f64).cos();
    let curve = |t: f64| t.signum() * (t.abs() / scale).powf(power);
    (0..n)
        .map(|i| {
            let theta = (2 * i + 1) as f64 * PI / n as f64;
            let u = a * curve(theta.cos());
            let v = b * curve(theta.sin());
            match axis {
                Front => [x + u, y - v, z],
                Right => [x, y - u, z + v],
                Up => [x + u, y, z + v],
            }
        })
        .collect()
}

// Twelve vertices make a square opening mate with the rounded boot rim.
fn square(x: f64, y: f64, r: f64) -> Vec<Point> {
    let mut points = Vec::with_capacity(12);
    for [u, v] in [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]] {
        for [a, b] in [[1., 1. / 3.], [1., 1.], [1. / 3., 1.]] {
            points.push([x + r * (a * u - b * v), y, r * (a * v + b * u)]);
        }
    }
    points
}

#[derive(Default)]
struct Toy {
    points: Vec<Point>,
    colors: Vec<Tint>,
}

impl Toy {
    fn triangle(&mut self, tint: Tint, a: Point, b: Point, c: Point) {
        self.points.extend_from_slice(&[a, b, c]);
        self.colors.push(tint);
    }

    // Connect each section to the next, winding the end caps in opposite
    // directions. Optional color bands override individual side strips.
    fn shell(&mut self, rows: &[Vec<Point>], color: Tint, bands: &[Tint]) {
        let n = rows[0].len();
        let center = |row: &[Point]| std::array::from_fn(|i| (row[0][i] + row[n / 2][i]) / 2.);
        let first = &rows[0];
        let last = rows.last().unwrap();
        let bottom = center(first);
        let top = center(last);
        for i in 0..n {
            let j = (i + 1) % n;
            self.triangle(color, bottom, first[i], first[j]);
            for k in 1..rows.len() {
                let a = &rows[k - 1];
                let b = &rows[k];
                let c = bands.get(k - 1).copied().unwrap_or(color);
                self.triangle(c, a[i], b[i], b[j]);
                self.triangle(c, a[i], b[j], a[j]);
            }
            self.triangle(color, top, last[j], last[i]);
        }
    }

    fn loft(
        &mut self,
        axis: Axis,
        n: usize,
        power: f64,
        color: Tint,
        rows: &[Section],
        bands: &[Tint],
    ) {
        let rings: Vec<_> = rows.iter().map(|&row| ring(axis, n, power, row)).collect();
        self.shell(&rings, color, bands);
    }

    // The head turns with the facial features. Other joints swing about X.
    fn joint(&mut self, start: usize, degrees: i16, pivot: Option<f64>, leg: bool) {
        if degrees == 0 {
            return;
        }
        let (s, c) = (degrees as f64).to_radians().sin_cos();
        let mut floor = 0_f64;
        for point in &mut self.points[start..] {
            let [x, y, z] = *point;
            *point = match pivot {
                None => [c * x - s * z, y, s * x + c * z],
                Some(p) => [x, p + (y - p) * c + z * s, z * c - (y - p) * s],
            };
            floor = floor.min(point[1]);
        }
        // A small hip swing can lower the heel. Keep the standing boot seated.
        if leg && floor < 0. {
            for p in &mut self.points[start..] {
                p[1] -= floor;
            }
        }
    }

    fn mesh(self, scale: f64, direction: u8, pockets: bool) -> Mesh {
        let count = self.points.len();
        let mut mesh = Mesh {
            positions: Vec::with_capacity(count),
            normals: Vec::with_capacity(count),
            uvs: Vec::with_capacity(count),
            colors: self.colors,
            stud_count: 0,
            pocket_count: if pockets { 2 } else { 0 },
            partial_pocket_count: 0,
            slope: None,
        };
        let floor = self
            .points
            .iter()
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min);
        for t in self.points.chunks(3) {
            let n = crate::geometry::face_normal([t[0], t[1], t[2]], direction);
            for &[x, y, z] in t {
                mesh.positions.push(crate::geometry::turned(
                    [x * scale, (y - floor) * scale, z * scale],
                    direction,
                ));
                mesh.normals.push(n);
            }
            mesh.uvs.extend_from_slice(&[[0., 0.], [1., 0.], [0., 1.]]);
        }
        mesh
    }
}

pub(super) fn generate(
    brick: &Brick,
    inset: f64,
    lod: Lod,
    mut parts: Option<&mut Vec<FigurePart>>,
) -> Result<Mesh, Error> {
    if (brick.studs_x, brick.studs_z, brick.height) != (2, 1, Height::Full) {
        return Err(Error::InvalidFigure);
    }
    let f = brick.figure;
    f.validate()?;
    let d = brick.dimensions;
    let scale = d.pitch / 10.;
    let foot = 4.9_f64.min((d.pitch - d.clearance) / (2. * scale));
    if foot < 3.6
        || (d.include_bottom_pockets
            && (d.pocket_base_size / scale >= foot * 1.65 || d.stud_height / scale >= 3.5))
    {
        return Err(Error::PocketFit);
    }
    let mut toy = Toy::default();
    if lod != Lod::Full {
        silhouette(&mut toy, f, foot, lod);
        return Ok(toy.mesh(scale, brick.direction, false));
    }
    let pocket = d.include_bottom_pockets.then_some([
        d.pocket_base_size / (2. * scale),
        (d.pocket_base_size - 2. * inset) / (2. * scale),
        d.stud_height / scale,
    ]);
    use FigurePart::*;
    let mut tag = |toy: &Toy, part| {
        if let Some(tags) = &mut parts {
            tags.resize(toy.colors.len(), part);
        }
    };
    let pose = f.pose;
    pelvis(&mut toy, Some(f.leg_color));
    tag(&toy, Pelvis);
    torso(&mut toy, Some(f.head_color));
    tag(&toy, Torso);
    for (side, hip, shoulder, lower, upper) in [
        (-1., pose.right_leg, pose.right_arm, RightLeg, RightArm),
        (1., pose.left_leg, pose.left_arm, LeftLeg, LeftArm),
    ] {
        leg(&mut toy, side, hip, Some(f.leg_color), foot, pocket);
        tag(&toy, lower);
        arm(&mut toy, side, shoulder, f.arm_color, Some(f.hand_color));
        tag(&toy, upper);
    }
    head(&mut toy, f);
    tag(&toy, Head);
    Ok(toy.mesh(scale, brick.direction, d.include_bottom_pockets))
}

// Keep the full figure's five joints, but build each major coloured part
// directly from two cross-sections. No small accessories or boot recesses.
fn silhouette(toy: &mut Toy, f: Figure, foot: f64, lod: Lod) {
    let n = if lod == Lod::Medium { 8 } else { 4 };
    let part = |toy: &mut Toy, color, bottom, top| {
        toy.loft(Up, n, 0.6, color, &[bottom, top], &[]);
    };
    let trousers = Some(f.leg_color);
    let skin = Some(f.head_color);
    part(
        toy,
        trousers,
        [0., 15.9, 0., 9., 4.5],
        [0., 20.7, 0., 9.4, 4.9],
    );
    part(
        toy,
        None,
        [0., 20.5, 0., 9.65, 5.5],
        [0., 36.9, 0., 7.7, 4.9],
    );
    part(
        toy,
        skin,
        [0., 36.5, 0., 3.85, 3.5],
        [0., 39.3, 0., 3.85, 3.5],
    );
    let pose = f.pose;
    for (s, hip, shoulder) in [
        (-1., pose.right_leg, pose.right_arm),
        (1., pose.left_leg, pose.left_arm),
    ] {
        let leg = toy.points.len();
        let x = 5. * s;
        part(
            toy,
            SOLE,
            [x, 0., 0., foot, foot],
            [x, 5., 0., foot * 0.9, foot * 0.9],
        );
        part(
            toy,
            trousers,
            [x, 4.45, 0., 4.5, 4.3],
            [x, 17.45, 0., 4.1, 3.55],
        );
        toy.joint(leg, hip, Some(16.25), true);

        let arm = toy.points.len();
        part(
            toy,
            f.arm_color,
            [12.95 * s, 22.6, 1.5, 3., 3.3],
            [11. * s, 36.6, 0., 3.4, 3.8],
        );
        part(
            toy,
            Some(f.hand_color),
            [13. * s, 17.5, 2.8, 2.45, 2.7],
            [13. * s, 23.15, 1.55, 2.4, 2.6],
        );
        toy.joint(arm, shoulder, Some(33.3), false);
    }
    let head = toy.points.len();
    // End the forehead inside the hair cap so its corners never poke through.
    let crown = if f.hair_style == 1 {
        [0., 160. / 3., 0., 8.65, 7.25]
    } else {
        [0., 51.95, 0., 8.25, 6.95]
    };
    part(toy, skin, [0., 37.9, 0., 8.23, 6.93], crown);
    if lod == Lod::Medium {
        for x in [-3.08, 3.08] {
            toy.loft(
                Front,
                4,
                1.,
                INK,
                &[[x, 45.55, 6.55, 1., 1.5], [x, 45.55, 7.54, 1., 1.5]],
                &[],
            );
        }
    }
    if f.hair_style != 1 {
        let color = Some(HAIR_COLORS[usize::from(f.hair_color)]);
        // The cap slopes down at the back. A bob reaches the neck.
        let (width, back) = if f.hair_style == 3 {
            (10.1, 39.)
        } else {
            (9.42, 41.5)
        };
        let mut hem = ring(Up, n, 0.6, [0., 0., 0., width, 8.15]);
        for [_, y, z] in &mut hem {
            *y = back + (50.55 - back) * (1. + *z / 8.15) / 2.;
        }
        let top = ring(Up, n, 0.6, [0., 55., -0.3, 8.4, 7.35]);
        toy.shell(&[hem, top], color, &[]);
        match f.hair_style {
            2 => part(toy, color, [-2., 51., 5., 6., 3.], [-1., 57.17, 3., 3., 2.]),
            4 => part(
                toy,
                color,
                [0., 54., -3.56, 5., 4.8],
                [0., 61.78, -4.12, 3.25, 3.1],
            ),
            _ => {}
        }
    }
    toy.joint(head, pose.head, None, false);
}

fn pelvis(toy: &mut Toy, leg_color: Tint) {
    // Trousers, belt and polished clasp.
    toy.loft(
        Up,
        12,
        0.32,
        leg_color,
        &[
            [0., 15.9, 0., 8.5, 3.8],
            [0., 17.4, 0., 9.35, 4.85],
            [0., 19.8, 0., 9.35, 4.85],
            [0., 20.7, 0., 8.8, 4.4],
        ],
        &[],
    );
    toy.loft(
        Up,
        12,
        0.32,
        INK,
        &[
            [0., 18.7, 0., 9.4, 4.9],
            [0., 19., 0., 9.55, 5.12],
            [0., 20.4, 0., 9.55, 5.12],
            [0., 20.7, 0., 9.4, 4.9],
        ],
        &[],
    );
    toy.loft(
        Front,
        8,
        0.35,
        BRASS,
        &[[0., 19.7, 4.9, 2.15, 1.24], [0., 19.7, 5.6, 1.93, 1.05]],
        &[],
    );
    toy.loft(
        Front,
        8,
        0.3,
        INK,
        &[[0., 19.7, 5.5, 1.19, 0.47], [0., 19.7, 5.7, 1.19, 0.47]],
        &[],
    );
}

fn torso(toy: &mut Toy, head_color: Tint) {
    // Tapered jacket, rolled collar, and a compass rose on a hexagonal patch.
    toy.loft(
        Up,
        16,
        0.36,
        None,
        &[
            [0., 20.5, 0., 8.65, 4.98],
            [0., 21., 0., 9.65, 5.5],
            [0., 22.1, 0., 9.65, 5.5],
            [0., 23., 0., 9.35, 5.45],
            [0., 33.65, 0., 8.2, 5.3],
            [0., 35.4, 0., 7.7, 4.9],
            [0., 36.6, 0., 6.05, 4.4],
            [0., 36.9, 0., 5.3, 4.],
        ],
        &[None, MILK],
    );
    toy.loft(
        Up,
        16,
        0.9,
        head_color,
        &[[0., 36.5, 0., 3.85, 3.5], [0., 39.3, 0., 3.85, 3.5]],
        &[],
    );
    toy.loft(
        Up,
        16,
        0.8,
        MILK,
        &[
            [0., 35.9, 0., 5.65, 4.9],
            [0., 36.7, 0., 5.9, 4.95],
            [0., 37.25, 0., 4.75, 4.],
        ],
        &[],
    );
    toy.loft(
        Front,
        6,
        1.,
        BRASS,
        &[
            [0., 29., 4.9, 3.55, 3.65],
            [0., 29., 5.8, 3.55, 3.65],
            [0., 29., 6.02, 3.24, 3.34],
        ],
        &[],
    );
    toy.loft(
        Front,
        6,
        1.,
        SOLE,
        &[[0., 29., 5.95, 2.9, 3.], [0., 29., 6.1, 2.9, 3.]],
        &[],
    );

    let star = |z: f64| {
        (0..8)
            .map(|i| {
                let r = if i % 2 == 1 { 0.99 } else { 2.41 };
                let angle = i as f64 * PI / 4.;
                [r * angle.cos(), 29. - r * angle.sin(), z]
            })
            .collect()
    };
    toy.shell(&[star(6.05), star(6.3)], MILK, &[]);
}
fn leg(toy: &mut Toy, side: f64, angle: i16, leg_color: Tint, foot: f64, pocket: Option<[f64; 3]>) {
    let x = side * 5.;
    let start = toy.points.len();
    let mut boot: Vec<_> = [
        [x, 0., 0., foot * 0.945, foot * 0.945],
        [x, 0.55, 0., foot, foot],
        [x, 1.28, 0., foot, foot],
        [x, 1.56, 0., foot * 0.98, foot * 0.98],
        [x, 3.5, 0., foot * 0.96, foot * 0.98],
        [x, 4.47, -0.22, foot * 0.91, foot * 0.92],
        [x, 5., 0., foot * 0.83, foot * 0.82],
    ]
    .into_iter()
    .map(|row| ring(Up, 12, 0.28, row))
    .collect();
    let mut bands = vec![INK, INK, MILK, SOLE, SOLE, SOLE];
    if let Some([base, top, depth]) = pocket {
        boot.insert(0, square(x, 0., base));
        boot.insert(0, square(x, depth, top));
        bands.splice(0..0, [INK, INK]);
    }
    toy.shell(&boot, INK, &bands);
    toy.loft(
        Up,
        12,
        0.32,
        leg_color,
        &[
            [x, 4.45, 0., 4.05, 4.05],
            [x, 5.2, 0., 4.5, 4.3],
            [x, 6.45, 0., 4.5, 4.3],
            [x, 6.9, 0., 4.27, 4.05],
            [x, 15.8, 0., 4.56, 4.45],
            [x, 17.45, 0., 4.1, 3.55],
        ],
        &[],
    );
    toy.joint(start, angle, Some(16.25), true);
}
fn arm(toy: &mut Toy, side: f64, angle: i16, arm_color: Tint, hand_color: Tint) {
    let arm = toy.points.len();
    toy.loft(
        Up,
        12,
        0.78,
        arm_color,
        &[
            [12.95 * side, 22.6, 1.5, 2.62, 2.95],
            [12.95 * side, 23.2, 1.4, 3.05, 3.3],
            [12.95 * side, 24.7, 1.05, 3.05, 3.35],
            [12.8 * side, 25.15, 0.85, 2.9, 3.2],
            [12.4 * side, 28.1, 0., 3.08, 3.4],
            [11.4 * side, 33.3, 0., 3.8, 4.06],
            [11.2 * side, 34.93, 0., 3.4, 3.8],
            [11. * side, 36.21, 0., 2.3, 2.7],
            [11. * side, 36.6, 0., 1.15, 1.38],
        ],
        &[INK, MILK],
    );
    toy.loft(
        Up,
        12,
        0.72,
        hand_color,
        &[
            [13. * side, 17.5, 2.8, 1.24, 1.55],
            [13. * side, 18.25, 2.65, 2.4, 2.6],
            [13. * side, 19.8, 2.55, 2.81, 3.1],
            [13. * side, 21.3, 2.35, 2.6, 2.91],
            [13. * side, 22.4, 1.78, 1.92, 1.96],
            [13. * side, 23.15, 1.55, 1.9, 1.89],
        ],
        &[],
    );
    toy.loft(
        Up,
        8,
        1.,
        hand_color,
        &[
            [11.8 * side, 19.9, 4.55, 0.82, 0.78],
            [11.67 * side, 21., 4.55, 1.36, 1.35],
            [11.8 * side, 22.1, 4.15, 0.84, 0.77],
        ],
        &[],
    );
    toy.joint(arm, angle, Some(33.3), false);
}
fn head(toy: &mut Toy, figure: Figure) {
    let head_color = Some(figure.head_color);
    let head = toy.points.len();
    toy.loft(
        Up,
        24,
        0.65,
        head_color,
        &[
            [0., 37.9, 0., 5.45, 4.5],
            [0., 38.45, 0., 7.08, 5.95],
            [0., 39.82, 0., 8.23, 6.93],
            [0., 41.5, 0., 8.65, 7.25],
            [0., 48.95, 0., 8.65, 7.25],
            [0., 50.55, 0., 8.25, 6.95],
            [0., 52.13, 0., 6.84, 5.96],
            [0., 53.03, 0., 4.74, 4.05],
            [0., 160. / 3., 0., 2.78, 2.3],
        ],
        &[],
    );
    for s in [-1., 1.] {
        toy.loft(
            Up,
            8,
            1.,
            head_color,
            &[
                [8.44 * s, 42.39, 0., 0.55, 0.76],
                [8.44 * s, 43.9, 0., 1.13, 1.42],
                [8.44 * s, 45.33, 0., 0.87, 1.03],
                [8.44 * s, 45.69, 0., 0.45, 0.58],
            ],
            &[],
        );
        let x = s * 3.08;
        toy.loft(
            Front,
            12,
            1.,
            INK,
            &[
                [x, 45.55, 6.55, 1.05, 1.47],
                [x, 45.55, 7.35, 1.08, 1.51],
                [x, 45.55, 7.54, 0.86, 1.28],
            ],
            &[],
        );
        toy.loft(
            Front,
            8,
            1.,
            MILK,
            &[
                [x - 0.29, 46.14, 7.5, 0.34, 0.37],
                [x - 0.29, 46.14, 7.61, 0.33, 0.36],
            ],
            &[],
        );
        toy.loft(
            Right,
            6,
            1.,
            INK,
            &[
                [x - 1.4, 48.38 + s * 0.21, 7.02, 0.13, 0.29],
                [x - 0.65, 48.79 + s * 0.1, 7.04, 0.27, 0.38],
                [x + 0.65, 48.79 - s * 0.1, 7.04, 0.27, 0.38],
                [x + 1.4, 48.38 - s * 0.21, 7.02, 0.13, 0.29],
            ],
            &[],
        );
    }

    let smile: Vec<_> = (-5_i32..=5)
        .map(|i| {
            let x = i as f64 / 5.;
            [
                x * 2.74,
                41.77 + 1.21 * x * x,
                7.22,
                if i.abs() == 5 { 0.17 } else { 0.34 },
                0.28,
            ]
        })
        .collect();
    toy.loft(Right, 6, 1., INK, &smile, &[]);
    if figure.hair_style != 1 {
        hair(
            toy,
            figure.hair_style,
            Some(HAIR_COLORS[usize::from(figure.hair_color)]),
        );
    }
    toy.joint(head, figure.pose.head, None, false);
}

// Following the head's 24 meridians gives a fitted cap. Drop the hem
// at the temples and nape while keeping the brow line clear.
fn hair(toy: &mut Toy, style: u8, hair_color: Tint) {
    let bob = style == 3;
    let bun = style == 4;
    let hem = if bob {
        [
            49.78, 49.86, 49.5, 47.69, 40.1, 39.44, 39.2, 39., 39.1, 39.35, 39.44, 39.5,
        ]
    } else {
        [
            50.55, 50.72, 49.78, 47.62, 46.2, 45.92, 45.84, 43.18, 42.6, 42.02, 41.7, 41.5,
        ]
    };
    let edge = ring(Up, 24, 0.65, [0., 0., 0., 1., 1.]);
    let skirt = |rx: f64, rz: f64, lift: f64, blend: f64| {
        edge.iter()
            .enumerate()
            .map(|(i, &[x, _, z])| {
                let t = match i {
                    0..=5 => 5 - i,
                    6..=17 => i - 6,
                    _ => 29 - i,
                };
                let low = hem[t] + if bun && t < 4 { 0.48 } else { 0. };
                [x * rx, low + (51.95 - low) * blend + lift, z * rz - 0.08]
            })
            .collect()
    };
    toy.shell(
        &[
            skirt(8., 6.55, 0.27, 0.),
            skirt(if bob { 9.56 } else { 8.98 }, 7.65, 0., 0.),
            skirt(if bob { 9.97 } else { 9.33 }, 8., 0.48, 0.),
            skirt(if bob { 10.1 } else { 9.42 }, 8.15, 0., 0.72),
            ring(Up, 24, 0.65, [0., 51.95, -0.15, 9.12, 7.83]),
            ring(Up, 24, 0.69, [0., 53.58, -0.32, 7.65, 6.65]),
            ring(Up, 24, 0.77, [0., 54.59, -0.45, 5.36, 4.77]),
            ring(Up, 24, 0.88, [0., 55., -0.6, 2.44, 2.25]),
        ],
        hair_color,
        &[],
    );
    for s in [-1., 1.] {
        if bob {
            // Curled locks just in front of the ears.
            toy.loft(
                Up,
                10,
                0.65,
                hair_color,
                &[
                    [7.28 * s, 39.87, 4.01, 0.69, 0.62],
                    [8.18 * s, 41.32, 4.02, 1.08, 1.45],
                    [8.45 * s, 45.92, 4.16, 1.11, 1.69],
                    [8.02 * s, 49.12, 4.64, 1.17, 1.52],
                    [7.36 * s, 51.75, 4.05, 0.73, 1.08],
                ],
                &[],
            );
        } else {
            toy.loft(
                Up,
                8,
                0.54,
                hair_color,
                &[
                    [8.36 * s, 43.94, 3.25, 0.31, 0.49],
                    [8.59 * s, 45.44, 3.38, 0.64, 0.96],
                    [8.41 * s, 47.98, 3.78, 0.78, 1.44],
                    [7.9 * s, 50.65, 3.82, 0.35, 0.96],
                ],
                &[],
            );
        }
    }
    if style == 2 {
        // Two offset waves leave a curved part visible across the crown.
        toy.loft(
            Right,
            12,
            0.83,
            hair_color,
            &[
                [-9.04, 51.44, 0.72, 0.43, 0.71],
                [-7.8, 52.96, 1.82, 1.46, 2.07],
                [-4.6, 54.23, 2.94, 2.15, 2.83],
                [-1.18, 54.89, 3.17, 2.28, 2.89],
                [1.69, 54.66, 3.02, 2.16, 2.55],
                [4.12, 53.28, 2.72, 0.97, 2.02],
            ],
            &[],
        );
        toy.loft(
            Right,
            12,
            0.82,
            hair_color,
            &[
                [-9.25, 49.24, 4.22, 0.36, 0.56],
                [-8.65, 49.68, 4.85, 1.26, 1.44],
                [-7.12, 50.27, 5.61, 2.06, 2.12],
                [-4.47, 51.63, 6.46, 2.09, 2.42],
                [-1.28, 52.45, 6.69, 2.35, 2.58],
                [1.94, 53.04, 6.14, 2.51, 2.55],
                [4.18, 52.8, 5.76, 1.96, 2.08],
                [5.91, 52.09, 5.22, 0.94, 1.26],
            ],
            &[],
        );
    } else if bun {
        toy.loft(
            Up,
            16,
            1.,
            BRASS,
            &[
                [0., 53.36, -3.1, 3.52, 3.36],
                [0., 54.6, -3.36, 3.85, 3.74],
                [0., 55.55, -3.53, 3.44, 3.34],
            ],
            &[],
        );
        toy.loft(
            Up,
            16,
            0.86,
            hair_color,
            &[
                [0., 54.82, -3.56, 3.2, 3.06],
                [0., 55.84, -3.93, 4.56, 4.33],
                [0., 57.76, -4.25, 5.15, 4.83],
                [0., 59.72, -4.35, 4.69, 4.36],
                [0., 61.2, -4.28, 3.25, 3.09],
                [0., 61.78, -4.12, 1.49, 1.48],
            ],
            &[],
        );
    }
}
