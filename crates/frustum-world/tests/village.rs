#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Pack, Registry};
use frustum_world::{
    camera, chunk_of, origin, Changes, Input, Kind, Paving, Plan, Structure, World, PLOT_STUDS,
};
use std::path::Path;
use std::sync::OnceLock;

fn pack() -> Pack {
    static PACK: OnceLock<Vec<u8>> = OnceLock::new();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/content");
    Pack::from_bytes(PACK.get_or_init(|| Registry::load(path).unwrap().compile().unwrap())).unwrap()
}

fn house(id: &str, plot: [i32; 2]) -> Structure {
    Structure {
        id: id.into(),
        plot,
        elevation: 9,
        plan: Plan::default(),
    }
}

fn harbor() -> World {
    let save: Changes =
        serde_json::from_str(include_str!("../../../examples/world/harbor.json")).unwrap();
    World::restore(save, pack()).unwrap()
}

fn natural_home(world: &World) -> Structure {
    (-8..=8)
        .flat_map(|z| (-8..=8).map(move |x| [x, z]))
        .find_map(|chunk| world.building_at(origin(chunk).unwrap().map(|n| n + 3)))
        .expect("a generated home near the grassland start")
}

#[test]
fn generated_home_has_a_walkable_entrance_stairs_and_persistent_door() {
    check_home_entrance(World::new_with_version(26_289, pack(), 1).unwrap());
    check_home_entrance(World::new(201, pack()).unwrap());
}

fn check_home_entrance(mut world: World) {
    let home = natural_home(&world);
    assert_eq!(home.plan.kind, Kind::House);
    assert!(home.plan.open);
    assert_eq!(world.building_size(&home.id), Some([3, 3]));
    assert!(world.changes().buildings.is_empty());

    // Start in the plot immediately outside the entrance, facing inward.
    let movement = [[0., -1.], [1., 0.], [0., 1.], [-1., 0.]][usize::from(home.plan.direction)];
    let center = home.plot.map(|n| f64::from(n * PLOT_STUDS) + 12.);
    let approach = std::array::from_fn(|i| center[i] - 16. * movement[i]);
    let mut player = world.spawn_player(approach).unwrap();
    let [x, _, z] = player.state().position;
    assert_eq!([x, z], approach);
    let walk = Input {
        movement,
        ..Input::default()
    };
    for _ in 0..210 {
        player.step(&world, walk);
    }
    let upstairs = player.state();
    assert_eq!(upstairs.respawns, 0);
    assert!(upstairs.grounded);
    assert_eq!(upstairs.position[1], f64::from(home.elevation + 28) / 3.);

    let mut outside = world.spawn_player(approach).unwrap();
    assert!(!world.use_door(&outside).unwrap().plan.open);
    let mut restored = World::restore(world.changes().clone(), pack()).unwrap();
    assert!(!restored.building_at(home.plot).unwrap().plan.open);
    for _ in 0..80 {
        outside.step(&restored, walk);
    }
    assert_eq!(
        outside.state().position[1],
        f64::from(home.elevation + 4) / 3.
    );
    assert!(restored.use_door(&outside).unwrap().plan.open);
    assert!(restored.changes().buildings.is_empty());
    restored.remove_building(&home.id).unwrap();
    let mut cleared = World::restore(restored.changes().clone(), pack()).unwrap();
    assert!(cleared.building_at(home.plot).is_none());
    cleared.regenerate_chunk(chunk_of(home.plot)).unwrap();
    assert_eq!(cleared.building_at(home.plot).unwrap(), home);
}

#[test]
fn opening_a_saved_v1_door_restores_the_original_generated_house() {
    // A modified natural house from 2085835. Opening it should remove the
    // override and reveal exactly the same house in the original landscape.
    let json = r#"{
        "seed": 26289, "generatorVersion": 1, "contentChecksum": 3302048539,
        "edits": [], "buildings": [{
            "id": "home--1x0", "plot": [-5, 2], "elevation": 39,
            "plan": {"kind": "house", "direction": 3, "open": false, "palette": "coastal"}
        }]
    }"#;
    let saved: Changes = serde_json::from_str(json).unwrap();
    let mut world = World::restore(saved.clone(), pack()).unwrap();
    let mut home = saved.buildings[0].clone();
    assert_eq!(world.building_at(home.plot).unwrap(), home);
    world.set_door(&home.id, true).unwrap();
    assert!(world.changes().buildings.is_empty());
    assert_eq!(world.changes().generator_version, 1);
    home.plan.open = true;
    assert_eq!(world.building_at(home.plot).unwrap(), home);
}

#[test]
fn editing_one_plot_suppresses_the_whole_generated_home_until_regeneration() {
    check_home_regeneration(World::new_with_version(26_289, pack(), 1).unwrap());
    check_home_regeneration(World::new(201, pack()).unwrap());
}

fn check_home_regeneration(mut world: World) {
    let home = natural_home(&world);
    let chunk = chunk_of(home.plot);
    let original = world.chunk(chunk).unwrap();
    assert_eq!(
        original
            .plots
            .iter()
            .filter(|p| p.feature == Some(format!("building.{}", home.id)))
            .count(),
        9
    );
    let opposite = home.plot.map(|n| n + 2);
    assert_eq!(world.building_at(opposite).unwrap(), home);
    world.edit_terrain(home.plot, home.elevation).unwrap();
    assert!(world.building_at(opposite).is_none());
    let edited = world.chunk(chunk).unwrap();
    let feature = format!("building.{}", home.id);
    assert!(edited
        .plots
        .iter()
        .all(|plot| plot.feature.as_ref() != Some(&feature)));
    world.regenerate_chunk(chunk).unwrap();
    assert_eq!(world.chunk(chunk).unwrap(), original);
}

#[test]
fn one_house_is_whole_across_four_chunks_and_survives_reload() {
    let mut w = World::new(42, pack()).unwrap();
    let plan = house("home", [-1, -1]);
    let original = w.chunk([-1, -1]).unwrap();
    w.place_building(plan.clone()).unwrap();
    let buildings = frustum_architecture::generate(&plan.plan).unwrap();
    let restored = World::restore(w.changes().clone(), pack()).unwrap();
    let mut keys = std::collections::BTreeMap::new();
    for x in -1..=0 {
        for z in -1..=0 {
            let chunk = w.chunk([x, z]).unwrap();
            assert_eq!(restored.chunk([x, z]).unwrap(), chunk);
            let mut found = false;
            for part in chunk.parts {
                let Some((_, key)) = part.key.split_once("/building.home/") else {
                    continue;
                };
                let [u, y, v] = part.at;
                let [width, depth] = Piece::new(
                    [0; 3],
                    BrickId::try_from(part.brick_id).unwrap().brick().unwrap(),
                )
                .footprint();
                assert!(u >= 0 && v >= 0 && u + width <= 64 && v + depth <= 64);
                assert!(keys
                    .insert(
                        key.to_owned(),
                        ([u + x * 64 + 8, y - 9, v + z * 64 + 8], part.brick_id)
                    )
                    .is_none());
                found = true;
            }
            assert!(found);
        }
    }
    assert_eq!(keys.len(), buildings.parts.len());
    for part in buildings.parts {
        assert_eq!(keys[&part.key], (part.at, part.brick_id));
    }
    w.regenerate_chunk([0, 0]).unwrap();
    assert!(w.changes().buildings.is_empty());
    assert_eq!(w.chunk([-1, -1]).unwrap(), original);
}

#[test]
fn reservations_reject_partial_writes_and_release_the_old_site() {
    let mut w = World::new(42, pack()).unwrap();
    w.place_building(house("home", [-1, -1])).unwrap();
    w.pave([0, 2], [0, 6], 9, Paving::Road).unwrap();
    let before = w.changes().clone();
    assert!(w.pave([-5, 0], [5, 0], 9, Paving::Path).is_err());
    assert!(w
        .pave([i32::MIN, 0], [i32::MAX, 0], 9, Paving::Road)
        .is_err());
    assert!(w.pave([0, 1], [1, 2], 9, Paving::Road).is_err());
    assert!(w.place_building(house("other", [1, 1])).is_err());
    assert!(w.place_building(house("home", [0, 3])).is_err());
    assert!(w.place_building(house("home", [i32::MAX - 1, 0])).is_err());
    assert!(w.place_structure([1, 1], "oak").is_err());
    assert!(w.edit_terrain([0, 0], 7).is_err());
    assert_eq!(&before, w.changes());
    let mut duplicate = before;
    duplicate.buildings.push(house("home", [10, 10]));
    assert!(World::restore(duplicate, pack()).is_err());
    w.place_building(house("home", [i32::MAX - 2, i32::MIN]))
        .unwrap();
    assert!(w.building_at([1, 1]).is_none());
    assert_eq!(w.building_at([i32::MAX, i32::MIN]).unwrap().id, "home");
    w.remove_building("home").unwrap();
    assert!(w.building_at([i32::MAX, i32::MIN]).is_none());
}

#[test]
fn from_street_through_the_doors_and_up_to_a_view_of_the_harbor() {
    let mut w = harbor();
    let mut p = w.spawn_player([4., 36.]).unwrap();
    assert_eq!(p.state().position, [4., 10. / 3., 36.]);
    let north = Input {
        movement: [0., -1.],
        ..Default::default()
    };
    assert!(w.use_door(&p).is_err());
    w.set_door("harbor-house", false).unwrap();
    for _ in 0..200 {
        p.step(&w, north);
    }
    let [_, _, z] = p.state().position;
    assert!((16.0..18.0).contains(&z), "{:?}", p.state());
    assert!(w.use_door(&p).unwrap().plan.open);
    let mut tested = false;
    for _ in 0..180 {
        p.step(&w, north);
        let state = p.state();
        assert!(state.grounded && p.has_clearance(&w), "{state:?}");
        if !tested && state.position[2] < 15. {
            assert!(w.use_door(&p).is_err());
            assert!(w.building_at([0, 0]).unwrap().plan.open);
            tested = true;
        }
    }
    assert!(tested);
    let state = p.state();
    assert_eq!(state.position, [4., 37. / 3., -4.5]);
    assert_eq!(state.respawns, 0);
    let view = camera::first_person(state.position, 0., 0.);
    assert!(!view.show_avatar);
    assert!(view.target[2] < view.eye[2]);
    // Trace an unobstructed line through the window, out past the north wall.
    use frustum_physics::Scene;
    w.visit([4., -10.], [4., state.position[2]], &mut |c| {
        assert!(c.max[1] < view.eye[1] || c.min[1] > view.eye[1], "{c:?}");
    });
}
