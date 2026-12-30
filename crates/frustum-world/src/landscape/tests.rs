use super::*;
use frustum_content::{Pack, Registry};
use std::{path::Path, sync::OnceLock};

fn world(seed: u32, version: u32) -> World {
    static PACK: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = PACK.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
        Registry::load(path).unwrap().compile().unwrap()
    });
    World::new_with_version(seed, Pack::from_bytes(bytes).unwrap(), version).unwrap()
}

#[test]
fn cancelled_horizon_does_not_generate_tiles() {
    let mut landscape = world(42, crate::GENERATOR_VERSION).landscape();
    assert_eq!(
        landscape.mesh_until([0, 0], || true).unwrap_err(),
        "Landscape render timed out",
    );
    assert!(landscape.chunks.is_empty());
}

#[test]
fn first_ring_matches_ground_and_water_and_closes_every_step() {
    for version in [1, crate::GENERATOR_VERSION] {
        check_first_ring(world(17_427, version));
    }
}

fn check_first_ring(mut world: World) {
    world.edit_terrain([-8, -8], 144).unwrap();
    // Includes an edited cliff, a snow-covered summit, banks and water.
    for chunk in [[-1, -1], [0, 0], [1, 0], [-1, 0]] {
        let mesh = tile(&world, chunk, 1).unwrap();
        let [ox, oz] = origin(chunk).unwrap();
        for z in 0..PLOTS {
            for x in 0..PLOTS {
                let p = [ox + x, oz + z];
                let col = world.column(p).unwrap();
                let top = col.surface.elevation as u8;
                let paint = col.ground_tone(world.seed(), p).unwrap();
                let rgb = BrickId::try_from(paint)
                    .unwrap()
                    .decode()
                    .color
                    .to_be_bytes();
                let [u, v] = [x, z].map(|i| (i * PLOT_STUDS) as u8);
                assert!(
                    mesh.0.as_chunks::<3>().0.iter().any(|tri| {
                        let attr = tri[0].attributes;
                        attr[1] == 127
                            && attr[4..7] == rgb[1..]
                            && (attr[7] != 255) == col.surface.water.is_some()
                            && tri.iter().all(|t| t.point[1] == top)
                            && tri.iter().any(|t| t.point[0] <= u && t.point[2] == v)
                            && tri
                                .iter()
                                .any(|t| t.point[0] >= u + 8 && t.point[2] == v + 8)
                    }),
                    "missing top at {p:?}"
                );
            }
        }
        if chunk == [-1, -1] {
            for (endpoint, normal) in [([0, 0, 8], [-127i8, 0, 0]), ([8, 0, 0], [0, 0, -127])] {
                assert!(mesh
                    .0
                    .iter()
                    .any(|v| v.point == endpoint && v.attributes[..3] == normal.map(|n| n as u8)));
            }
        }
    }
}

#[test]
fn coarser_tiles_keep_summit_and_reduce_geometry() {
    let world = world(17_427, 1);
    let mut previous = usize::MAX;
    for size in [1, 2, 4] {
        let mesh = tile(&world, [-1, -1], size).unwrap();
        assert!(mesh.0.len() < previous);
        previous = mesh.0.len();
        assert!(mesh
            .0
            .iter()
            .any(|v| v.point[1] == 115 && v.attributes[1] == 127));
    }
}

#[test]
fn trees_and_seeded_houses_have_distinct_silhouettes() {
    let world = world(26_289, 1);
    let mesh = tile(&world, [-1, 0], 1).unwrap();
    // Oak crown and the pitched roof of home--1x0.
    assert!(mesh.0.iter().any(|v| v.point == [60, 106, 20]));
    assert!(mesh
        .0
        .iter()
        .any(|v| v.point[1] == 115 && v.attributes[4..7] == [0x28, 0x7d, 0xa1]));
}

#[test]
fn rings_cover_every_visible_chunk_with_no_overlap_after_a_rebase() {
    for center in [[0, 0], [-13, 3]] {
        let mut covered = std::collections::BTreeSet::new();
        let limit = REACH + LANDSCAPE_DRIFT + 2;
        for dx in -limit..=limit {
            for dz in -limit..=limit {
                let chunk = [center[0] + dx, center[1] + dz];
                let Some(size) = step(center, chunk) else {
                    continue;
                };
                let span = (size / PLOTS).max(1);
                for i in 0..span {
                    for j in 0..span {
                        assert!(covered.insert([dx + i, dz + j]));
                    }
                }
            }
        }
        for dx in -REACH..=REACH {
            for dz in -REACH..=REACH {
                let nearest = |x: i32| (x.abs() - 1).max(0);
                if nearest(dx).pow(2) + nearest(dz).pow(2) > REACH.pow(2) {
                    continue;
                }
                for x in [-LANDSCAPE_DRIFT, 0, LANDSCAPE_DRIFT] {
                    for z in [-LANDSCAPE_DRIFT, 0, LANDSCAPE_DRIFT] {
                        assert!(covered.contains(&[dx + x, dz + z]));
                    }
                }
            }
        }
    }
}

#[test]
fn double_width_cells_cover_their_owners_even_at_the_grid_limit() {
    for chunk in [[-2, -2], [i32::MIN / PLOTS, i32::MAX / PLOTS - 1]] {
        let mesh = tile(&world(42, crate::GENERATOR_VERSION), chunk, 16).unwrap();
        assert!(mesh.0.iter().all(|v| v.attributes[3] == 2));
        assert!(mesh
            .0
            .iter()
            .any(|v| v.point[0] == 128 && v.point[2] == 128));
    }
}
