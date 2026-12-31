use super::{corners, Builder, Point, Quad};
use std::ops::Range;

impl Builder {
    fn hidden_stud(&self, x: usize, z: usize) -> bool {
        self.hidden[z] & (1 << x) != 0
    }

    /// Emit the tapered walls and cap. The base is the hole to leave in the deck.
    pub(super) fn feature(&mut self, ix: usize, iz: usize, pocket: bool) -> Quad {
        let (x, z) = (self.x.center(ix), self.z.center(iz));
        let y = if pocket { 0.0 } else { self.height };
        let width = if pocket {
            self.d.pocket_base_size
        } else {
            self.d.base_size
        };
        let square = |r: f64, y| corners(x - r, x + r, z - r, z + r, y);
        let base = square(width / 2.0, y);
        // The round and L-shaped decks triangulate around each base.
        // Keep that perimeter and close the opening with a flat patch.
        if !pocket && self.hidden_stud(ix, iz) {
            self.patch(false, base);
            return base;
        }
        let tip = square(width / 2.0 - self.inset, y + self.d.stud_height);
        for i in 0..4 {
            let j = (i + 1) % 4;
            if pocket {
                self.quad([base[i], base[j], tip[j], tip[i]]);
            } else {
                self.quad([base[i], tip[i], tip[j], base[j]]);
            }
        }
        let [a, b, c, d] = tip;
        self.quad(if pocket { tip } else { [a, d, c, b] });
        base
    }

    pub(super) fn patch(&mut self, down: bool, [a, b, c, d]: Quad) {
        self.surface(down, a, b, c);
        self.surface(down, a, c, d);
    }

    // One uninterrupted outer edge with a fan to the feature perimeter.
    pub(super) fn border(&mut self, down: bool, a: Point, b: Point, inner: &[Point]) {
        let mid = inner.len() / 2;
        self.surface(down, a, b, inner[mid]);
        for (i, pair) in inner.windows(2).enumerate() {
            self.surface(down, if i < mid { a } else { b }, pair[1], pair[0]);
        }
    }

    pub(super) fn has_connectors(&self, down: bool) -> bool {
        if down {
            self.mesh.pocket_count > 0
        } else {
            self.mesh.stud_count > 0
        }
    }

    // The full footprint, a rear row, a side column or one corner cell.
    pub(super) fn flat_deck(&mut self, down: bool, start_x: usize, start_z: usize) {
        self.deck_region(down, start_x, self.x.count, start_z);
    }

    // An Arch Brick uses a separate region for each foot.
    pub(super) fn deck_region(&mut self, down: bool, start_x: usize, end_x: usize, start_z: usize) {
        let (left, front) = (self.x.edge(start_x), self.z.edge(start_z));
        let right = self.x.edge(end_x);
        let y = if down { 0.0 } else { self.height };
        let rim = corners(left, right, front, self.z.half, y);
        if !self.has_connectors(down) {
            let [a, b, c, d] = rim;
            self.quad(if down { rim } else { [a, d, c, b] });
            return;
        }

        let width = end_x - start_x;
        let length = self.z.count - start_z;
        if self.compact && width * length > 1 {
            let (mut cols, mut rows) = (0u32, 0u32);
            for iz in start_z..self.z.count {
                for ix in start_x..end_x {
                    if down || !self.hidden_stud(ix, iz) {
                        cols |= 1 << ix;
                        rows |= 1 << iz;
                        self.feature(ix, iz, down);
                    }
                }
            }
            // Choose the orientation with fewer occupied strips.
            let along_z = rows.count_ones() >= cols.count_ones();
            self.strips(down, start_x..end_x, start_z..self.z.count, along_z);
            return;
        }

        // Even intervals inside these rows cover feature bases, odd ones
        // cover gaps. Derive both layouts from the exact same base corners.
        let mut rows = Vec::with_capacity(length * 2);
        for iz in start_z..self.z.count {
            let mut near = Vec::with_capacity(width * 2);
            let mut far = Vec::with_capacity(width * 2);
            for ix in start_x..end_x {
                let [a, b, c, d] = self.feature(ix, iz, down);
                near.extend([a, b]);
                far.extend([d, c]);
            }
            rows.extend([near, far]);
        }
        // For printing, connect each gap and fan the four border strips
        // out to the corners without splitting any wall edge.
        for (z, pair) in rows.windows(2).enumerate() {
            let (a, b) = (&pair[0], &pair[1]);
            for x in 0..a.len() - 1 {
                if x % 2 == 0 && z % 2 == 0 {
                    continue;
                }
                self.patch(down, [a[x], a[x + 1], b[x + 1], b[x]]);
            }
        }
        let right: Vec<_> = rows.iter().map(|r| r[2 * width - 1]).collect();
        let rear: Vec<_> = rows[2 * length - 1].iter().rev().copied().collect();
        let left: Vec<_> = rows.iter().rev().map(|r| r[0]).collect();
        self.border(down, rim[0], rim[1], &rows[0]);
        self.border(down, rim[1], rim[2], &right);
        self.border(down, rim[2], rim[3], &rear);
        self.border(down, rim[3], rim[0], &left);
    }

    // Only surviving bases break a strip, so hidden studs (even whole
    // rows) join the gaps without adding any triangles.
    fn strips(&mut self, down: bool, xs: Range<usize>, zs: Range<usize>, along_z: bool) {
        let (across, along, rows, cells) = if along_z {
            (self.x, self.z, xs, zs)
        } else {
            (self.z, self.x, zs, xs)
        };
        let r = if down {
            self.d.pocket_base_size
        } else {
            self.d.base_size
        } / 2.;
        let y = if down { 0. } else { self.height };
        let rect = |u0, u1, v0, v1| {
            if along_z {
                corners(u0, u1, v0, v1, y)
            } else {
                corners(v0, v1, u0, u1, y)
            }
        };
        let (start, end) = (along.edge(cells.start), along.edge(cells.end));
        let mut u = across.edge(rows.start);
        for i in rows.clone() {
            let (left, right) = (across.center(i) - r, across.center(i) + r);
            let mut v = start;
            for j in cells.clone() {
                let (x, z) = if along_z { (i, j) } else { (j, i) };
                if !down && self.hidden_stud(x, z) {
                    continue;
                }
                if v == start {
                    self.patch(down, rect(u, left, start, end));
                    u = right;
                }
                self.patch(down, rect(left, right, v, along.center(j) - r));
                v = along.center(j) + r;
            }
            if v != start {
                self.patch(down, rect(left, right, v, end));
            }
        }
        self.patch(down, rect(u, across.edge(rows.end), start, end));
    }

    // Both arms of the L share a single stud or pocket at the corner.
    pub(super) fn inner_deck(
        &mut self,
        down: bool,
        front: Point,
        joint: Point,
        left: Point,
        rim: Quad,
    ) {
        if !self.has_connectors(down) {
            // Join the inside and outside corners without splitting any wall edge.
            self.patch(down, [front, rim[1], rim[2], joint]);
            self.patch(down, [joint, rim[2], rim[3], left]);
            return;
        }
        let (nx, nz) = (self.x.count, self.z.count);
        let rear: Vec<_> = (0..nx).map(|x| self.feature(x, nz - 1, down)).collect();
        let mut right: Vec<_> = (0..nz - 1).map(|z| self.feature(nx - 1, z, down)).collect();
        let [a, b, c, _] = rear[nx - 1];
        let h = joint.y;
        if self.compact {
            // Carry the rightmost strip past the shared feature. The two
            // horizontal strips stop at its edge, avoiding an extra patch.
            let (x, z) = (self.x.half, self.z.half);
            self.patch(down, corners(b.x, x, -z, z, h));
            self.patch(down, corners(-x, b.x, c.z, z, h));
            self.patch(down, corners(-x, b.x, joint.z, a.z, h));
            self.patch(down, corners(joint.x, a.x, -z, joint.z, h));
            let (mut prev_x, mut prev_z) = (-x, -z);
            for base in rear {
                self.patch(down, corners(prev_x, base[0].x, a.z, c.z, h));
                prev_x = base[1].x;
            }
            for base in right {
                self.patch(down, corners(a.x, b.x, prev_z, base[0].z, h));
                prev_z = base[2].z;
            }
            self.patch(down, corners(a.x, b.x, prev_z, joint.z, h));
            return;
        }

        // For printing, join the feature bases along each arm. The two inner
        // border fans meet at the nearest corner of the shared feature.
        right.push(rear[nx - 1]);
        for pair in rear.windows(2) {
            self.patch(down, corners(pair[0][1].x, pair[1][0].x, a.z, c.z, h));
        }
        for pair in right.windows(2) {
            self.patch(down, corners(a.x, b.x, pair[0][3].z, pair[1][0].z, h));
        }
        let inner_rear: Vec<_> = rear
            .iter()
            .flat_map(|p| [p[0], p[1]])
            .take(2 * nx - 1)
            .collect();
        let inner_right: Vec<_> = right
            .iter()
            .rev()
            .flat_map(|p| [p[3], p[0]])
            .skip(1)
            .collect();
        let outer_right: Vec<_> = right.iter().flat_map(|p| [p[1], p[2]]).collect();
        let outer_rear: Vec<_> = rear.iter().rev().flat_map(|p| [p[2], p[3]]).collect();
        self.border(down, left, joint, &inner_rear);
        self.border(down, joint, front, &inner_right);
        self.border(down, front, rim[1], &[right[0][0], right[0][1]]);
        self.border(down, rim[1], rim[2], &outer_right);
        self.border(down, rim[2], rim[3], &outer_rear);
        self.border(down, rim[3], left, &[rear[0][3], rear[0][0]]);
    }
}
