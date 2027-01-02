use super::*;
use crate::{Palette, Plan, Structure};
use frustum_content::{Pack, Registry};
use std::{path::Path, sync::OnceLock};

fn world(seed: u32, version: u32) -> World {
    static PACK: OnceLock<Vec<u8>> = OnceLock::new();
    let bytes = PACK.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        Registry::load(path).unwrap().compile().unwrap()
    });
    World::new_with_version(seed, Pack::from_bytes(bytes).unwrap(), version).unwrap()
}

#[test]
fn first_ring_matches_ground_water_and_deck_and_closes_every_step() {
    for version in [1, crate::GENERATOR_VERSION] {
        check_first_ring(world(17_427, version));
    }
}

fn check_first_ring(mut world: World) {
    world.edit_terrain([-8, -8], crate::MAX_ELEVATION).unwrap();
    // Includes an edited cliff, a snow-covered summit, banks and water.
    for chunk in [[-1, -1], [0, 0], [1, 0], [-1, 0]] {
        let mesh = tile(&world, chunk, 1).unwrap();
        let [ox, oz] = origin(chunk).unwrap();
        for z in 0..PLOTS {
            for x in 0..PLOTS {
                let p = [ox + x, oz + z];
                let col = world.column(p).unwrap();
                let deck = col.surface.surface_id.is_some();
                let top = col.surface.elevation + i32::from(deck);
                let paint = if deck {
                    let tiles = world.pack().resolve(col.feature.unwrap().id).unwrap();
                    tiles[tiles.len() / 2].brick_id
                } else {
                    col.ground_tone(world.seed(), p).unwrap()
                };
                let params = BrickId::try_from(paint).unwrap().decode();
                let rgb = params.color.to_be_bytes();
                let code = if deck && params.emission > 0 {
                    2 + params.emission
                } else {
                    water_code(col.surface)
                };
                let [u, v] = [x, z].map(|i| i * PLOT_STUDS);
                assert!(
                    mesh.vertices.as_chunks::<3>().0.iter().any(|tri| {
                        let attr = tri[0].attributes;
                        attr[1] == 127
                            && attr[4..7] == rgb[1..]
                            && attr[7] == code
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
                    .vertices
                    .iter()
                    .any(|v| v.point == endpoint && v.attributes[..3] == normal.map(|n| n as u8)));
            }
        }
    }
}

#[test]
fn coarser_tiles_keep_summit_and_reduce_geometry() {
    let world = world(17_427, 1);
    let summit = world.sample([-7, -6]).elevation;
    let mut previous = usize::MAX;
    for size in [1, 2, 4] {
        let mesh = tile(&world, [-1, -1], size).unwrap();
        assert!(mesh.vertices.len() < previous);
        previous = mesh.vertices.len();
        assert!(mesh
            .vertices
            .iter()
            .any(|v| v.point[1] == summit && v.attributes[1] == 127));
    }
}

#[test]
fn trees_and_seeded_houses_have_distinct_silhouettes() {
    let world = world(32_423, 1);
    let mesh = tile(&world, [-1, 0], 1).unwrap();
    // Oak crown and the pitched roof of home--1x0.
    assert!(mesh.vertices.iter().any(|v| v.point == [60, 69, 36]));
    let house = world.home_in([-1, 0], None).unwrap().structure();
    let color = house.plan.colors()[2].to_be_bytes();
    let peaks = mesh
        .vertices
        .iter()
        .filter(|v| v.point[1] == house.elevation + 76 && v.attributes[4..7] == color[1..])
        .count();
    assert_eq!(house.plan.palette, Palette::Coastal);
    assert_eq!(peaks, 4); // One peak vertex per hip face.
}

#[test]
fn roof_pitch_and_coverage_survive_rotation_and_four_chunk_clipping() {
    let base = crate::MAX_ELEVATION - 128;
    let mut world = world(42, 1);
    for palette in [Palette::Classic, Palette::Coastal, Palette::Orchard] {
        for direction in 0..4 {
            let plan = Plan {
                palette,
                direction,
                ..Plan::default()
            };
            let color = plan.colors()[2].to_be_bytes();
            world
                .place_building(Structure {
                    template: None,
                    id: "roof".into(),
                    plot: [-1, -2],
                    elevation: base,
                    plan,
                })
                .unwrap();
            // The centre is at (4, -4), so each chunk has a different cut.
            for [cx, cz] in [[-1, -1], [0, -1], [-1, 0], [0, 0]] {
                let mut mesh = Mesh::default();
                features::buildings(&mut mesh, &world, [cx, cz], &[[0; SIDE]; SIDE]);
                let mut area = 0;
                for tri in mesh.vertices.as_chunks::<3>().0 {
                    if tri[0].attributes[4..7] != color[1..] || tri[0].point[1] < base + 52 {
                        continue;
                    }
                    let [[x, y], [u, v], [a, b]] = tri.each_ref().map(|p| {
                        let [x, h, z] = p.point;
                        assert!(x <= STUDS && z <= STUDS);
                        let dx = (cx * STUDS + x - 4).abs();
                        let dz = (cz * STUDS + z + 4).abs();
                        let (across, along) = if direction % 2 == 0 {
                            (dx, dz)
                        } else {
                            (dz, dx)
                        };
                        let drop = match palette {
                            Palette::Classic => across,
                            Palette::Orchard => along,
                            Palette::Coastal => dx.max(dz),
                        };
                        assert_eq!(h, base + 76 - 2 * drop);
                        [x, z]
                    });
                    let twice = (v - y) * (a - x) - (b - y) * (u - x);
                    assert!(twice > 0);
                    area += twice / 2;
                }
                let width = if cx < 0 { 8 } else { 16 };
                let depth = if cz < 0 { 16 } else { 8 };
                assert_eq!(area, width * depth);
            }
        }
    }
}

#[test]
fn white_tower_keeps_its_height_across_all_skyline_resolutions() {
    let world = world(201, crate::GENERATOR_VERSION);
    let [x, z] = world.building_destinations()[0].1;
    let city = world.building_at([x, z - 1]).unwrap();
    let [u, v] = world
        .pack()
        .footprint(city.template.as_deref().unwrap())
        .unwrap()
        .offset;
    let center = crate::chunk_of([city.plot[0] + u / PLOT_STUDS, city.plot[1] + v / PLOT_STUDS]);
    let peak = |mesh: &Mesh| mesh.vertices.iter().map(|v| v.point[1]).max().unwrap();
    let tower = peak(&tile(&world, center, 1).unwrap());
    assert!(tower > 255);
    for size in [2, 4, 8] {
        assert_eq!(peak(&tile(&world, center, size).unwrap()), tower);
    }
    let pair = center.map(|n| n.div_euclid(2) * 2);
    let mesh = tile(&world, pair, 16).unwrap();
    assert_eq!(peak(&mesh), tower);
    assert!(mesh.vertices.iter().all(|v| v.attributes[3] == 2));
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
        assert!(mesh.vertices.iter().all(|v| v.attributes[3] == 2));
        assert!(mesh
            .vertices
            .iter()
            .any(|v| v.point[0] == 128 && v.point[2] == 128));
    }
}

#[test]
fn distant_cliffs_join_below_sea_level_across_chunk_edges() {
    let mut world = world(42, crate::GENERATOR_VERSION);
    world.edit_terrain([7, 3], crate::MIN_ELEVATION).unwrap();
    world.edit_terrain([8, 3], -300).unwrap();
    let bytes = world.landscape().mesh([0, 0]).unwrap();
    let mut heights = Vec::new();
    for v in bytes.chunks_exact(16) {
        let coord = |i: usize| i32::from(i16::from_le_bytes([v[i], v[i + 1]]));
        if coord(0) == STUDS
            && (24..=32).contains(&coord(4))
            && v[8] == (-127i8) as u8
            && v[6..8] == [0, 0]
        {
            heights.push(coord(2) + crate::elevation(crate::STREET_LEVEL));
        }
    }
    heights.sort_unstable();
    heights.dedup();
    assert_eq!(heights, [crate::MIN_ELEVATION, -300]);
}
