//! Procedural assemblies of ordinary Frustum parts.
//!
//! X and Z use studs, Y uses Quad layers. A generator returns uncoloured
//! placements in local coordinates. Translate or turn them as a unit, then
//! assign colours to the main and accent pieces when building your model.

use crate::Brick;

mod dome;
mod masonry;

pub use dome::{dome, Profile, Smoothness};
pub use masonry::{arch, stairs, tower, wall};

/// One editable placement in a generated assembly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// Minimum grid corner, including after a turn.
    pub at: [i32; 3],
    /// Local dimensions, shape and orientation.
    pub brick: Brick,
    /// Apply the optional trim colour here.
    pub accent: bool,
}

impl Piece {
    /// A placement in the main colour.
    pub fn new(at: [i32; 3], brick: Brick) -> Self {
        Self {
            at,
            brick,
            accent: false,
        }
    }

    /// Mark this placement as trim.
    pub fn accent(mut self) -> Self {
        self.accent = true;
        self
    }

    /// World width and depth after rotation.
    pub fn footprint(self) -> [i32; 2] {
        let mut size = [i32::from(self.brick.studs_x), i32::from(self.brick.studs_z)];
        if self.brick.direction % 2 != 0 {
            size.swap(0, 1);
        }
        size
    }

    /// Turn clockwise about the vertical grid line through the origin.
    /// This also moves the minimum corner of a non-square brick.
    pub fn turned(mut self, turns: u8) -> Self {
        for _ in 0..turns % 4 {
            let [x, y, z] = self.at;
            self.at = [-z - self.footprint()[1], y, x];
            self.brick.direction = (self.brick.direction + 1) % 4;
        }
        self
    }

    /// Move the minimum corner, leaving the shape and direction unchanged.
    pub fn translated(mut self, offset: [i32; 3]) -> Self {
        self.at = std::array::from_fn(|i| self.at[i] + offset[i]);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotate_in_world_cells() {
        let p = Piece::new([-3, 5, 6], Brick::new(2, 4)).accent();
        let q = p.turned(1);
        assert_eq!(q.at, [-10, 5, -3]);
        assert_eq!(q.footprint(), [4, 2]);
        assert_eq!(q.turned(3), p);
        assert_eq!(p.turned(2).translated([7, -1, 0]).at, [8, 4, -10]);
    }
}
