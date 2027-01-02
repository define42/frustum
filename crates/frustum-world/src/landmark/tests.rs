use super::*;
use crate::{chunk_of, Edit, Input, Plan, Structure, MAX_FEATURE_PARTS, PAGE_CHUNKS};
use frustum_content::{Pack, Registry};
use std::path::Path;

fn pack() -> Pack {
    static DATA: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
        Registry::load(path).unwrap().compile().unwrap()
    });
    Pack::from_bytes(&DATA).unwrap()
}

#[test]
fn shared_city_fits_every_chunk_and_page() {
    let world = World::new(201, pack()).unwrap();
    let site = world.landmark.unwrap();
    let streamed = World::restore_region(world.changes().clone(), pack()).unwrap();
    assert_eq!(streamed.minas_tirith_approach(), Some([-32, 238]));
    assert_eq!(parts().count(), 85_426);
    let mut total = 0;
    for (n, plot) in PLOTS_BY_SITE.iter().enumerate() {
        assert!(plot.owned.len() <= MAX_FEATURE_PARTS);
        assert_eq!(plot.owned.len(), plot.coverage.parts.len());
        let present = !plot.owned.is_empty() || !plot.incoming.is_empty();
        assert_eq!(present, roof(n).0 > 0);
        total += plot.owned.len();
    }
    let [x, z] = chunk_of(site.origin);
    let chunks = SIDE / PLOTS;
    let mut exported = 0;
    let mut anchors = std::collections::HashSet::new();
    for cz in z..z + chunks {
        for cx in x..x + chunks {
            let chunk = world.chunk([cx, cz]).unwrap();
            assert_eq!(chunk.brick_ids().count(), chunk.parts.len());
            for id in chunk.brick_ids() {
                assert!(anchors.insert(id.anchor()), "{id:?}");
            }
            exported += chunk
                .parts
                .iter()
                .filter(|p| p.key.contains(FEATURE))
                .count();
        }
    }
    assert_eq!(exported, total);
    let pages = |c: i32| c.div_euclid(PAGE_CHUNKS)..=(c + chunks - 1).div_euclid(PAGE_CHUNKS);
    for j in pages(z) {
        for i in pages(x) {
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
    let site = world.landmark.unwrap();
    let [cx, cz] = site
        .origin
        .map(|p| f64::from((p + SIDE / 2) * crate::PLOT_STUDS));
    let mut player = world.spawn_player([cx - 26., cz + 225.]).unwrap();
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
fn edits_cannot_clip_a_city_and_legacy_conflicts_survive_region_filtering() {
    let mut world = World::new(201, pack()).unwrap();
    let plot = world.minas_tirith_approach().unwrap();
    assert!(world.edit_terrain(plot, 13).is_err());
    let building = Structure {
        template: None,
        id: "lodge".into(),
        plot,
        elevation: 72,
        plan: Plan::default(),
    };
    assert!(world.place_building(building.clone()).is_err());
    let mut legacy = world.changes().clone();
    legacy.buildings.push(building);
    let restored = World::restore(legacy, pack()).unwrap();
    assert_eq!(restored.building_at(plot).unwrap().id, "lodge");
    assert_eq!(restored.minas_tirith_approach(), None);
    let mut legacy = world.changes().clone();
    legacy.edits.push(Edit {
        column: None,
        plot,
        elevation: Some(13),
        template: None,
        paving: None,
    });
    let restored = World::restore(legacy, pack()).unwrap();
    assert_eq!(restored.sample(plot).elevation, 13);
    let mut snapshot = restored.changes().clone();
    snapshot.edits.clear();
    let filtered = serde_json::from_slice(&serde_json::to_vec(&snapshot).unwrap()).unwrap();
    assert_eq!(
        World::restore_region(filtered, pack())
            .unwrap()
            .minas_tirith_approach(),
        None
    );
    assert_eq!(
        World::new_with_version(201, pack(), 1)
            .unwrap()
            .minas_tirith_approach(),
        None
    );
}
