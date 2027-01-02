#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::id::BrickId;
use frustum_content::{
    Asset,
    FormationKind::{Basin, Channel, Crater},
    Pack, Registry,
};
use frustum_physics::{Input, Player};
use frustum_world::{chunk_of, World};
use std::path::Path;

fn registry() -> Registry {
    Registry::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content"))
        .unwrap()
}

fn world() -> World {
    let bytes = registry().compile().unwrap();
    World::new(17427, Pack::from_bytes(&bytes).unwrap()).unwrap()
}

#[test]
fn formation_chance_applies_to_whole_sites_including_arches_and_lake_caves() {
    let assets = registry();
    let pack = |chance| {
        let definitions = assets.iter().cloned().map(|mut asset| {
            if let Asset::Biome { world, .. } = &mut asset {
                world.formation_chance = chance;
            }
            asset
        });
        Pack::from_bytes(&Registry::new(definitions)?.compile()?)
    };
    assert!(pack(101).unwrap_err().contains("formationChance"));

    // This crater's cell rolls 26. Its channel and outlet cross two seams.
    let rejected = World::new(17427, pack(26).unwrap()).unwrap();
    let accepted = World::new(17427, pack(27).unwrap()).unwrap();
    for (p, kind) in [([10, -12], Crater), ([7, -7], Channel), ([10, 0], Basin)] {
        assert_eq!(rejected.sample(p).formation, None);
        assert_eq!(accepted.sample(p).formation, Some(kind));
    }

    let enabled = World::new(201, pack(100).unwrap()).unwrap();
    let disabled = World::new(201, pack(0).unwrap()).unwrap();
    let arch = [-106, 86];
    let lake = [-137, 43];
    assert_eq!(enabled.sample(arch).formation_id, Some("wind-gate"));
    assert_eq!(disabled.sample(arch).formation_id, None);
    assert!(enabled.sample(lake).cave_entrance.is_some());
    assert!(disabled.sample(lake).cave_entrance.is_none());
    assert!(disabled.sample(lake).lake_level.is_none());
}

#[test]
fn glacier_ice_is_walkable_from_basin_to_channel_across_chunks() {
    let bytes = registry().compile().unwrap();
    let w = World::new(80, Pack::from_bytes(&bytes).unwrap()).unwrap();
    let mut player = w.spawn_player([100., 12.]).unwrap();
    let height = 47. / 3.;
    assert_eq!(player.state().position, [100., height, 12.]);
    let north = Input {
        movement: [0., -1.],
        sprint: true,
        ..Default::default()
    };
    for z in (-5..=1).rev() {
        let surface = w.sample([12, z]);
        assert_eq!(surface.biome, "glacier");
        assert_eq!(
            surface.formation,
            Some(if z >= -2 { Basin } else { Channel })
        );
        assert_eq!(surface.surface_id, Some("ice"));
        assert!(surface.water.is_none());
    }
    for _ in 0..210 {
        player.step(&w, north);
        let state = player.state();
        assert!(state.grounded);
        assert_eq!(state.position[1], height);
        assert_eq!(state.health, 100);
        assert_eq!(state.respawns, 0);
    }
    assert!(player.state().position[2] < -32.);
}

#[test]
fn the_crater_drains_across_chunks_into_a_level_pool() {
    let w = world();
    let crest = w.sample([10, -18]).elevation;
    assert_eq!(crest, 56);
    let mut previous = 7;
    for (p, kind) in [
        ([10, -12], Crater),
        ([9, -10], Crater),
        ([9, -9], Channel),
        ([8, -8], Channel),
        ([7, -7], Channel),
        ([7, -6], Channel),
        ([7, -5], Channel),
        ([8, -4], Channel),
        ([9, -3], Channel),
        ([10, -2], Channel),
        ([10, -1], Basin),
        ([10, 0], Basin),
        ([11, 1], Basin),
    ] {
        let v = w.visible_plot(p).unwrap();
        assert_eq!(v.surface.formation, Some(kind), "{p:?}");
        assert_eq!(v.surface.surface_id, Some("lava"));
        assert!(v.surface.water.is_none() && v.shore.is_none() && v.basin.is_none() && !v.beach);
        let y = v.surface.elevation;
        assert!((0..=3).contains(&(previous - y)));
        if kind == Crater {
            // The one-Quad lava tiles sit on the supporting terrain.
            assert_eq!(crest - (y + 1), 48);
        }
        if kind == Basin {
            assert_eq!(y, 5);
        }
        previous = y;
        let f = v.feature.unwrap();
        assert_eq!(f.offset, [0, 0]);
        assert!(f
            .parts
            .iter()
            .all(|p| BrickId::try_from(p.brick_id).unwrap().decode().emission > 0));
        assert!(Player::spawn(
            &w,
            [
                f64::from(p[0] * 8 + 4),
                f64::from(y + 1) / 3.,
                f64::from(p[1] * 8 + 4)
            ]
        )
        .is_err());
    }
    // From the inner wall to the undisturbed outer slope on the east.
    assert_eq!(w.sample([16, -12]).elevation, 50);
    assert_eq!(w.sample([17, -12]).elevation, 54);
    let columns = (5..18)
        .flat_map(|x| (-17..-6).map(move |z| [x, z]))
        .filter_map(|p| w.visible_plot(p).unwrap().feature.map(|f| f.id))
        .collect::<std::collections::BTreeSet<_>>();
    for id in ["basalt-columns", "basalt-outcrop"] {
        assert!(columns.contains(id));
    }
    let spawn = w.spawn_player([84., -92.]).unwrap().state();
    assert_eq!(spawn.health, 100);
    assert!(spawn.damage_per_second == 0);
    assert!(w
        .sample([spawn.position[0], spawn.position[2]].map(|v| (v / 8.).floor() as i32))
        .surface_id
        .is_none());
}

#[test]
fn edits_and_regeneration_keep_the_hot_surface_and_actual_bricks_together() {
    let mut w = world();
    let p = [10, -12];
    let natural = w.plot(p).unwrap();
    w.edit_terrain(p, 45).unwrap();
    assert!(w.sample(p).surface_id.is_none());
    assert!(Player::spawn(&w, [84., 15., -92.]).is_ok());
    w.place_structure(p, "basalt-columns").unwrap();
    assert!(w.sample(p).surface_id.is_none());
    w.regenerate_chunk(chunk_of(p)).unwrap();
    assert_eq!(w.plot(p).unwrap(), natural);
    w.edit_terrain([0, 0], 14).unwrap();
    w.place_structure([0, 0], "lava-flow").unwrap();
    assert_eq!(
        w.visible_plot([0, 0]).unwrap().surface.surface_id,
        Some("lava")
    );
    assert!(Player::spawn(&w, [4., 5., 4.]).is_err());
}

#[test]
fn surfaces_require_complete_level_decks() {
    let registry = registry();
    for invalid in ["missing", "rocks", "gap", "overlap"] {
        let mut assets = registry.iter().cloned().collect::<Vec<_>>();
        let find = |name: &str| registry.iter().position(|a| a.id() == name).unwrap();
        match invalid {
            "gap" | "overlap" => {
                let Asset::Template { parts, .. } = &mut assets[find("lava-pool")] else {
                    unreachable!()
                };
                if invalid == "gap" {
                    parts.pop();
                } else {
                    parts.push(frustum_content::Reference::brick(
                        "extra",
                        "0x1734000FC2C18421",
                        [0, 0, 0],
                        0,
                    ));
                }
            }
            _ => {
                let Asset::Biome { world, .. } = &mut assets[find("volcanic")] else {
                    unreachable!()
                };
                world.surfaces.get_mut("lava").unwrap().templates[0] = invalid.into();
            }
        }
        let err = Registry::new(assets).and_then(|r| r.compile()).unwrap_err();
        assert!(err.contains("surface"), "{invalid} {err}");
    }
}
