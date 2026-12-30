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
    for bad in [
        r#"{}"#,
        r#"{"kind":"gate"}"#,
        r#"{"kind":"tower","opne":false}"#,
    ] {
        assert!(serde_json::from_str::<Plan>(bad).is_err());
    }
    assert!(generate(&Plan {
        direction: 4,
        ..Plan::default()
    })
    .is_err());
}

fn boxes(building: &Building) -> Vec<Collider> {
    let mut occupied = HashSet::new();
    let mut studs = HashSet::new();
    let mut keys = HashSet::new();
    let mut colliders = Vec::new();
    for p in &building.parts {
        let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
        let [x, y, z] = p.at;
        let [w, d] = Piece::new([0; 3], brick).footprint();
        assert_eq!(brick.height, frustum_brick::Height::Full);
        assert_eq!(y % 4, 0);
        assert!(keys.insert(&p.key));
        assert!(
            x >= 0 && y >= 0 && z >= 0 && x + w <= building.size[0] && z + d <= building.size[1]
        );
        assert_eq!([x / 8, z / 8], [(x + w - 1) / 8, (z + d - 1) / 8]);
        let mut supported = y == 0;
        for i in x..x + w {
            for j in z..z + d {
                assert!(occupied.insert([i, y, j]), "overlap {p:?}");
                supported |= studs.contains(&[i, y, j]);
                let stud = match brick.shape {
                    Shape::Brick => true,
                    Shape::Slope => [j == z + d - 1, i == x, j == z, i == x + w - 1]
                        [usize::from(brick.direction)],
                    Shape::RidgeTile => false,
                    _ => panic!("unsupported shape"),
                };
                if stud {
                    studs.insert([i, y + 4, j]);
                }
            }
        }
        assert!(supported, "unseated {p:?}");
        colliders.push(Collider::solid(
            [x as f64, y as f64 / 3., z as f64],
            [(x + w) as f64, (y + 4) as f64 / 3., (z + d) as f64],
        ));
    }
    colliders
}

#[test]
fn plots_fit_and_every_brick_is_seated() {
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        for direction in 0..4 {
            for open in [true, false] {
                let b = generate(&Plan {
                    kind,
                    direction,
                    open,
                    ..Plan::default()
                })
                .unwrap();
                boxes(&b);
            }
        }
    }
}

// Compare the occupied cells and their finishes independently of the seams
// between rectangular bricks. Slopes and ridges must keep their exact IDs.
fn cells(parts: &[Placement]) -> HashMap<[i32; 3], Parameters> {
    let mut cells = HashMap::new();
    for p in parts {
        let id = BrickId::try_from(p.brick_id).unwrap();
        let [w, d] = Piece::new([0; 3], id.brick().unwrap()).footprint();
        let [x, y, z] = p.at;
        let mut design = id.decode();
        if design.shape_type == Shape::Brick as u8 {
            design.studs_x = 1;
            design.studs_z = 1;
        }
        for i in x..x + w {
            for j in z..z + d {
                assert!(cells.insert([i, y, j], design).is_none());
            }
        }
    }
    cells
}

#[test]
fn merging_preserves_materials_and_both_moving_leaves() {
    for (kind, saved) in [(Kind::House, 30), (Kind::Shop, 12), (Kind::Tower, 6)] {
        for palette in [Palette::Classic, Palette::Coastal, Palette::Orchard] {
            for open in [true, false] {
                let plan = Plan {
                    kind,
                    palette,
                    open,
                    direction: 0,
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
                assert_eq!(before.door_leaves.len(), 10);
                for at in before.door_leaves {
                    let leaf = before.parts.iter().find(|p| p.at == at).unwrap();
                    assert!(after.parts.contains(leaf), "{plan:?}: {leaf:?}");
                }
            }
        }
    }
}

// Audit the whole plan, including neighbours the per-plot merger cannot see.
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
fn walking_from_the_door_to_the_landing() {
    for kind in [Kind::House, Kind::Shop, Kind::Tower] {
        for open in [true, false] {
            let b = generate(&Plan {
                kind,
                open,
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
                // The visitor's sightline must leave the building through the north window.
                let eye = y + 4.65;
                assert!(!scene.iter().any(|c| c.min[0] <= x
                    && c.max[0] >= x
                    && c.min[1] <= eye
                    && c.max[1] >= eye
                    && c.min[2] < z));
            }
            let (height, stop) = if open {
                (28. / 3., 2. + RADIUS)
            } else {
                (4. / 3., d - 1. + RADIUS)
            };
            assert!(
                (y - height).abs() < 0.001 && (z - stop).abs() < 0.001,
                "{kind:?}, open={open}: {y} {z}"
            );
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
