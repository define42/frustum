//! The leaf is one closed, two-sided shell. Each detail replaces a rectangle
//! in the face. Lofted rings either step down into a panel, or continue
//! through the leaf for a real opening. Dimensions below are in stud pitches.

use super::{normal, point, Builder};
use crate::{id::HANDLE_COLORS, Lod, DOOR_HEIGHT};

type Tint = Option<u32>;
const BODY: Tint = None;
const BRASS: Tint = Some(HANDLE_COLORS[0]);
const NAVY: Tint = Some(0x24455d);
const SHADE: Tint = Some(0x134862);

const FACE: f64 = 0.105;
const BOTTOM: f64 = 1. / 3. + 0.046;
const TOP: f64 = DOOR_HEIGHT as f64 / 3. - 0.06;
type Vertex = [f64; 3];

#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn corners(self, inset: f64, depth: f64) -> [Vertex; 4] {
        let w = self.w / 2. - inset;
        let h = self.h / 2. - inset;
        [[-w, -h], [w, -h], [w, h], [-w, h]].map(|[dx, dy]| [self.x + dx, self.y + dy, depth])
    }
}

enum Detail {
    Window(Tint),
    Panel(Tint),
    Handle,
    Badge(Tint),
    Porthole,
    Arch(bool),
    Braces,
}

fn pattern(design: u8, lod: Lod, hardware: Tint) -> Vec<(Rect, Detail)> {
    use Detail::*;
    let mut features = Vec::new();
    let mut add = |x, y, w, h, kind| {
        if lod == Lod::Full
            || matches!(kind, Window(_) | Porthole | Arch(_))
            || (lod == Lod::Medium && matches!(kind, Handle))
        {
            features.push((Rect { x, y, w, h }, kind));
        }
    };
    let (x, s) = if design == 2 {
        (3.575, 0.75)
    } else {
        (3.34, 1.)
    };
    add(x, 3.415, 0.64 * s, 0.66 * s, Handle);
    match design {
        0 => {
            add(2., 5.03, 3.01, 2.14, Window(BODY));
            add(2., 1.79, 3.01, 2.13, Panel(BODY));
        }
        1 => {
            for x in [1.19, 2.81] {
                add(x, 1.86, 1.33, 2.08, Panel(hardware));
                add(x, 4.99, 1.33, 2.32, Panel(hardware));
            }
            add(2., 3.415, 1.15, 0.18, Badge(hardware));
        }
        2 => {
            for x in [1.33, 2.67] {
                for y in [1.92, 3.53, 5.14] {
                    add(x, y, 1.20, 1.47, Window(hardware));
                }
            }
        }
        3 => {
            add(2., 4.91, 2.32, 2.32, Porthole);
            add(2., 0.63, 3.48, 0.21, Badge(hardware));
            for i in 0..3 {
                add(2., 1.07 + 0.29 * i as f64, 2.42, 0.12, Badge(SHADE));
            }
        }
        4 => {
            for (x, left) in [(1.317, true), (2.683, false)] {
                add(x, 5.563, 1.218, 1.246, Arch(left));
                add(x, 4.33, 1.218, 0.94, Window(hardware));
            }
            add(2., 1.9, 3., 2.15, Braces);
        }
        _ => unreachable!("validated door design"),
    }
    features
}

struct Leaf<'a> {
    builder: &'a mut Builder,
    lod: Lod,
    design: u8,
    hardware: Tint,
}

impl Leaf<'_> {
    // All rings run counterclockwise on the +Z side. Reflect the winding
    // with the geometry on the −Z side. The two halves meet at Z=0.
    fn triangle(&mut self, a: Vertex, b: Vertex, c: Vertex, color: Tint) {
        let p = self.builder.d.pitch;
        for (face, tri) in [(1., [a, b, c]), (-1., [a, c, b])] {
            let pts = tri.map(|[x, y, z]| point((x - 2.) * p, y * p, face * z * p));
            let n = normal(pts[0], pts[1], pts[2]);
            for (pt, [x, y, _]) in pts.into_iter().zip(tri) {
                self.builder.vertex(pt, n, x / 4., y / TOP);
            }
            self.builder.mesh.colors.push(color);
        }
    }

    fn quad(&mut self, [a, b, c, d]: [Vertex; 4], color: Tint) {
        self.triangle(a, b, c, color);
        self.triangle(c, d, a, color);
    }

    fn ring(&mut self, outer: &[Vertex], inner: &[Vertex], color: Tint) {
        for i in 0..outer.len() {
            let j = (i + 1) % outer.len();
            self.quad([outer[i], outer[j], inner[j], inner[i]], color);
        }
    }

    fn opening(&mut self, edge: &[Vertex], color: Tint) {
        for i in 0..edge.len() {
            let a = edge[i];
            let b = edge[(i + 1) % edge.len()];
            let mid = |[x, y, _]: Vertex| [x, y, 0.];
            self.quad([a, b, mid(b), mid(a)], color);
        }
    }

    // Subdivide the edge bordering the face at every grid line. This keeps
    // the STL watertight even where two panels differ in width or height.
    fn margin(&mut self, rect: Rect, inner: [Vertex; 4], xs: &[f64], ys: &[f64], outside: bool) {
        let outer = rect.corners(0., FACE);
        for i in 0..4 {
            let j = (i + 1) % 4;
            let (mut a, mut b, mut c, mut d) = (outer[i], outer[j], inner[j], inner[i]);
            if outside {
                std::mem::swap(&mut a, &mut b);
                std::mem::swap(&mut c, &mut d);
            }
            let axis = i % 2;
            let cuts = if axis == 0 { xs } else { ys };
            let segment = |&v: &f64| {
                if (v - a[axis]) * (v - b[axis]) < 0. {
                    let mut p = a;
                    p[axis] = v;
                    self.triangle(a, p, d, BODY);
                    a = p;
                }
            };
            if (outer[i][axis] < outer[j][axis]) ^ outside {
                cuts.iter().for_each(segment)
            } else {
                cuts.iter().rev().for_each(segment)
            }
            self.quad([a, b, c, d], BODY);
        }
    }

    fn detail(&mut self, r: Rect, kind: Detail) {
        use Detail::*;
        let rim = r.corners(0.01, FACE);
        let full = self.lod == Lod::Full;
        let hardware = self.hardware;
        match kind {
            Window(color) | Panel(color) => {
                let inset = if self.design == 2 { 0.06 } else { 0.10 };
                let inner = r.corners(inset, FACE);
                if full {
                    let lip = r.corners(0.028, 0.126);
                    let edge = r.corners(inset - 0.018, 0.126);
                    self.ring(&rim, &lip, color);
                    self.ring(&lip, &edge, color);
                    self.ring(&edge, &inner, color);
                } else {
                    self.ring(&rim, &inner, color);
                }
                if matches!(kind, Window(_)) {
                    self.opening(&inner, BODY);
                } else {
                    let recess = r.corners(0.14, 0.045);
                    let panel = r.corners(0.23, 0.085);
                    self.ring(&inner, &recess, SHADE);
                    self.ring(&recess, &panel, BODY);
                    self.quad(panel, BODY);
                }
            }
            Handle => {
                let trim = r.corners(0.045, 0.114);
                let pull = r.corners(0.10, 0.130);
                self.ring(&rim, &trim, NAVY);
                self.ring(&trim, &pull, hardware);
                self.quad(
                    pull,
                    if hardware == BRASS {
                        Some(0xffc653)
                    } else {
                        hardware
                    },
                );
            }
            Badge(color) => {
                let face = r.corners(0.032, 0.125);
                self.ring(&rim, &face, color);
                self.quad(face, color);
            }
            Braces => {
                // Four triangular insets leave a continuous raised X.
                let raised = r.corners(0.04, 0.124);
                self.ring(&rim, &raised, hardware);
                let center = [r.x, r.y, 0.124];
                for i in 0..4 {
                    let tri = [raised[i], raised[(i + 1) % 4], center];
                    let inside = tri.map(|[x, y, _]| {
                        [
                            0.75 * x + 0.25 * tri.iter().map(|p| p[0]).sum::<f64>() / 3.,
                            0.75 * y + 0.25 * tri.iter().map(|p| p[1]).sum::<f64>() / 3.,
                            0.074,
                        ]
                    });
                    self.ring(&tri, &inside, hardware);
                    self.triangle(inside[0], inside[1], inside[2], SHADE);
                }
            }
            Porthole => {
                let n = self.lod.circle_sides().max(12);
                let circle = |radius: f64, z| {
                    (0..n)
                        .map(|i| {
                            let a = std::f64::consts::TAU * i as f64 / n as f64;
                            [r.x + radius * a.sin(), r.y - radius * a.cos(), z]
                        })
                        .collect::<Vec<_>>()
                };
                let outer = circle(1.14, FACE);
                for i in 0..4 {
                    let corner = rim[(i + 1) % 4];
                    self.triangle(rim[i], corner, outer[i * n / 4], BODY);
                    for j in i * n / 4..(i + 1) * n / 4 {
                        self.triangle(corner, outer[(j + 1) % n], outer[j], BODY);
                    }
                }
                let hole = circle(0.9, FACE);
                if full {
                    let lip = circle(1.11, 0.126);
                    let inner = circle(0.93, 0.126);
                    self.ring(&outer, &lip, hardware);
                    self.ring(&lip, &inner, hardware);
                    self.ring(&inner, &hole, hardware);
                } else {
                    self.ring(&outer, &hole, hardware);
                }
                self.opening(&hole, BODY);
            }
            Arch(left) => {
                // A quadrant over each side of the centre mullion.
                let n = self.lod.circle_sides() / 4;
                let [_, _, c, d] = rim;
                let curve = |inset: f64, depth| {
                    let [base, side, _, top] = r.corners(inset, depth);
                    let mut pts = vec![base];
                    for i in 0..=n {
                        let angle = std::f64::consts::FRAC_PI_2 * i as f64 / n as f64;
                        pts.push([
                            base[0] + (side[0] - base[0]) * angle.cos(),
                            base[1] + (top[1] - base[1]) * angle.sin(),
                            depth,
                        ]);
                    }
                    if left {
                        for p in &mut pts {
                            p[0] = 2. * r.x - p[0];
                        }
                        pts[1..].reverse();
                    }
                    pts
                };
                let outer = curve(0.01, FACE);
                for i in 1..=n {
                    self.triangle(if left { d } else { c }, outer[i + 1], outer[i], BODY);
                }
                let hole = curve(0.12, FACE);
                if full {
                    let lip = curve(0.038, 0.126);
                    self.ring(&outer, &lip, hardware);
                    self.ring(&lip, &hole, hardware);
                } else {
                    self.ring(&outer, &hole, hardware);
                }
                self.opening(&hole, BODY);
            }
        }
    }
}

impl Builder {
    pub(super) fn door(&mut self, design: u8, handle_color: u8, lod: Lod) {
        let hardware = Some(HANDLE_COLORS[handle_color as usize]);
        let mut leaf = Leaf {
            builder: self,
            lod,
            design,
            hardware,
        };
        let body = Rect {
            x: 2.,
            y: (BOTTOM + TOP) * 0.5,
            w: 3.84,
            h: TOP - BOTTOM - 0.08,
        };
        let features = pattern(design, lod, hardware);
        let mut xs = vec![];
        let mut ys = vec![];
        for rect in std::iter::once(&body).chain(features.iter().map(|(r, _)| r)) {
            let [a, _, b, _] = rect.corners(0., FACE);
            xs.extend([a[0], b[0]]);
            ys.extend([a[1], b[1]]);
        }
        for cuts in [&mut xs, &mut ys] {
            cuts.sort_by(f64::total_cmp);
            cuts.dedup();
        }
        for x in xs.windows(2) {
            for y in ys.windows(2) {
                if features.iter().any(|(r, _)| {
                    let [a, _, b, _] = r.corners(0., FACE);
                    x[0] >= a[0] && x[1] <= b[0] && y[0] >= a[1] && y[1] <= b[1]
                }) {
                    continue;
                }
                leaf.quad(
                    [
                        [x[0], y[0], FACE],
                        [x[1], y[0], FACE],
                        [x[1], y[1], FACE],
                        [x[0], y[1], FACE],
                    ],
                    BODY,
                )
            }
        }
        let edge = body.corners(-0.04, 0.065);
        leaf.margin(body, edge, &xs, &ys, true);
        leaf.ring(&body.corners(-0.04, 0.), &edge, BODY);
        for (rect, detail) in features {
            leaf.margin(rect, rect.corners(0.01, FACE), &xs, &ys, false);
            leaf.detail(rect, detail);
        }
    }
}
