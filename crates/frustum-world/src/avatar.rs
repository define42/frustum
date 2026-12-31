//! Poses of the explorer's type-42 figure, in studs about the boot midpoint.
use frustum_brick::{Brick, Figure, FigurePart, Mesh, Pose, Shape};

// Head, left and right shoulders, left and right hips, in degrees. The hip
// angles also supply a static approximation for brick-only scene exports.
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

// Bake the longest stride once, in studs. The renderer blends these poses
// toward rest for a shorter walk or backstep. During stance each frame moves
// the sole back exactly one quarter step, so linear interpolation between
// frames cancels forward motion even at low frame rates.
fn ground_pose(mesh: &mut Mesh, parts: &[FigurePart], phase: usize, denim: u32) {
    use frustum_brick::FigurePart::*;
    const STEP: f32 = 2.5;
    const HIP: f32 = 1.625;
    const ANKLE: f32 = 0.445;
    let balance = [0., 0.7, 1., 0.7, 0., -0.7, -1., -0.7][phase];
    let sway = 0.095 * balance;
    let dip = -0.10 * (1. - balance * balance);
    for (i, part) in parts.iter().enumerate() {
        let leg = match part {
            LeftLeg => Some(phase),
            RightLeg => Some((phase + 4) % 8),
            _ => None,
        };
        let range = 3 * i..3 * i + 3;
        let points = &mut mesh.positions[range.clone()];
        let Some(t) = leg else {
            for p in points {
                p[0] += 10. * sway;
                p[1] += 10. * dip;
            }
            continue;
        };
        let travel = STEP * [0.5, 0.25, 0., -0.25, -0.5, -0.4, 0., 0.4][t];
        let lift = [0., 0., 0., 0., 0., 0.21, 0.40, 0.21][t];
        // The entire boot (rim, trim and sole) translates as a rigid unit.
        // Only the denim between ankle and hip changes inclination.
        if mesh.colors[i] != Some(denim) {
            for p in points {
                p[1] += 10. * lift;
                p[2] += 10. * travel;
            }
            continue;
        }
        let rise = HIP + dip - ANKLE - lift;
        let length = rise.hypot(travel);
        let (sin, cos) = (-travel / length, rise / length);
        for [x, y, z] in points {
            let h = (*y / 10. - ANKLE) / (HIP - ANKLE);
            *x += 10. * h * sway;
            *y = 10. * (ANKLE + lift + h * rise) - *z * sin;
            *z = 10. * travel * (1. - h) + *z * cos;
        }
        // Inverse transpose of the shin transform, once per flat triangle.
        let [nx, ny, nz] = mesh.normals[range.start];
        let along = (ny * (HIP - ANKLE) - sway * nx) / length;
        let normal = [nx, cos * along - sin * nz, sin * along + cos * nz];
        let scale = normal.iter().map(|n| n * n).sum::<f32>().sqrt().recip();
        mesh.normals[range].fill(normal.map(|n| n * scale));
    }
}

/// Full-detail explorer pose in millimetres with a custom sRGB sleeve colour.
/// The caller supplies the jacket colour for unpainted triangles.
pub fn avatar_mesh(frame: i32, arm_color: u32) -> Result<Mesh, String> {
    posed_mesh(frame, false, Some(arm_color)).map(|(mesh, _)| mesh)
}

fn posed_mesh(
    frame: i32,
    rigged: bool,
    arm_color: Option<u32>,
) -> Result<(Mesh, Vec<FigurePart>), String> {
    let mut brick = avatar_brick(frame)?;
    if arm_color.is_some() {
        brick.figure.arm_color = arm_color;
    }
    let step = (1..=8).contains(&frame);
    if step {
        // Start the leg rig from the unrotated boot. Full reach is a sprint,
        // with a stronger shoulder drive than the normal walking pose.
        let pose = &mut brick.figure.pose;
        pose.left_leg = 0;
        pose.right_leg = 0;
        pose.left_arm = pose.left_arm * 4 / 3;
        pose.right_arm = pose.right_arm * 4 / 3;
    }
    let (mut mesh, parts) = if rigged || step {
        brick.figure_mesh_with_parts()
    } else {
        brick.mesh().map(|mesh| (mesh, Vec::new()))
    }
    .map_err(|e| e.to_string())?;
    if step {
        ground_pose(
            &mut mesh,
            &parts,
            frame as usize - 1,
            brick.figure.leg_color,
        );
    }
    Ok((mesh, parts))
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) fn mesh(frame: i32, rigged: bool) -> Result<Vec<u8>, String> {
    use frustum_brick::FigurePart::*;
    const JACKET: u32 = 0xff4734;
    let (mesh, parts) = posed_mesh(frame, rigged, None)?;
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
                // Sprint reach includes the full level boot and lateral sway.
                assert!(x.abs() <= 1.71 && z.abs() <= 1.76, "{frame}: {x}, {z}");
                assert!((nx * nx + ny * ny + nz * nz - 1.).abs() < 1e-5);
                assert!([r, g, b].iter().all(|v| (0.0..=1.0).contains(v)));
                bottom = bottom.min(y);
                top = top.max(y);
            }
            assert_eq!(bottom, 0.);
            assert!((5.5..5.75).contains(&top), "{frame}: {top}");
        }
        assert!(mesh(-1, false).is_err() && mesh(FRAMES.len() as i32, false).is_err());
    }

    #[test]
    fn interpolated_stance_is_level_and_fixed_while_the_other_boot_clears_the_ground() {
        let poses: Vec<_> = (0..=8).map(|f| mesh(f, false).unwrap()).collect();
        let point = |frame: usize, vertex: usize| -> [f32; 3] {
            std::array::from_fn(|axis| {
                let i = vertex * 36 + axis * 4;
                f32::from_le_bytes(poses[frame][i..i + 4].try_into().unwrap())
            })
        };
        let (_, parts) = avatar_brick(0).unwrap().figure_mesh_with_parts().unwrap();
        let belt = parts
            .iter()
            .position(|&part| part == frustum_brick::FigurePart::Pelvis)
            .unwrap()
            * 3;
        assert!(point(3, belt)[0] > point(0, belt)[0] + 0.08);
        assert!(point(7, belt)[0] < point(0, belt)[0] - 0.08);
        assert!(point(3, belt)[1] > point(1, belt)[1] + 0.08);
        for i in 0..poses[0].len() / 36 {
            let [x, y, z] = point(0, i);
            if y != 0. {
                continue;
            }
            // Check every sole vertex, including both ends of each boot.
            let offset = if x > 0. { 0 } else { 4 };
            for step in [1.6_f32, 2., 2.5] {
                for sample in 0..=40 {
                    let phase = sample as f32 / 10.;
                    let j = offset + phase as usize;
                    let a = point(1 + j % 8, i);
                    let b = point(1 + (j + 1) % 8, i);
                    let travel = (a[2] - z + (b[2] - a[2]) * phase.fract()) * step / 2.5;
                    let world_z = travel + phase * step / 4.;
                    assert!((world_z - step / 2.).abs() < 1e-5);
                    assert_eq!([a[0], a[1]], [x, 0.]);
                }
                assert!(point(1 + (offset + 6) % 8, i)[1] * step / 2.5 > 0.24);
            }
        }
    }

    #[test]
    fn neutral_rig_keeps_mesh_order_and_rotates_whole_parts() {
        let neutral = mesh(0, true).unwrap();
        let rest = mesh(0, false).unwrap();
        let (_, parts) = avatar_brick(0).unwrap().figure_mesh_with_parts().unwrap();
        assert_eq!(neutral.len(), parts.len() * 120);
        assert_eq!(rest.len(), parts.len() * 108);
        let mut turns = Vec::new();
        for (i, vertex) in neutral.as_chunks::<40>().0.iter().enumerate() {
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
