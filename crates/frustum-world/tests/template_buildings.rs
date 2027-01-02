#![cfg(not(target_arch = "wasm32"))]

use frustum_brick::{
    id::{BrickId, Parameters},
    Shape,
};
use frustum_content::{Asset, Pack, Registry};
use frustum_world::{chunk_of, DoorLeaf, Kind, Palette, Player, World};
use serde_json::{json, Value};

fn pack(chance: u8, template: Value) -> Pack {
    let source = json!([
        {"kind":"biome","id":"plain","version":1,"ground":"0x1730000159D3B4E7",
         "temperature":[-50,50],"moisture":[0,100],"density":0,"buildingChance":chance,
         "buildings":[{"template":"hall","weight":1}],
         "world":{"roughness":80,"elevationOffset":12}},
        {"kind":"biome","id":"sea","version":1,"ground":"0x17300000C8F3B4E7",
         "temperature":[-50,50],"moisture":[0,100],"density":0,
         "world":{"water":{"beachBiome":"plain","reclaimedLand":"plain",
                          "terrain":{"oceans":false,"lakes":false,"riverWidth":0}}}},
        template
    ]);
    let assets: Vec<Asset> = serde_json::from_value(source).unwrap();
    let bytes = Registry::new(assets).unwrap().compile().unwrap();
    Pack::from_bytes(&bytes).unwrap()
}

fn hall(chance: u8) -> Pack {
    let floor = BrickId::encode(Parameters::new(24, 16, 0x985732)).unwrap();
    let mut p = Parameters::new(4, 1, 0x551122);
    p.shape_type = Shape::Door as u8;
    p.door_design = 3;
    let door = BrickId::encode(p).unwrap();
    pack(
        chance,
        json!({"kind":"template","id":"hall","version":1,"parts":[
            {"key":"deck","brickId":floor.to_string(),"at":[-13,0,9]},
            {"key":"entry","brickId":door.to_string(),"at":[-3,4,23]}
        ]}),
    )
}

// Seed 80 puts the east-facing entrance in the chunk beyond the anchor.
// The floor is a single authored brick across all six plots.
const NW: [i32; 2] = [7, -5];
const SE: [i32; 2] = [8, -3];

#[test]
fn an_authored_building_levels_the_entire_site_and_an_edit_on_either_side_hides_it() {
    let mut w = World::new(80, hall(100)).unwrap();
    let bare = World::new(80, hall(0)).unwrap();
    assert_ne!(bare.sample(NW).elevation, bare.sample(SE).elevation);
    assert_ne!(chunk_of(NW), chunk_of(SE));
    let b = w.building_at(NW).unwrap();
    assert_eq!(b.template.as_deref(), Some("hall"));
    assert_eq!((b.plot, b.plan.direction), (NW, 3));
    assert_eq!(w.building_size(&b.id), Some([2, 3]));
    assert_eq!(b.elevation, w.sample([9, -4]).elevation);
    for z in NW[1]..=SE[1] {
        for x in NW[0]..=SE[0] {
            let at = [x, z];
            assert_eq!(w.sample(at).elevation, b.elevation);
            assert_eq!(w.building_at(at).as_ref(), Some(&b));
            assert_eq!(w.building_proposal(at), Some((NW, [2, 3])));
        }
    }
    let deck_prefix = format!("/building.{}/deck@", b.id);
    for at in [NW, SE] {
        let chunk = w.chunk(chunk_of(at)).unwrap();
        let decks: Vec<_> = chunk
            .parts
            .iter()
            .filter(|p| p.key.contains(&deck_prefix))
            .collect();
        assert_eq!(decks.len(), 1);
        let id = BrickId::try_from(decks[0].brick_id).unwrap().decode();
        assert_eq!((id.studs_x, id.studs_z, id.direction), (24, 8, 3));
        w.edit_terrain(at, b.elevation + 3).unwrap();
        assert!(w.building_at(NW).is_none());
        assert!(w.building_at(SE).is_none());
        w.regenerate_chunk(chunk_of(at)).unwrap();
        assert_eq!(w.building_at(SE).as_ref(), Some(&b));
    }
}

#[test]
fn a_rotated_door_collides_opens_and_restores_across_the_chunk_seam() {
    let mut w = World::new(80, hall(100)).unwrap();
    let b = w.building_at(NW).unwrap();
    assert!(w.changes().buildings.is_empty());
    assert!(!b.plan.open);
    let mount = w.door_mounts(&b, DoorLeaf::Both).next().unwrap();
    assert_eq!((mount.x, mount.z), (70, -30));
    let id = BrickId::try_from(mount.brick_id).unwrap().decode();
    assert_eq!((id.direction, id.door_design), (3, 3));
    let floor = f64::from(b.elevation + 4) / 3.;
    let doorway = [70.5, floor, -28.];
    assert!(Player::spawn(&w, doorway).is_err());
    let visitor = Player::spawn(&w, [74., f64::from(b.elevation) / 3., -28.]).unwrap();
    assert_eq!(w.nearby_door(visitor.state().position).as_ref(), Some(&b));
    let open = w.use_door(&visitor).unwrap();
    assert!(open.plan.open);
    assert!(Player::spawn(&w, doorway).is_ok());
    assert_eq!(
        w.changes().buildings.as_slice(),
        std::slice::from_ref(&open)
    );
    assert!(w.edit_terrain(SE, 10).is_err());
    let save = serde_json::to_string(w.changes()).unwrap();
    let mut restored = World::restore(serde_json::from_str(&save).unwrap(), hall(100)).unwrap();
    assert_eq!(restored.building_at(SE).as_ref(), Some(&open));
    assert_eq!(
        restored.door_mounts(&open, DoorLeaf::Both).next(),
        Some(mount)
    );
    assert!(Player::spawn(&restored, doorway).is_ok());
    restored.set_door(&b.id, false).unwrap();
    assert_eq!(restored.building_at(NW), Some(b));
    assert!(restored.changes().buildings.is_empty());
    assert!(Player::spawn(&restored, doorway).is_err());
}

#[test]
fn procedural_shops_and_towers_have_their_own_footprints_and_independent_leaves() {
    for (kind, shape, plots) in [("shop", Kind::Shop, 6), ("tower", Kind::Tower, 4)] {
        let template = json!({"kind":"template","id":"hall","version":1,
            "generator":{"type":kind, "palette":"coastal", "doorDesigns":[4]}});
        let mut world = World::new(80, pack(100, template)).unwrap();
        let b = world.building_at(NW).unwrap();
        assert_eq!(
            (b.plan.kind, b.plan.palette, b.plan.door_design),
            (shape, Palette::Coastal, 4)
        );
        let [w, d] = world.building_size(&b.id).unwrap();
        assert_eq!(w * d, plots);
        assert_eq!(world.door_mounts(&b, DoorLeaf::Both).count(), 2);
        let half_open = world
            .set_door_leaf(&b.id, DoorLeaf::Left, false, None)
            .unwrap();
        assert!(!half_open.door_open(DoorLeaf::Left));
        assert!(half_open.door_open(DoorLeaf::Right));
        assert_eq!(
            world.building_at([NW[0] + w - 1, NW[1] + d - 1]),
            Some(half_open)
        );
    }
}

#[test]
fn placing_a_template_by_id_reserves_every_plot_and_saves_the_generator_choice() {
    let temple = || {
        pack(
            0,
            json!({"kind":"template","id":"hall","version":1,
        "generator":{"type":"tower","palette":"orchard","doorDesigns":[2]}}),
        )
    };
    let mut world = World::new(80, temple()).unwrap();
    let anchor = [-1, -1];
    world.place_structure(anchor, "hall").unwrap();
    let b = world.building_at([0, 0]).unwrap();
    assert_eq!(b.template.as_deref(), Some("hall"));
    assert_eq!(
        (b.plan.kind, b.plan.palette, b.plan.door_design),
        (Kind::Tower, Palette::Orchard, 2)
    );
    assert_eq!(world.placed_size(anchor), [2, 2]);
    assert!(world.changes().edits.is_empty());
    assert!(world.edit_terrain([0, 0], 24).is_err());
    world.set_door(&b.id, false).unwrap();
    let restored = World::restore(world.changes().clone(), temple()).unwrap();
    assert!(!restored.building_at(anchor).unwrap().plan.open);
    for plot in [[0, 0], [0, -1], [-1, 0], [-1, -1]] {
        assert_eq!(restored.chunk(plot).unwrap(), world.chunk(plot).unwrap());
    }
}

#[test]
fn an_open_passage_has_no_door_action_or_procedural_stairs() {
    let floor = BrickId::encode(Parameters::new(24, 24, 0x985732)).unwrap();
    let mut world = World::new(
        80,
        pack(
            0,
            json!({
                "kind":"template", "id":"hall", "version":1,
                "parts":[{"key":"floor","brickId":floor.to_string(),"at":[0,0,0]}]
            }),
        ),
    )
    .unwrap();
    world.place_structure([0, 0], "hall").unwrap();
    let hall = world.building_at([0, 0]).unwrap();
    let y = f64::from(hall.elevation + 4) / 3.;
    assert!(world.nearby_door([12., y, 23.]).is_none());
    assert!(world.set_door(&hall.id, true).is_err());
    assert!(Player::spawn(&world, [4., y, 9.]).is_ok());
}

#[test]
fn multiple_limited_buildings_share_a_biome_with_weighted_buildings_and_keep_door_state() {
    let source = json!([
        {"kind":"biome","id":"coast","version":1,"ground":"0x1730000159D3B4E7",
         "temperature":[-50,50],"moisture":[0,100],"density":0,"buildingChance":100,
         "buildings":[{"template":"outpost","maxInstances":2},{"template":"fort","maxInstances":1},{"template":"baker","weight":3}],
         "world":{"roughness":0,"elevationOffset":6}},
        {"kind":"biome","id":"sea","version":1,"ground":"0x17300000C8F3B4E7",
         "temperature":[-50,50],"moisture":[0,100],"density":0,
         "world":{"water":{"beachBiome":"coast","reclaimedLand":"coast",
                          "terrain":{"oceans":false,"lakes":false,"riverWidth":0}}}},
        {"kind":"template","id":"fort","version":1,"placement":{"flattenTerrain":false,"entranceX":3},
         "parts":[{"key":"west","brickId":"0x1730000159D3B4E7","at":[0,0,0]},
                  {"key":"east","brickId":"0x1730000159D3B4E7","at":[72,0,0]}]},
        {"kind":"template","id":"outpost","version":1,"generator":{"type":"tower"},
         "placement":{"blendRadius":2,"maxElevationDifference":0}},
        {"kind":"template","id":"baker","version":1,"generator":{"type":"shop"}}
    ]);
    let defs: Vec<Asset> = serde_json::from_value(source).unwrap();
    let bytes = Registry::new(defs).unwrap().compile().unwrap();
    let pack = || Pack::from_bytes(&bytes).unwrap();
    let mut w = World::new(80, pack()).unwrap();
    let destinations = |world: &World| {
        world
            .building_destinations()
            .into_iter()
            .map(|(name, p)| (name.to_owned(), p))
            .collect::<Vec<_>>()
    };
    let sites = destinations(&w);
    assert_eq!(
        sites.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
        ["fort", "outpost", "outpost"]
    );
    let [x, z] = sites[0].1;
    let fort = w.building_at([x, z - 1]).unwrap();
    assert_eq!(fort.plot, [x, z - 1]);
    assert_eq!(w.building_size(&fort.id), Some([10, 1]));
    assert_eq!(w.building_at([x + 9, z - 1]), Some(fort.clone()));
    let [u, v] = sites[1].1;
    let tower = w.building_at([u, v - 1]).unwrap();
    w.set_door(&tower.id, !tower.plan.open).unwrap();
    assert_eq!(destinations(&w), sites);
    assert_eq!(w.changes().buildings.len(), 1);
    let mut restored = World::restore(w.changes().clone(), pack()).unwrap();
    assert_eq!(destinations(&restored), sites);
    restored.remove_building(&fort.id).unwrap();
    assert_eq!(destinations(&restored), sites[1..]);
    assert_eq!(restored.building_at([x + 9, z - 1]), None);
    assert!((-32..32).any(|x| (-32..32).any(|z| restored
        .building_at([x, z])
        .is_some_and(|b| b.template.as_deref() == Some("baker")))));
}
