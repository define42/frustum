use crate::{Brick, Height, Shape};

impl Brick {
    /// Can an opaque piece hide a standard stud directly underneath this
    /// local (unrotated) grid cell? Only count flat contact areas. The
    /// thin edge of a Quad roof can leave the stud tip visible.
    pub fn covers_stud(&self, x: u8, z: u8) -> bool {
        if x >= self.studs_x || z >= self.studs_z {
            return false;
        }
        let rear = self.studs_z > 1 && z == self.studs_z - 1;
        let side = self.studs_x > 1 && x == self.studs_x - 1;
        match self.shape {
            Shape::Brick | Shape::Tile => true,
            Shape::Slope | Shape::InnerCorner | Shape::ConvexCorner | Shape::RidgeTile => {
                // Pocketed roofs have a raised toe. Without pockets, only
                // the flat landing on a Quad is guaranteed deep enough.
                self.height == Height::Full
                    || self.dimensions.include_bottom_pockets
                    || self.has_stud(x, z)
            }
            Shape::InvertedSlope => rear,
            Shape::ConvexInvertedSlope => rear && side,
            Shape::InvertedInnerCorner => rear || side,
            Shape::ArchBrick => self.studs_x >= 3 && (x == 0 || side),
            Shape::RoundBrick => self.round_connector(x, z),
            Shape::Door | Shape::Minifigure => false,
        }
    }
}
