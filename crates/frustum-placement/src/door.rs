//! The placement stays on its mounting grid, even when the leaf swings into
//! the neighbouring plot. Share one pivot calculation across all consumers.
use crate::Placement;
use frustum_brick::{id::BrickId, Shape, DOOR_HEIGHT, DOOR_INSET};

fn pivot(direction: u8) -> [f64; 2] {
    match direction {
        0 => [DOOR_INSET, 0.5],
        1 => [0.5, DOOR_INSET],
        2 => [4. - DOOR_INSET, 0.5],
        _ => [0.5, 4. - DOOR_INSET],
    }
}

fn swing_offset(start: u8, swing: i8) -> (u8, [f64; 2]) {
    let end = (i16::from(start) + i16::from(swing)).rem_euclid(4) as u8;
    let hinge = pivot(start);
    let turned = pivot(end);
    (end, std::array::from_fn(|i| hinge[i] - turned[i]))
}

impl Placement {
    /// Mesh ID for the current orientation and offset in studs from the
    /// mounting corner. Keep the hinge at the same point in both poses.
    pub fn posed(&self) -> (u64, [f64; 2]) {
        if self.swing == 0 {
            return (self.brick_id, [0.; 2]);
        }
        let mut p = BrickId::try_from(self.brick_id)
            .expect("validated door")
            .decode();
        debug_assert_eq!(p.shape_type, Shape::Door as u8);
        let (direction, delta) = swing_offset(p.direction, self.swing);
        p.direction = direction;
        (BrickId::encode(p).expect("valid rotated door").raw(), delta)
    }

    /// The panel and pulls in the current pose, relative to the installed
    /// corner in studs. The lowest Quad layer belongs to the optional tile.
    pub fn door_bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        let p = BrickId::try_from(self.brick_id).ok()?.decode();
        if p.shape_type != Shape::Door as u8 {
            return None;
        }
        let (direction, [x, z]) = swing_offset(p.direction, self.swing);
        let (u, v, w, d) = if direction % 2 == 0 {
            (0., 0.36, 4., 0.64)
        } else {
            (0.36, 0., 0.64, 4.)
        };
        Some((
            [x + u, 1. / 3., z + v],
            [x + w, f64::from(DOOR_HEIGHT) / 3., z + d],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_brick::id::Parameters;

    #[test]
    fn opening_keeps_the_hinge_fixed_in_every_orientation() {
        for direction in 0..4 {
            let mut params = Parameters::new(4, 1, 0x287da1);
            params.shape_type = Shape::Door as u8;
            params.door_design = 4;
            params.handle_color = 31;
            params.direction = direction;
            let brick_id = BrickId::encode(params).unwrap().raw();
            for swing in [-1, 0, 1] {
                let p = Placement {
                    key: "side".into(),
                    at: [0; 3],
                    brick_id,
                    swing,
                };
                let (id, delta) = p.posed();
                let pose = BrickId::try_from(id).unwrap().decode();
                assert_eq!(pose.door_design, 4);
                assert_eq!(pose.handle_color, 31);
                assert_eq!(
                    pose.direction,
                    (direction as i8 + swing).rem_euclid(4) as u8
                );
                let (lo, hi) = p.door_bounds().unwrap();
                for (i, axis) in [0, 2].into_iter().enumerate() {
                    let hinge = pivot(direction)[i];
                    assert!((pivot(pose.direction)[i] + delta[i] - hinge).abs() < 1e-8);
                    assert!(lo[axis] < hinge && hi[axis] > hinge);
                }
            }
        }
    }
}
