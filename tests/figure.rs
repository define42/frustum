use frustum_brick::id::{hair_color_index, BrickId, Parameters, HAIR_COLORS};
use frustum_brick::{Brick, Error, Figure, Height, Pose, Shape, POSES};
use std::collections::HashSet;

fn person(pose: Pose) -> Brick {
    Brick {
        shape: Shape::Minifigure,
        figure: Figure {
            pose,
            ..Figure::default()
        },
        ..Brick::new(2, 1)
    }
}

#[test]
fn id_stores_the_design_and_applies_defaults_to_the_figure() {
    let id: BrickId = "0x173000AB62498001".parse().unwrap();
    assert_eq!(id.decode().shape_type, 42);
    assert_eq!(id.brick().unwrap(), person(Pose::default()));
    let seated: BrickId = "0x173000AB62498462".parse().unwrap();
    let b = seated.brick().unwrap();
    assert_eq!(b.figure.pose, Pose::named("sitting").unwrap());
    assert_eq!(b.figure.hair_style, 2);
    assert_eq!(HAIR_COLORS[b.figure.hair_color as usize], 0x663d2a);
    assert_eq!(hair_color_index(0x653d2a), 3);
    let mut p = Parameters::new(1, 2, 0xffffff);
    p.shape_type = 42;
    assert!(BrickId::encode(p).is_err());
    p.studs_x = 2;
    p.studs_z = 1;
    p.figure.hair_color = 32;
    assert!(BrickId::encode(p).is_err());
    let mut invalid = person(Pose::default());
    invalid.height = Height::Quad;
    assert_eq!(invalid.mesh().unwrap_err(), Error::InvalidFigure);
    invalid.height = Height::Full;
    invalid.figure.pose.left_arm = 181;
    assert_eq!(invalid.mesh().unwrap_err(), Error::InvalidFigure);
    invalid.figure.pose = Pose::default();
    invalid.figure.leg_color = 0x1000000;
    assert_eq!(invalid.figure.validate(), Err(Error::InvalidFigure));
}

#[test]
fn all_figure_payloads_round_trip_with_fixed_mounting_dimensions() {
    for bits in 0..2048 {
        let id = BrickId::try_from(0x1730_00ab_6249_8000 | bits).unwrap();
        let p = id.decode();
        assert_eq!((p.studs_x, p.studs_z, p.height), (2, 1, Height::Full));
        assert_eq!(u64::from(p.figure.hair_style), bits & 31);
        assert_eq!(u64::from(p.figure.hair_color), (bits >> 5) & 31);
        assert_eq!(
            p.figure.pose.left_leg == 90 && p.figure.pose.right_leg == 90,
            bits & 1024 != 0
        );
        assert_eq!(BrickId::encode(p), Ok(id));
        assert_eq!(
            id.brick().is_ok(),
            (bits & 31) < frustum_brick::HAIR_STYLES.len() as u64
        );
    }
}

#[test]
fn articulated_parts_are_closed_with_consistent_winding_and_colors() {
    for name in POSES {
        let b = person(Pose::named(name).unwrap());
        let mesh = b.print_mesh().unwrap();
        assert_eq!(mesh.triangle_count(), 3296);
        assert_eq!(mesh.colors.len(), mesh.triangle_count());
        assert_eq!((mesh.stud_count, mesh.pocket_count), (0, 2));
        for tint in [None, Some(b.figure.head_color), Some(b.figure.leg_color)] {
            assert!(mesh.colors.contains(&tint));
        }
        let heights = mesh.positions.iter().map(|p| p[1]);
        assert_eq!(heights.clone().reduce(f32::min), Some(0.));
        if name == "standing" {
            assert_eq!(heights.reduce(f32::max), Some(160. / 3.));
        }

        // Separate closed shells meet at the joints. Every directed edge
        // must have a unique mate with opposite winding in the same shell.
        let mut edges = HashSet::new();
        for (tri, t) in mesh.positions.chunks(3).enumerate() {
            let ids = [0, 1, 2].map(|i| t[i].map(|v| if v == 0. { 0 } else { v.to_bits() }));
            let mut dot = 0.;
            for i in 0..3 {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                assert!(edges.insert((ids[i], ids[j])));
                dot += mesh.normals[3 * tri][i]
                    * ((t[1][j] - t[0][j]) * (t[2][k] - t[0][k])
                        - (t[1][k] - t[0][k]) * (t[2][j] - t[0][j]));
            }
            assert!(dot > 0., "degenerate or reversed face {tri}, {name}");
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
    }
}

#[test]
fn pose_precedes_direction_and_pockets_can_be_omitted() {
    let mut b = person(Pose::named("walking").unwrap());
    b.figure.arm_color = Some(0x0044cc);
    b.dimensions.include_bottom_pockets = false;
    let mesh = b.mesh().unwrap();
    assert!(mesh.colors.contains(&b.figure.arm_color));
    assert_eq!(mesh.pocket_count, 0);
    b.direction = 1;
    let turned = b.mesh().unwrap();
    for (&[x, y, z], &v) in mesh.positions.iter().zip(&turned.positions) {
        assert_eq!(v, [-z, y, x]);
    }
    assert_eq!(mesh.colors, turned.colors);
    assert!(Brick::default().mesh().unwrap().colors.is_empty());
}

#[test]
#[ignore = "requires Node.js and the Studio source and dependencies"]
fn all_poses_match_studio_including_vertex_colors() {
    let output=std::process::Command::new("node").args(["--input-type=module","-e",r#"
        import { Color } from 'three';
        import { createFrustumBrickGeometry as geometry } from './src/frustum-brick.mjs';
        import { POSES } from './src/minifigure.mjs';
        for (const pose of Object.keys(POSES)) {
            const { attributes: a } = geometry(2,1,{ shapeType:42, color:0x112233, figure:{pose} });
            for (const key of ['position','normal','uv']) process.stdout.write(Buffer.from(a[key].array.buffer));
            const tint = new Color();
            const colors = Float32Array.from({ length:a.color.count/3 }, (_,i) =>
                tint.fromBufferAttribute(a.color,3*i).getHex());
            process.stdout.write(Buffer.from(colors.buffer));
        }
    "#]).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut js = output
        .stdout
        .chunks(4)
        .map(|w| f32::from_ne_bytes(w.try_into().unwrap()));
    for name in POSES {
        let mesh = person(Pose::named(name).unwrap()).mesh().unwrap();
        let data = mesh
            .positions
            .iter()
            .flatten()
            .chain(mesh.normals.iter().flatten())
            .chain(mesh.uvs.iter().flatten());
        for (index, &v) in data.enumerate() {
            let other = js.next().unwrap();
            assert!(
                (v - other).abs() <= 1e-6,
                "{name} at {index}: {v} vs {other}"
            );
        }
        for tint in mesh.colors {
            assert_eq!(js.next(), Some(tint.unwrap_or(0x112233) as f32));
        }
    }
    assert!(js.next().is_none());
}
