use super::*;
use crate::{chunk_of, Input, MAX_FEATURE_PARTS, PAGE_CHUNKS};
use frustum_content::{Pack, Registry};
use std::{path::Path, sync::LazyLock};

fn pack() -> Pack {
    static DATA: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        Registry::load(path).unwrap().compile().unwrap()
    });
    Pack::from_bytes(&DATA).unwrap()
}

#[test]
fn shared_city_fits_every_chunk_and_page() {
    let world = World::new(201, pack()).unwrap();
    let site = world.sites.surveyed().next().unwrap();
    let streamed = world.replace_region(world.changes().clone()).unwrap();
    assert_eq!(
        streamed.building_destinations(),
        world.building_destinations()
    );
    assert_eq!(world.pack.resolve(site.name).unwrap().len(), 85_426);
    assert_eq!(site.size(), [51, 39]);
    let b = site.structure();
    assert_eq!(world.building_at(site.plot), Some(b.clone()));
    assert_eq!(world.building_size(&b.id), Some(site.size()));
    let feature = format!("building.{}", b.id);
    let mut total = 0;
    for plot in site.design.lots.iter() {
        assert!(plot.owned.len() <= MAX_FEATURE_PARTS);
        assert_eq!(plot.owned.len(), plot.coverage.parts.len());
        total += plot.owned.len();
    }
    let [x, z] = chunk_of(site.plot);
    let [w, d] = site.size().map(|n| (n + PLOTS - 1) / PLOTS);
    let mut exported = 0;
    let mut anchors = std::collections::HashSet::new();
    for cz in z..z + d {
        for cx in x..x + w {
            let chunk = world.chunk([cx, cz]).unwrap();
            assert_eq!(chunk.brick_ids().count(), chunk.parts.len());
            for id in chunk.brick_ids() {
                assert!(anchors.insert(id.anchor()), "{id:?}");
            }
            exported += chunk
                .parts
                .iter()
                .filter(|p| p.key.contains(&feature))
                .count();
        }
    }
    assert_eq!(exported, total);
    let pages =
        |c: i32, chunks: i32| c.div_euclid(PAGE_CHUNKS)..=(c + chunks - 1).div_euclid(PAGE_CHUNKS);
    for j in pages(z, d) {
        for i in pages(x, w) {
            let page = [i, j].map(|v| v * PAGE_CHUNKS);
            streamed.meshed_brick_page(page).unwrap();
            world.brick_page(page).unwrap();
        }
    }
    assert!(world.changes().buildings.is_empty() && world.changes().edits.is_empty());
}

#[test]
fn walk_from_the_alpine_approach_through_all_seven_circles() {
    let world = World::new(201, pack()).unwrap();
    let site = world.sites.surveyed().next().unwrap();
    let [u, v] = world.pack.footprint(site.name).unwrap().offset;
    let cx = f64::from(site.plot[0] * PLOT_STUDS + u);
    let cz = f64::from(site.plot[1] * PLOT_STUDS + v);
    let [x, z] = world.building_destinations()[0].1;
    let mut player = world
        .spawn_player([f64::from(x * PLOT_STUDS + 2), f64::from(z * PLOT_STUDS + 1)])
        .unwrap();
    // Route coordinates mark the minimum corner of a 2×1 foot grid.
    // Guide the real controller through each turn without jumping or warping.
    let mut walk = |x: i32, z: i32| {
        for _ in 0..600 {
            let state = player.state();
            let [u, _, v] = state.position;
            let delta = [cx + f64::from(x) + 1. - u, cz + f64::from(z) + 0.5 - v];
            if delta[0].hypot(delta[1]) < 0.12 {
                assert_eq!(state.respawns, 0);
                return state;
            }
            player.step(
                &world,
                Input {
                    movement: delta.map(|d| d.clamp(-1., 1.)),
                    ..Input::default()
                },
            );
        }
        panic!("blocked on the way to ({x}, {z}) at {:?}", player.state());
    };
    let gate = walk(-26, 172);
    assert!((gate.position[1] - f64::from(site.elevation + 5) / 3.).abs() < 1e-5);
    for level in 0..7 {
        let z = 172 - 24 * level;
        let (start, end) = match level {
            0 => (-26, 2),
            n if n % 2 == 1 => (10, 34),
            _ => (-11, -35),
        };
        if level > 0 {
            walk(start, z + 16);
            walk(start, z);
        }
        walk(end, z);
        let wall = walk(end, z - 8);
        assert!(wall.grounded);
        assert!((wall.position[1] - gate.position[1] - f64::from(level + 1) * 12.).abs() < 1e-5);
    }
}

#[test]
fn an_edit_suppresses_the_whole_generated_building_until_regeneration() {
    let mut world = World::new(201, pack()).unwrap();
    let city = world.sites.surveyed().next().unwrap().structure();
    let corner = [city.plot[0] + 50, city.plot[1] + 38];
    let earlier = world.changes().clone();
    world.edit_terrain(corner, 13).unwrap();
    assert_eq!(world.sample(corner).elevation, 13);
    assert_eq!(world.building_at(city.plot), None);
    assert!(world.building_destinations().is_empty());
    let mut restored = World::restore_region(world.changes().clone(), pack()).unwrap();
    assert!(restored.building_destinations().is_empty());
    restored.regenerate_chunk(chunk_of(corner)).unwrap();
    assert_eq!(restored.building_at(corner), Some(city));
    assert_eq!(restored.changes(), &earlier);
    let mut other = earlier;
    other.seed += 1;
    assert!(restored.replace_region(other).is_err());
    assert!(World::new_with_version(201, pack(), 1)
        .unwrap()
        .building_destinations()
        .is_empty());
}

#[test]
fn survey_on_both_scales() {
    for (w, entrance) in [
        (World::new(201, pack()).unwrap(), [-42, 215]),
        (World::configured(201, pack()).unwrap(), [-386, -689]),
    ] {
        assert_eq!(w.building_destinations(), [("minas-tirith", entrance)]);
        let site = w.sites.surveyed().next().unwrap();
        let base = w.generator.base_relief();
        let reference = terrain::sample(base, entrance, &w.pack).elevation;
        let (plot, size) = site.footprint();
        for p in plots(plot, size) {
            let s = terrain::sample(base, p, &w.pack);
            assert_eq!((s.biome, s.water), ("alpine", None));
            assert!(s.elevation.abs_diff(reference) <= 48);
        }
    }
}
