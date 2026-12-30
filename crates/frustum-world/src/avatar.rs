//! Poses of the explorer's type-42 figure, in studs about the boot midpoint.
use frustum_brick::{Brick, Figure, Pose, Shape};

// Head, left and right shoulders, left and right hips, in degrees. The hips
// swing about a 1.625-stud pivot. From +43° to -43° a boot covers 2.2 studs.
// The second half of the walking cycle exchanges the supporting leg.
const FRAMES: [[i16; 5]; 16] = [
    [0, -4, -4, 0, 0],      // rest
    [-6, -37, 39, 43, -43], // walk
    [-4, -23, 24, 20, -31],
    [0, 1, 3, 0, -4],
    [4, 26, -21, -20, 29],
    [6, 39, -37, -43, 43],
    [4, 24, -23, -31, 20],
    [0, 3, 1, -4, 0],
    [-4, -21, 26, 29, -20],
    [-7, -27, 62, 49, -30],  // launch
    [-11, 25, 117, 40, -17], // reach
    [4, 59, 71, 20, 5],      // descend
    [-18, 3, -9, 0, 0],      // idle glances
    [15, -9, 3, 0, 0],
    [6, 80, 14, -25, 30], // alternate reaches and kicks while treading water
    [-6, 14, 80, 30, -25],
];

/// The explorer's type-42 figure. Frame 0 is rest, 1–8 walk and 9–11 jump. 12–13 glance and 14–15 swim.
pub fn avatar_brick(frame: i32) -> Result<Brick, String> {
    let &[head, left_arm, right_arm, left_leg, right_leg] =
        FRAMES.get(frame as usize).ok_or("Unknown explorer pose")?;
    let mut brick = Brick::new(2, 1);
    brick.shape = Shape::Minifigure;
    brick.dimensions.include_bottom_pockets = false;
    brick.figure = Figure {
        head_color: 0xf3b080,
        arm_color: Some(0xff9827),
        hand_color: 0x233d58,
        leg_color: 0x245695,
        hair_style: 2, // swept
        hair_color: 3, // chestnut
        pose: Pose {
            head,
            left_arm,
            right_arm,
            left_leg,
            right_leg,
        },
    };
    Ok(brick)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn mesh(frame: i32, rigged: bool) -> Result<Vec<u8>, String> {
    use frustum_brick::FigurePart::*;
    const JACKET: u32 = 0xff4734;
    let brick = avatar_brick(frame)?;
    let (mesh, parts) = if rigged {
        brick.figure_mesh_with_parts()
    } else {
        brick.mesh().map(|mesh| (mesh, Vec::new()))
    }
    .map_err(|e| e.to_string())?;
    // Renderer vertex colours are linear. Convert the 256 channel values once
    // per frame instead of evaluating a power for every vertex.
    let linear: [f32; 256] = std::array::from_fn(|i| {
        let c = i as f32 / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let stride = if rigged { 40 } else { 36 };
    let mut bytes = Vec::with_capacity(mesh.positions.len() * stride);
    for (i, ([x, y, z], [nx, ny, nz])) in mesh.positions.into_iter().zip(mesh.normals).enumerate() {
        let [_, r, g, b] = mesh.colors[i / 3].unwrap_or(JACKET).to_be_bytes();
        let [r, g, b] = [r, g, b].map(|c| linear[c as usize]);
        for value in [x / 10., y / 10., z / 10., nx, ny, nz, r, g, b] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        if rigged {
            // Share one yaw influence per rigid part across the entire pose atlas.
            let influence: f32 = match parts[i / 3] {
                Pelvis | LeftLeg | RightLeg => 1.,
                Torso | LeftArm | RightArm => 0.6,
                Head => 0.,
            };
            bytes.extend_from_slice(&influence.to_le_bytes());
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poses_have_matching_vertices_and_grounded_feet() {
        let rest = mesh(0, false).unwrap();
        assert!(!rest.is_empty() && rest.len().is_multiple_of(108));
        for frame in 0..FRAMES.len() {
            let data = mesh(frame as i32, false).unwrap();
            assert_eq!(data.len(), rest.len());
            if frame != 0 {
                assert_ne!(data, rest);
            }
            let mut bottom = f32::INFINITY;
            let mut top = 0_f32;
            for (p, base) in data
                .as_chunks::<36>()
                .0
                .iter()
                .zip(rest.as_chunks::<36>().0)
            {
                assert_eq!(&p[24..], &base[24..]); // Same materials through the morph.
                let [x, y, z, nx, ny, nz, r, g, b] = std::array::from_fn(|i| {
                    f32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap())
                });
                assert!(x.abs() <= 1.61 && z.abs() <= 1.71);
                assert!((nx * nx + ny * ny + nz * nz - 1.).abs() < 1e-5);
                assert!([r, g, b].iter().all(|v| (0.0..=1.0).contains(v)));
                bottom = bottom.min(y);
                top = top.max(y);
            }
            assert_eq!(bottom, 0.);
            assert!((5.5..5.75).contains(&top));
        }
        assert!(mesh(-1, false).is_err() && mesh(FRAMES.len() as i32, false).is_err());
    }

    #[test]
    fn neutral_rig_keeps_mesh_order_and_rotates_whole_parts() {
        let neutral = mesh(0, true).unwrap();
        let rest = mesh(0, false).unwrap();
        let (_, parts) = avatar_brick(0).unwrap().figure_mesh_with_parts().unwrap();
        assert_eq!(neutral.len(), parts.len() * 120);
        assert_eq!(rest.len(), parts.len() * 108);
        let mut turns = Vec::new();
        for (i, vertex) in neutral.chunks_exact(40).enumerate() {
            assert_eq!(&vertex[..36], &rest[i * 36..(i + 1) * 36]);
            turns.push(f32::from_le_bytes(vertex[36..].try_into().unwrap()));
        }
        // Pelvis, jacket, each leg and arm in turn, then head and hair.
        turns.dedup();
        assert_eq!(turns, [1., 0.6, 1., 0.6, 1., 0.6, 0.]);
        for frame in 1..FRAMES.len() {
            let (_, posed) = avatar_brick(frame as i32)
                .unwrap()
                .figure_mesh_with_parts()
                .unwrap();
            assert_eq!(parts, posed);
        }
    }
}
