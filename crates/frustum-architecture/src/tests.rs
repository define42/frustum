use super::*;
use frustum_brick::architecture::Piece;
use frustum_physics::{Collider, Input, Player, RADIUS};
use std::collections::{HashMap, HashSet};

#[test]
fn plans_are_strict_and_default_to_open() {
    assert_eq!(
        serde_json::from_str::<Plan>(r#"{"kind":"house"}"#).unwrap(),
        Plan::default()
    );
    assert_eq!(
        serde_json::to_value(Plan::default()).unwrap(),
        serde_json::json!({"kind":"house","direction":0,"open":true,"palette":"classic"})
    );
    for bad in [
        r#"{}"#,
        r#"{"kind":"gate"}"#,
        r#"{"kind":"tower","opne":false}"#,
        r#"{"kind":"house","doorLayout":"both"}"#,
        r#"{"kind":"house","rightDoor":{"opne":false}}"#,
    ] {
        assert!(serde_json::from_str::<Plan>(bad).is_err());
    }
    assert!(generate(&Plan {
        direction: 4,
        ..Plan::default()
    })
    .is_err());
    for bad in [
        r#"{"kind":"house","doorDesign":5}"#,
        r#"{"kind":"shop","handleColor":32}"#,
        r#"{"kind":"tower","rightDoor":{"handleColor":32}}"#,
        r#"{"kind":"house","rightDoor":{"design":32}}"#,
        r#"{"kind":"shop","doorLayout":"right","rightDoor":{"open":false}}"#,
        r#"{"kind":"tower","doorLayout":"left"}"#,
        r#"{"kind":"tower","doorLayout":"right"}"#,
    ] {
        assert!(generate(&serde_json::from_str(bad).unwrap()).is_err());
    }
}

fn boxes(building: &Building) -> Vec<Collider> {
    boxes_at(building, [0, 0])
}

fn boxes_at(building: &Building, plot: [i32; 2]) -> Vec<Collider> {
    let chunk = |x: i32, z: i32| {
        [
            (i64::from(plot[0]) * 8 + i64::from(x)).div_euclid(64),
            (i64::from(plot[1]) * 8 + i64::from(z)).div_euclid(64),
        ]
    };
    let mut occupied = HashSet::new();
    let mut studs = HashSet::new();
    let mut keys = HashSet::new();
    let mut colliders = Vec::new();
    let mut attachments = Vec::new();
    let mut leaves = Vec::new();
    for p in &building.parts {
        let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
        let [x, y, z] = p.at;
        let [w, d] = Piece::new([0; 3], brick).footprint();
        let top = y + brick.height_layers();
        if brick.shape == Shape::Tile {
            assert_eq!(brick.height, Height::Quad);
        }
        assert!(keys.insert(&p.key));
        assert!(
            x >= 0 && y >= 0 && z >= 0 && x + w <= building.size[0] && z + d <= building.size[1]
        );
        assert!(w <= 8 && d <= 8, "oversized {p:?}");
        assert_eq!(chunk(x, z), chunk(x + w - 1, z + d - 1), "{plot:?} {p:?}");
        if y == 0 {
            assert_eq!([x % 8, z % 8, w, d], [0, 0, 8, 8]);
        }
        if brick.shape == Shape::Door {
            // The hinge must meet a solid side wall for all five courses.
            let [u, v] = [[x - 1, z], [x, z - 1], [x + w, z], [x, z + d]][brick.direction as usize];
            for h in (y + 4..=top).step_by(4) {
                attachments.push([u, h, v]);
            }
        } else {
            assert_eq!(p.swing, 0);
        }
        let mut supported = y == 0 || brick.shape == Shape::Door;
        for i in x..x + w {
            for j in z..z + d {
                let bottom = y + i32::from(brick.shape == Shape::Door);
                for h in bottom..top {
                    assert!(occupied.insert([i, h, j]), "overlap {p:?}");
                }
                supported |= studs.contains(&[i, y, j]);
                let stud = match brick.shape {
                    Shape::Brick => true,
                    Shape::Slope => [j == z + d - 1, i == x, j == z, i == x + w - 1]
                        [usize::from(brick.direction)],
                    Shape::RidgeTile | Shape::Door | Shape::Tile => false,
                    _ => panic!("unsupported shape"),
                };
                if stud {
                    studs.insert([i, top, j]);
                }
            }
        }
        if !supported {
            // An 8×2 lintel over a double door has no jambs below it.
            // Verify the full end faces meet fixed beams on both sides.
            assert_eq!(brick.shape, Shape::Brick);
            assert_eq!(y, 24);
            assert_eq!(building.door, [x + w / 2, z + d / 2]);
            match [w, d] {
                [8, 2] => {
                    for u in [x - 1, x + w] {
                        for v in z..z + d {
                            attachments.push([u, top, v]);
                        }
                    }
                }
                [2, 8] => {
                    for v in [z - 1, z + d] {
                        for u in x..x + w {
                            attachments.push([u, top, v]);
                        }
                    }
                }
                _ => panic!("unseated {p:?}"),
            }
        }
        let origin = [x as f64, y as f64 / 3., z as f64];
        if let Some((lo, hi)) = p.door_bounds() {
            let absolute = |delta: [f64; 3]| std::array::from_fn(|i| origin[i] + delta[i]);
            leaves.push(colliders.len());
            colliders.push(Collider::solid(absolute(lo), absolute(hi)));
        } else {
            colliders.push(Collider::solid(
                origin,
                [(x + w) as f64, top as f64 / 3., (z + d) as f64],
            ));
        }
    }
    for at in attachments {
        assert!(studs.contains(&at), "missing side support at {at:?}");
    }
    for i in leaves {
        let a = &colliders[i];
        for (j, b) in colliders.iter().enumerate() {
            assert!(
                i == j
                    || (0..3).any(|axis| a.max[axis] <= b.min[axis] + 1e-8
                        || b.max[axis] <= a.min[axis] + 1e-8),
                "door intersects {:?}",
                building.parts[j]
            );
        }
    }
    colliders
}

#[test]
fn chunks_fit_and_every_brick_is_seated() {
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        for direction in 0..4 {
            for (open, outward) in [(true, false), (true, true), (false, false)] {
                let b = generate(&Plan {
                    kind,
                    direction,
                    open,
                    outward,
                    handle_color: 6,
                    ..Plan::default()
                })
                .unwrap();
                boxes(&b);
                for (side, turn, swing) in [("left", 0, -1), ("right", 2, 1)] {
                    let part = |key: String| b.parts.iter().find(|p| p.key == key).unwrap();
                    let leaf = part(format!("door-{side}"));
                    let tile = part(format!("threshold-{side}"));
                    let brick = BrickId::try_from(leaf.brick_id).unwrap().brick().unwrap();
                    assert_eq!(brick.shape, Shape::Door);
                    assert_eq!(brick.handle_color, 6);
                    assert_eq!(brick.direction, (direction + turn) % 4);
                    assert_eq!(brick.height_layers(), 20);
                    assert_eq!(leaf.at[1], 4);
                    assert_eq!(leaf.at, tile.at);
                    let tile = BrickId::try_from(tile.brick_id).unwrap().brick().unwrap();
                    assert_eq!(tile.shape, Shape::Tile);
                    assert_eq!([tile.studs_x, tile.studs_z], [4, 1]);
                    assert_eq!(
                        leaf.swing,
                        if !open {
                            0
                        } else if outward {
                            -swing
                        } else {
                            swing
                        }
                    );
                }
            }
        }
    }
}

#[test]
fn right_leaf_can_have_its_own_design_position_and_threshold() {
    let plan: Plan = serde_json::from_value(serde_json::json!({
        "kind":"house", "doorDesign":2, "handleColor":1, "doorTiles":false, "outward":true,
        "rightDoor":{"open":false, "outward":false, "design":4, "handleColor":31, "tile":true}
    }))
    .unwrap();
    assert_eq!(
        serde_json::from_value::<Plan>(serde_json::to_value(&plan).unwrap()).unwrap(),
        plan
    );
    let mut b = generate(&plan).unwrap();
    boxes(&b);
    let mut leaves = 0;
    for p in &mut b.parts {
        let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
        if brick.shape == Shape::Tile {
            assert_eq!(p.at, [12, 4, 22]);
        }
        if brick.shape == Shape::Door {
            leaves += 1;
            match p.at {
                [8, 4, 22] => {
                    assert_eq!((brick.door_design, brick.handle_color, p.swing), (2, 1, 1))
                }
                [12, 4, 22] => {
                    assert_eq!((brick.door_design, brick.handle_color, p.swing), (4, 31, 0))
                }
                _ => panic!("unexpected mounting location {p:?}"),
            }
            p.swing = 0;
        }
    }
    assert_eq!(leaves, 2);
    assert_eq!(
        b.parts
            .iter()
            .filter(|p| p.key.starts_with("threshold-"))
            .count(),
        1
    );
    // Swing alone changes, retaining the keys, mounting corners and IDs.
    assert_eq!(
        b,
        generate(&Plan {
            open: false,
            ..plan
        })
        .unwrap()
    );
}

#[test]
fn single_leaf_is_centred_on_the_stairs_for_either_hinge() {
    for kind in [Kind::House, Kind::Shop] {
        for (door_layout, turn) in [(DoorLayout::Left, 0), (DoorLayout::Right, 2)] {
            for direction in 0..4 {
                let b = generate(&Plan {
                    kind,
                    door_layout,
                    direction,
                    door_tiles: false,
                    ..Plan::default()
                })
                .unwrap();
                boxes(&b);
                let leaves: Vec<_> = b
                    .parts
                    .iter()
                    .filter(|p| p.door_bounds().is_some())
                    .collect();
                assert_eq!(leaves.len(), 1);
                let leaf = leaves[0];
                let brick = BrickId::try_from(leaf.brick_id).unwrap().brick().unwrap();
                assert_eq!(brick.direction, (direction + turn) % 4);
                let d = kind.dimensions()[1];
                assert_eq!(
                    leaf.at,
                    [[10, 4, d - 2], [1, 4, 10], [10, 4, 1], [d - 2, 4, 10]][direction as usize]
                );
                assert!(!b.parts.iter().any(|p| p.key.starts_with("threshold-")));
                // Both the wall and the sill used to end in 7 + 2. Turning
                // the corner onto the side wall leaves one 8-stud run.
                for y in [4, 8] {
                    for u in [2, 14] {
                        let at = match direction {
                            0 => [u, y, d - 2],
                            1 => [1, y, u],
                            2 => [u, y, 1],
                            _ => [d - 2, y, u],
                        };
                        let p = b.parts.iter().find(|p| p.at == at).unwrap_or_else(|| {
                            panic!(
                                "missing front course at {at:?} in {kind:?} direction {direction}"
                            )
                        });
                        let id = BrickId::try_from(p.brick_id).unwrap().decode();
                        assert_eq!((id.studs_x, id.studs_z, id.direction), (8, 1, direction));
                    }
                }
            }
        }
    }
}

#[test]
fn house_roof_fill_wraps_the_gable_without_extra_strips() {
    for direction in 0..4 {
        let plan = Plan {
            direction,
            ..Plan::default()
        };
        let wall = BrickId::encode(standard(plan.colors()[0]))
            .unwrap()
            .decode()
            .color;
        let b = generate(&plan).unwrap();
        for layer in [56, 60] {
            // Each run used to need eleven pieces because the final row
            // straddled the timber motif and three different plots.
            let fill = b.parts.iter().filter(|p| {
                let id = BrickId::try_from(p.brick_id).unwrap().decode();
                p.at[1] == layer && id.color == wall && id.shape_type == Shape::Brick as u8
            });
            assert_eq!(fill.count(), 7, "layer {layer}, direction {direction}");
        }
    }
}

// Compare the occupied cells and their finishes independently of the seams
// between rectangular bricks. Slopes and ridges must keep their exact IDs.
fn cells(parts: &[Placement]) -> HashMap<[i32; 3], Parameters> {
    let mut cells = HashMap::new();
    for p in parts {
        let id = BrickId::try_from(p.brick_id).unwrap();
        let brick = id.brick().unwrap();
        let [w, d] = Piece::new([0; 3], brick).footprint();
        let [x, mut y, z] = p.at;
        let mut design = id.decode();
        let top = y + brick.height_layers();
        y += i32::from(brick.shape == Shape::Door);
        if design.shape_type == Shape::Brick as u8 {
            design.studs_x = 1;
            design.studs_z = 1;
        }
        for i in x..x + w {
            for j in z..z + d {
                for layer in y..top {
                    assert!(cells.insert([i, layer, j], design).is_none());
                }
            }
        }
    }
    cells
}

#[test]
fn repacking_preserves_materials_and_both_moving_leaves() {
    for (kind, saved) in [(Kind::House, 43), (Kind::Shop, 16), (Kind::Tower, 41)] {
        for palette in [Palette::Classic, Palette::Coastal, Palette::Orchard] {
            for open in [true, false] {
                let plan = Plan {
                    kind,
                    palette,
                    open,
                    ..Plan::default()
                };
                let before = unrotated(&plan);
                let after = generate(&plan).unwrap();
                assert_eq!(after.parts.len() + saved, before.parts.len(), "{plan:?}");
                let expected = cells(&before.parts);
                let actual = cells(&after.parts);
                assert_eq!(actual.len(), expected.len());
                for (at, design) in expected {
                    assert_eq!(actual[&at], design, "{plan:?} at {at:?}");
                }
                let mut count = 0;
                for leaf in before
                    .parts
                    .iter()
                    .filter(|p| p.key.starts_with("door-") || p.key.starts_with("threshold-"))
                {
                    count += 1;
                    assert!(after.parts.contains(leaf), "{plan:?}: {leaf:?}");
                }
                assert_eq!(count, 4);
            }
        }
    }
}

#[test]
fn chunk_edges_preserve_every_cell_and_attachment_after_rotation() {
    fn fixtures(b: &Building) -> Vec<&Placement> {
        let mut parts = b
            .parts
            .iter()
            .filter(|p| {
                let id = BrickId::try_from(p.brick_id).unwrap().decode();
                id.transmission != 0 || id.shape_type != Shape::Brick as u8
            })
            .collect::<Vec<_>>();
        parts.sort_by_key(|p| &p.key);
        parts
    }

    for (kind, door_layout) in [
        (Kind::House, DoorLayout::Double),
        (Kind::House, DoorLayout::Left),
        (Kind::House, DoorLayout::Right),
        (Kind::Shop, DoorLayout::Double),
        (Kind::Shop, DoorLayout::Left),
        (Kind::Shop, DoorLayout::Right),
        (Kind::Tower, DoorLayout::Double),
    ] {
        for direction in 0..4 {
            let plan = Plan {
                kind,
                door_layout,
                direction,
                ..Plan::default()
            };
            let whole = generate(&plan).unwrap();
            assert_eq!(whole, generate_at(&plan, [0, 0]).unwrap());
            // Stable placements and keys when only the door pose changes.
            let mut closed = whole.clone();
            for p in &mut closed.parts {
                p.swing = 0;
            }
            assert_eq!(
                closed,
                generate_at(
                    &Plan {
                        open: false,
                        ..plan.clone()
                    },
                    [8, -8]
                )
                .unwrap()
            );
            let before = rotated(&plan).unwrap();
            let expected = cells(&before.parts);
            let fixed = fixtures(&before);
            // Either internal plot joint can be a chunk edge, independently
            // on each axis. Include the signed limits and negative plots.
            for plot in [
                [0, 0],
                [0, 6],
                [0, 7],
                [6, 0],
                [6, 6],
                [6, 7],
                [i32::MIN + 7, i32::MAX - 2],
                [-1, -2],
                [7, 7],
            ] {
                let building = generate_at(&plan, plot).unwrap();
                assert_eq!(building.size, before.size);
                assert_eq!(building.door, before.door);
                boxes_at(&building, plot);
                assert_eq!(fixtures(&building), fixed);
                let actual = cells(&building.parts);
                assert_eq!(actual.len(), expected.len());
                for (at, design) in &expected {
                    assert_eq!(&actual[at], design, "{plan:?} {plot:?} at {at:?}");
                }
            }
        }
    }
}

#[test]
fn house_stair_supports_join_across_plots_but_stop_at_a_chunk_edge() {
    // Seed 201, home--2x0. Its oak supports run along X from the west
    // entrance to the landing, ending one stud into the next plot.
    let plan = Plan {
        direction: 1,
        ..Plan::default()
    };
    let supports = |plot| {
        let b = generate_at(&plan, plot).unwrap();
        let mut runs = Vec::new();
        for p in b.parts {
            let [x, y, z] = p.at;
            let id = BrickId::try_from(p.brick_id).unwrap();
            let [w, d] = Piece::new([0; 3], id.brick().unwrap()).footprint();
            if z == 8
                && d == 8
                && (4..24).contains(&y)
                && (7..17).contains(&x)
                && id.decode().height == Height::Full
            {
                runs.push((y, x, w));
            }
        }
        runs.sort_unstable();
        runs
    };
    let whole = supports([-13, 2]);
    assert_eq!(
        whole,
        [
            (4, 7, 2),
            (4, 9, 8),
            (8, 9, 8),
            (12, 11, 6),
            (16, 13, 4),
            (20, 15, 2)
        ]
    );
    assert_eq!(whole, supports([3, 2]));
    let split = supports([-2, 2]);
    for (y, x, w) in whole.into_iter().skip(2) {
        assert!(split.contains(&(y, x, w - 1)));
        assert!(split.contains(&(y, 16, 1)));
    }
}

// Audit the whole plan, including neighbours across plot boundaries.
#[test]
fn no_adjacent_matching_single_studs_in_fixed_brickwork() {
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        for direction in 0..4 {
            for open in [true, false] {
                let plan = Plan {
                    kind,
                    direction,
                    open,
                    palette: Palette::Coastal,
                    ..Plan::default()
                };
                let mut singles = HashSet::new();
                for part in generate(&plan).unwrap().parts {
                    let mut p = BrickId::try_from(part.brick_id).unwrap().decode();
                    if p.shape_type == Shape::Brick as u8 && [p.studs_x, p.studs_z] == [1, 1] {
                        p.direction = 0;
                        singles.insert((part.at, BrickId::encode(p).unwrap().raw()));
                    }
                }
                for &([x, y, z], id) in &singles {
                    for neighbour in [[x + 1, y, z], [x, y, z + 1]] {
                        assert!(
                            !singles.contains(&(neighbour, id)),
                            "split brick in {plan:?} beside {neighbour:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn window_posts_are_three_square_bricks_on_the_outer_edge() {
    for (kind, expected) in [(Kind::House, 14), (Kind::Shop, 4)] {
        for direction in 0..4 {
            let plan = Plan {
                kind,
                direction,
                ..Plan::default()
            };
            let building = generate(&plan).unwrap();
            let [w, d] = building.size;
            let mut squares = HashSet::new();
            for part in building.parts {
                let [x, _, z] = part.at;
                if x == 0 || z == 0 || x == w - 2 || z == d - 2 {
                    let p = BrickId::try_from(part.brick_id).unwrap().decode();
                    if p.shape_type == Shape::Brick as u8 && [p.studs_x, p.studs_z] == [2, 2] {
                        squares.insert((part.at, part.brick_id));
                    }
                }
            }
            let mut posts = 0;
            for &([x, y, z], id) in &squares {
                if y == 12 || y == 36 {
                    assert!(squares.contains(&([x, y + 4, z], id)));
                    assert!(squares.contains(&([x, y + 8, z], id)));
                    posts += 1;
                }
            }
            assert_eq!(posts, expected, "{plan:?}");
        }
    }
}

#[test]
fn rotated_corner_posts_are_single_two_stud_bricks() {
    for kind in [Kind::House, Kind::Shop] {
        let building = generate(&Plan {
            kind,
            direction: 1,
            ..Plan::default()
        })
        .unwrap();
        let [w, d] = building.size;
        for x in [1, w - 3] {
            for z in [1, d - 2] {
                for y in [12, 16, 20] {
                    let p = building.parts.iter().find(|p| p.at == [x, y, z]).unwrap();
                    let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
                    assert_eq!(Piece::new([0; 3], brick).footprint(), [2, 1]);
                }
            }
        }
    }
}

#[test]
fn glazing_fits_between_posts_above_sills_and_window_boxes() {
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        let building = generate(&Plan {
            kind,
            ..Plan::default()
        })
        .unwrap();
        let [w, d] = building.size;
        let grid = cells(&building.parts);
        let storeys = if kind == Kind::Shop { 1 } else { 2 };
        for floor in 0..storeys {
            let y = 4 + 24 * floor;
            if kind != Kind::Tower {
                for x in 2..w - 2 {
                    let post = matches!(x, 8 | 9 | 14 | 15);
                    for layer in y + 8..y + 20 {
                        assert_eq!(grid[&[x, layer, 1]].transmission, if post { 0 } else { 7 });
                    }
                }
            }
            let front = if kind == Kind::Tower && floor == 0 {
                2
            } else {
                4
            };
            for [x, z] in [[4, 1], [1, 4], [w - 2, 4], [front, d - 2]] {
                let sill = if y == 4 && z == d - 2 && kind != Kind::Tower {
                    12
                } else {
                    8
                };
                assert_eq!(grid[&[x, y + sill - 1, z]].transmission, 0);
                for layer in y + sill..y + 20 {
                    let pane = grid[&[x, layer, z]];
                    assert_eq!((pane.transmission, pane.roughness), (7, 5));
                }
            }
        }
        // The entrance contains only the threshold and the moving door.
        for layer in 4..24 {
            let shape = if layer == 4 { Shape::Tile } else { Shape::Door };
            assert_eq!(grid[&[w / 2, layer, d - 2]].shape_type, shape as u8);
        }
    }
}

#[test]
fn walking_from_the_door_to_the_landing() {
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        for door_layout in [DoorLayout::Double, DoorLayout::Left, DoorLayout::Right] {
            if kind == Kind::Tower && door_layout != DoorLayout::Double {
                continue;
            }
            let door_tiles = door_layout != DoorLayout::Left;
            for open in [true, false] {
                let b = generate(&Plan {
                    kind,
                    open,
                    door_layout,
                    door_tiles,
                    outward: door_layout == DoorLayout::Right,
                    ..Plan::default()
                })
                .unwrap();
                let [w, d] = b.size.map(f64::from);
                let mut scene = boxes(&b);
                scene.push(Collider::solid([0., -1., 0.], [w, 0., d + 6.]));
                let mut player = Player::spawn(scene.as_slice(), [w / 2., 0., d + 3.]).unwrap();
                for _ in 0..240 {
                    player.step(
                        scene.as_slice(),
                        Input {
                            movement: [0., -1.],
                            ..Input::default()
                        },
                    );
                }
                let [x, y, z] = player.state().position;
                if open && kind == Kind::House {
                    // The north window is physically solid but optically clear.
                    let eye = y + 4.65;
                    let panes: Vec<_> = scene
                        .iter()
                        .zip(&b.parts)
                        .filter(|(c, _)| {
                            c.min[0] <= x
                                && c.max[0] >= x
                                && c.min[1] <= eye
                                && c.max[1] >= eye
                                && c.min[2] < z
                        })
                        .collect();
                    assert_eq!(panes.len(), 1);
                    assert_eq!(
                        BrickId::try_from(panes[0].1.brick_id)
                            .unwrap()
                            .decode()
                            .transmission,
                        7
                    );
                }
                let (height, stop) = if open {
                    (28. / 3., 2. + RADIUS)
                } else {
                    let front = b.parts.iter().find_map(|p| p.door_bounds()).unwrap().1[2];
                    (
                        if door_tiles { 5. / 3. } else { 4. / 3. },
                        d - 2. + front + RADIUS,
                    )
                };
                assert!(
                    (y - height).abs() < 0.001 && (z - stop).abs() < 0.001,
                    "{kind:?}, {door_layout:?}, open={open}: {y} {z}"
                );
            }
        }
    }
}

#[test]
fn tower_return_flight_reaches_the_battlements() {
    let b = generate(&Plan {
        kind: Kind::Tower,
        ..Plan::default()
    })
    .unwrap();
    let scene = boxes(&b);
    let mut player = Player::spawn(scene.as_slice(), [8., 28. / 3., 2. + RADIUS]).unwrap();
    for (movement, ticks) in [([-1., 0.], 31), ([0., 1.], 120)] {
        for _ in 0..ticks {
            player.step(
                scene.as_slice(),
                Input {
                    movement,
                    ..Input::default()
                },
            );
        }
    }
    assert_eq!(player.state().position[1], 52. / 3.);
}

#[test]
fn house_rises_two_quad_layers_per_stud_through_the_landing() {
    let plan = Plan::default();
    let stairs = plan.flights().next().unwrap();
    assert_eq!((stairs.min, stairs.max), ([8, 4, 7], [16, 28, 18]));
    let building = generate(&plan).unwrap();
    let grid = cells(&building.parts);
    // The last tread lies just beyond the newels. Check each central
    // lane all the way from the threshold to the upper floor.
    for x in 9..15 {
        for step in 0..=12 {
            let z = stairs.max[2] - step;
            let top = 4 + 2 * step;
            let height = if step % 2 == 0 {
                Height::Full
            } else {
                Height::Quad
            };
            assert_eq!(grid[&[x, top - 1, z]].height, height);
            assert_eq!(grid[&[x, top - 2, z]].height, height);
            assert!(!grid.contains_key(&[x, top, z]));
        }
    }
}
