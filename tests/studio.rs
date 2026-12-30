//! Optional comparison with the JavaScript generator in this checkout.
//! Run with `cargo test --test studio -- --ignored` after `npm ci`.

use frustum_brick::{Brick, Dimensions, Height, Shape};
use std::process::Command;

#[test]
#[ignore = "requires Node.js and the Studio source and dependencies"]
fn vertex_buffers_match_studio() {
    // Use one Node process for all parts. Pass only numbers and booleans,
    // and read the raw Float32 buffers in the same order as the Rust mesh.
    let mut cases = Vec::new();
    let mut command = Command::new("node");
    command.args([
        "--input-type=module",
        "-e",
        r#"
        import { createFrustumBrickGeometry } from './src/frustum-brick.mjs';
        for (const arg of process.argv.slice(1)) {
            const [x,z,shapeType,quad,allowTJunctions,pitch,clearance,studHeight,
                   baseSize,angleDegrees,pocketBaseSize,includeBottomPockets] = JSON.parse(arg);
            const { attributes } = createFrustumBrickGeometry(x, z, {
                shapeType, height: quad ? 'quad' : 'full', allowTJunctions, pitch,
                clearance, studHeight, baseSize, angleDegrees, pocketBaseSize, includeBottomPockets,
            });
            for (const name of ['position','normal','uv']) {
                process.stdout.write(Buffer.from(attributes[name].array.buffer));
            }
        }
    "#,
    ]);
    let custom = Dimensions {
        pitch: 12.0,
        clearance: 0.4,
        stud_height: 3.0,
        base_size: 8.0,
        angle_degrees: 15.0,
        pocket_base_size: 7.8,
        include_bottom_pockets: true,
    };
    for shape in 0..=10 {
        for (x, z) in [
            (1, 1),
            (1, 5),
            (5, 1),
            (2, 2),
            (2, 4),
            (3, 3),
            (4, 1),
            (4, 3),
            (3, 5),
        ] {
            for height in [Height::Full, Height::Quad] {
                for d in [
                    Dimensions::default(),
                    custom,
                    Dimensions {
                        include_bottom_pockets: false,
                        ..custom
                    },
                ] {
                    for compact in [true, false] {
                        let part = Brick {
                            shape: Shape::try_from(shape).unwrap(),
                            height,
                            dimensions: d,
                            ..Brick::new(x, z)
                        };
                        cases.push((part, compact));
                        command.arg(format!(
                            "[{x},{z},{shape},{},{compact},{},{},{},{},{},{},{}]",
                            height == Height::Quad,
                            d.pitch,
                            d.clearance,
                            d.stud_height,
                            d.base_size,
                            d.angle_degrees,
                            d.pocket_base_size,
                            d.include_bottom_pockets
                        ));
                    }
                }
            }
        }
    }
    let output = command.output().expect("could not run Node.js");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut studio = output
        .stdout
        .chunks(4)
        .map(|bytes| f32::from_ne_bytes(bytes.try_into().unwrap()));
    for (part, compact) in cases {
        let mesh = if compact {
            part.mesh()
        } else {
            part.print_mesh()
        }
        .unwrap();
        let values = mesh
            .positions
            .iter()
            .flatten()
            .chain(mesh.normals.iter().flatten())
            .chain(mesh.uvs.iter().flatten());
        for (index, &value) in values.enumerate() {
            let expected = studio.next().unwrap();
            assert!(
                (value - expected).abs() <= 1e-6,
                "{part:?}, compact={compact}, float {index}: {value} vs {expected}"
            );
        }
    }
    assert!(studio.next().is_none());
}
