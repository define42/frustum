#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{architecture::Piece, id::BrickId};
use frustum_content::{Pack, Registry};
use frustum_world::{camera, Changes, Input, Paving, Plan, Structure, World};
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
