use frustum_brick::{id::HAIR_COLORS, Brick, Figure, Lod, Pose, Shape, HAIR_STYLES, POSES};

#[test]
fn distant_figures_keep_their_pose_palette_and_ground_contact() {
    for hair_style in 0..HAIR_STYLES.len() as u8 {
        let figure = Figure {
            hair_style,
            hair_color: 3,
            arm_color: Some(0x33ccff),
            ..Figure::default()
        };
        let mut part = Brick {
            shape: Shape::Minifigure,
            figure,
            ..Brick::new(2, 1)
        };
        let full = part.mesh().unwrap();
        assert_eq!(full.positions, part.mesh_lod(Lod::Full).unwrap().positions);
        let mut count = full.triangle_count();
        for lod in [Lod::Medium, Lod::Low] {
            part.figure.pose = Pose::default();
            let standing = part.mesh_lod(lod).unwrap();
            assert!(standing.triangle_count() < count);
            count = standing.triangle_count();
            assert_eq!(standing.colors.len(), count);
            assert_eq!(standing.pocket_count, 0);
            for tint in [
                None,
                figure.arm_color,
                Some(figure.head_color),
                Some(figure.leg_color),
                Some(figure.hand_color),
            ] {
                assert!(standing.colors.contains(&tint));
            }
            assert_eq!(
                standing.colors.contains(&Some(HAIR_COLORS[3])),
                hair_style != 1
            );
            for name in POSES {
                part.figure.pose = Pose::named(name).unwrap();
                let mesh = part.mesh_lod(lod).unwrap();
                assert_eq!(mesh.colors, standing.colors);
                assert_eq!(mesh.positions == standing.positions, name == "standing");
                assert_eq!(
                    mesh.positions.iter().map(|p| p[1]).reduce(f32::min),
                    Some(0.)
                );
                assert!(mesh
                    .normals
                    .iter()
                    .all(|n| { (n.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 1e-5 }));
            }
        }
    }
}
