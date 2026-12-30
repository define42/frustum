use frustum_brick::{id::HAIR_COLORS, Brick, Error, Figure, Pose, Shape, HAIR_STYLES};
use std::collections::HashSet;

fn person(style: u8, color: u8, head: i16) -> Brick {
    Brick {
        shape: Shape::Minifigure,
        figure: Figure {
            hair_style: style,
            hair_color: color,
            pose: Pose {
                head,
                ..Pose::default()
            },
            ..Figure::default()
        },
        ..Brick::new(2, 1)
    }
}

#[test]
fn styles_add_closed_shells_that_turn_with_the_head() {
    let bare = person(1, 0, 0).mesh().unwrap();
    let mut counts = HashSet::new();
    for style in 0..HAIR_STYLES.len() as u8 {
        let mesh = person(style, 29, 0).print_mesh().unwrap();
        let turned = person(style, 29, 90).mesh().unwrap();
        assert!(counts.insert(mesh.triangle_count()));
        assert!(mesh.positions.starts_with(&bare.positions));
        assert_eq!(mesh.colors.contains(&Some(HAIR_COLORS[29])), style != 1);
        assert_eq!(mesh.colors, turned.colors);
        let hair = &mesh.positions[bare.positions.len()..];
        let mut edges = HashSet::new();
        for (face, t) in hair.chunks(3).enumerate() {
            let ids = [0, 1, 2].map(|i| t[i].map(|v| if v == 0. { 0 } else { v.to_bits() }));
            let offset = bare.positions.len() + face * 3;
            let mut winding = 0.;
            for i in 0..3 {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                assert!(edges.insert((ids[i], ids[j])));
                let [x, y, z] = t[i];
                assert!(y > 38., "hair extends below the neck");
                let [tx, ty, tz] = turned.positions[offset + i];
                assert_eq!(ty, y);
                assert!((tx + z).abs() < 1e-6 && (tz - x).abs() < 1e-6);
                winding += mesh.normals[offset][i]
                    * ((t[1][j] - t[0][j]) * (t[2][k] - t[0][k])
                        - (t[1][k] - t[0][k]) * (t[2][j] - t[0][j]));
            }
            assert!(
                winding > 0.,
                "degenerate or reversed face {face} of style {style}"
            );
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
    }
    for (style, color) in [(5, 0), (1, 32)] {
        assert_eq!(
            person(style, color, 0).mesh().unwrap_err(),
            Error::InvalidFigure
        );
    }
}

#[test]
#[ignore = "requires Node.js and the Studio source and dependencies"]
fn all_styles_match_studio_with_a_turned_head() {
    let output=std::process::Command::new("node").args(["--input-type=module","-e",r#"
        import { Color } from 'three';
        import { createFrustumBrickGeometry as geometry } from './src/frustum-brick.mjs';
        import { HAIR_STYLES, HAIR_COLORS } from './src/brick-id.mjs';
        for (const [style,hairStyle] of HAIR_STYLES.entries()) {
            const figure = { hairStyle, hairColor:HAIR_COLORS[31-style], pose:{head:-37} };
            const { attributes:a } = geometry(2,1,{shapeType:42, color:0x112233, figure});
            for (const key of ['position','normal']) process.stdout.write(Buffer.from(a[key].array.buffer));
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
    let mut studio = output
        .stdout
        .chunks(4)
        .map(|w| f32::from_ne_bytes(w.try_into().unwrap()));
    for style in 0..HAIR_STYLES.len() as u8 {
        let mesh = person(style, 31 - style, -37).mesh().unwrap();
        for &v in mesh.positions.iter().chain(&mesh.normals).flatten() {
            let other = studio.next().unwrap();
            assert!((v - other).abs() <= 1e-6, "style {style}: {v} vs {other}");
        }
        for tint in mesh.colors {
            assert_eq!(studio.next(), Some(tint.unwrap_or(0x112233) as f32));
        }
    }
    assert!(studio.next().is_none());
}
