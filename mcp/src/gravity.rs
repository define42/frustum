//! Vertical settling on the Quad grid, without changing the model.

use crate::{
    blueprint::Model,
    validate::{ordered_cells, DoorColumns},
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Gravity {
    /// Ground in Quad layers, at or below the lowest part. Defaults to that layer.
    #[schemars(range(min = -32800, max = 32800))]
    pub ground_layer: Option<i32>,
}

pub fn simulate(model: &Model, args: Gravity) -> Result<Value, String> {
    let parts = &model.parts;
    let mut order: Vec<_> = (0..parts.len()).collect();
    order.sort_unstable_by_key(|&i| (parts[i].pos[1], parts[i].instance_id));
    let lowest = order.first().map(|&i| parts[i].pos[1]);
    let ground = args.ground_layer.or(lowest).unwrap_or(0);
    if !(-32800..=32800).contains(&ground) || lowest.is_some_and(|y| ground > y) {
        return Err("Use a groundLayer from -32800 to 32800 at or below the lowest part".into());
    }

    // Only the nearest preceding body in a column can constrain a fall.
    // An edge j -> i requires drop[i] <= drop[j] + gap.
    let mut columns = HashMap::<_, (usize, i32, bool)>::new();
    let mut edges = vec![Vec::new(); parts.len()];
    let ordered = ordered_cells(model)?;
    let mut doors = DoorColumns::new(model);
    for (i, cell) in ordered {
        let p = &parts[i];
        let id = p.instance_id.ok_or("Missing instanceId")?;
        let [x, y, z] = p.pos;
        let bottom = y + cell.bottom;
        let top = y + cell.top;
        let at = [x + cell.dx, z + cell.dz];
        doors.record(at.map(i64::from), i, bottom.into(), top.into());
        let Some((j, below, stud)) = columns.insert(at, (i, top, cell.stud)) else {
            continue;
        };
        let gap = bottom - below - i32::from(stud && cell.blocks_stud);
        if gap < 0 {
            return Err(format!(
                "Instances {} and {id} intersect. Resolve collisions before simulating gravity.",
                parts[j].instance_id.unwrap()
            ));
        }
        edges[j].push((i, gap));
        if gap == 0 && stud && cell.pocket {
            // A seated pair moves together, including hanging parts.
            edges[i].push((j, 0));
        }
    }

    // A clipped leaf and its wall must drop by the same amount, even
    // without a threshold underneath. Include both ends of a fixed lintel.
    doors.links(model, |a, b| {
        edges[a].push((b, 0));
        edges[b].push((a, 0));
    });

    // Ground gives each part an initial upper bound. The shortest paths from
    // these bounds give the greatest simultaneous drops satisfying all edges.
    let mut drops: Vec<_> = parts.iter().map(|p| p.pos[1] - ground).collect();
    let mut queue: BinaryHeap<_> = drops
        .iter()
        .enumerate()
        .map(|(i, &d)| Reverse((d, i)))
        .collect();
    while let Some(Reverse((distance, i))) = queue.pop() {
        if distance != drops[i] {
            continue;
        }
        for &(j, gap) in &edges[i] {
            let next = distance + gap;
            if next < drops[j] {
                drops[j] = next;
                queue.push(Reverse((next, j)));
            }
        }
    }
    let changes: Vec<_> = order
        .into_iter()
        .filter(|&i| drops[i] > 0)
        .map(|i| {
            let [x, y, z] = parts[i].pos;
            json!({"instanceId": parts[i].instance_id, "at": [x, y - drops[i], z]})
        })
        .collect();
    Ok(json!({
        "groundLayer": ground, "moveCount": changes.len(), "changes": changes,
        "limitations": "Vertical Quad-grid motion only. Treats seated connections, door hinges and paired-door lintels as rigid. Counts inclined bodies, arch openings and partially covered round edges as full cells. Ignores rotation, mass, friction and tipping. No changes applied."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        blueprint::Part,
        editor::{Create, Editor},
    };
    use frustum_brick::{Brick, Height, Shape};
    use serde_json::from_value;

    fn model(parts: Vec<Part>) -> Model {
        let mut m = Create::default().model().unwrap();
        m.palette.push(("red".into(), 0xff0000));
        m.parts = parts;
        m
    }

    fn part(id: u64, x: i32, y: i32, brick: Brick) -> Part {
        Part {
            finish: Default::default(),
            brick,
            color: 0,
            pos: [x, y, -1],
            instance_id: Some(id),
        }
    }

    fn run(m: &Model) -> Result<Value, String> {
        simulate(m, from_value(json!({})).unwrap())
    }

    #[test]
    fn a_hung_door_stays_with_its_wall_in_every_orientation() {
        use frustum_brick::architecture::Piece;
        let one = Brick::new(1, 1);
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        // The wall overhangs its support. Nothing lies beneath the leaf.
        let frame = model(vec![
            part(1, -2, 0, one),
            part(2, -2, 4, Brick::new(2, 1)),
            part(7, 0, 4, door),
            part(3, -1, 8, one),
            part(4, -1, 12, one),
            part(5, -1, 16, one),
            part(6, -1, 20, one),
        ]);
        for turns in 0..4 {
            let mut scene = frame.clone();
            for p in &mut scene.parts {
                let turned = Piece::new(p.pos, p.brick).turned(turns);
                p.pos = turned.at;
                p.brick = turned.brick;
            }
            assert_eq!(run(&scene).unwrap()["moveCount"], 0);
            let mut editor = Editor::new(scene.clone()).unwrap();
            assert_eq!(editor.validate().unwrap()["valid"], true);
            let fall = simulate(
                &scene,
                Gravity {
                    ground_layer: Some(-3),
                },
            )
            .unwrap();
            editor
                .update(from_value(json!({"changes":fall["changes"]})).unwrap())
                .unwrap();
            assert_eq!(editor.validate().unwrap()["valid"], true);
            assert!(editor
                .model
                .parts
                .iter()
                .zip(&scene.parts)
                .all(|(p, q)| p.pos[1] == q.pos[1] - 3));

            // The rigid link also stops the top clip sliding down the leaf
            // when the course immediately beneath that clip is removed.
            scene.parts.remove(5);
            assert_eq!(run(&scene).unwrap()["moveCount"], 0);

            // Removing the upper clip leaves only a side contact.
            scene.parts.pop();
            let loose = run(&scene).unwrap();
            assert_eq!(loose["moveCount"], 1);
            assert_eq!(loose["changes"][0]["instanceId"], 7);
            assert_eq!(loose["changes"][0]["at"][1], 0);
        }
    }

    #[test]
    fn a_settled_door_does_not_hide_its_threshold_from_a_lower_hinge() {
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        let threshold = Brick {
            shape: Shape::Tile,
            height: Height::Quad,
            ..Brick::new(4, 1)
        };
        // The tile at layer 23 supports the lower leaf's upper hinge.
        // The upper leaf settles onto the tile at the same mounting layer.
        let mut scene = model(vec![
            part(1, -2, 0, Brick::new(1, 1)),
            part(2, -2, 4, Brick::new(2, 1)),
            part(3, 0, 4, door),
            part(4, -4, 23, threshold),
            part(5, -4, 27, door),
        ]);
        for _ in 0..2 {
            let mut editor = Editor::new(scene.clone()).unwrap();
            let fall = run(&editor.model).unwrap();
            assert_eq!(fall["changes"], json!([{"instanceId":5,"at":[-4,23,-1]}]));
            editor
                .update(from_value(json!({"changes":fall["changes"]})).unwrap())
                .unwrap();
            assert_eq!(run(&editor.model).unwrap()["moveCount"], 0);
            assert_eq!(editor.validate().unwrap()["separated"], json!([5]));
            scene.parts.swap(3, 4);
        }
    }

    #[test]
    fn a_figure_reaching_above_the_door_interrupts_the_lintel() {
        use crate::validate::{validate, Index};
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        let mut visitor = Brick {
            shape: Shape::Minifigure,
            ..Brick::new(2, 1)
        };
        visitor.figure.pose = frustum_brick::Pose::named("waving").unwrap();
        let mut parts = Vec::new();
        let mut add = |x, y, z, brick| {
            let mut item = part(parts.len() as u64 + 1, x, y, brick);
            item.pos[2] = z;
            parts.push(item);
        };
        add(-1, 0, -2, Brick::new(10, 4));
        add(0, 4, 0, door);
        add(
            4,
            4,
            0,
            Brick {
                direction: 2,
                ..door
            },
        );
        add(0, 48, 0, Brick::new(8, 2));
        for x in [-1, 8] {
            for y in (4..48).step_by(4) {
                add(x, y, 1, Brick::new(1, 1));
                if y < 24 {
                    add(x, y, 0, Brick::new(1, 1));
                }
            }
            add(x, 48, 0, Brick::new(1, 2));
        }
        for y in (4..20).step_by(4) {
            add(2, y, -2, Brick::new(2, 2));
        }
        add(2, 20, -2, visitor);
        let ids: Vec<_> = (1..=parts.len() as u64).collect();
        let mut scene = model(parts);
        let mut index = Index::default();
        // The feet sit below the door top. At z = -1 the body reaches into
        // its row above the leaves. Only the beam disconnects and falls.
        for z in [-2, -1, -2] {
            scene.parts.last_mut().unwrap().pos[2] = z;
            let report = validate(&scene, &ids).unwrap();
            assert_eq!(report["collisions"], json!([]));
            assert_eq!(index.check(&scene, &ids).unwrap(), report);
            let fall = run(&scene).unwrap();
            if z == -1 {
                assert_eq!(report["separated"], json!([4]));
                assert_eq!(fall["moveCount"], 1);
                assert_eq!(fall["changes"][0]["instanceId"], 4);
                let y = fall["changes"][0]["at"][1].as_i64().unwrap();
                assert!((25..48).contains(&y));
            } else {
                assert_eq!(report["valid"], true);
                assert_eq!(fall["moveCount"], 0);
            }
        }
    }

    #[test]
    fn a_lintel_on_an_independent_pillar_cannot_suspend_the_hinge_posts() {
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        let mut scene = model(vec![
            part(1, 0, 4, door),
            part(
                2,
                4,
                4,
                Brick {
                    direction: 2,
                    ..door
                },
            ),
            part(3, 0, 24, Brick::new(8, 2)),
        ]);
        for x in [-1, 8] {
            for y in (4..24).step_by(4) {
                let id = scene.parts.len() as u64 + 1;
                scene.parts.push(part(id, x, y, Brick::new(1, 1)));
            }
        }
        // The pillar seats the lintel one row behind the hanging doors.
        for y in (0..24).step_by(4) {
            let id = scene.parts.len() as u64 + 1;
            let mut pillar = part(id, 3, y, Brick::new(1, 1));
            pillar.pos[2] = 0;
            scene.parts.push(pillar);
        }
        let mut editor = Editor::new(scene.clone()).unwrap();
        assert_eq!(editor.validate().unwrap()["connectedComponents"], 3);
        let fall = run(&scene).unwrap();
        assert_eq!(fall["moveCount"], 12);
        editor
            .update(from_value(json!({"changes":fall["changes"]})).unwrap())
            .unwrap();
        for p in &editor.model.parts {
            let before = &scene.parts[p.instance_id.unwrap() as usize - 1];
            let hanging = before.pos[2] == -1 && before.pos[1] < 24;
            assert_eq!(p.pos[1], before.pos[1] - 4 * i32::from(hanging));
        }

        // Actual floor beams tie the posts to the supported lintel.
        scene.parts.push(part(20, -1, 24, Brick::new(1, 2)));
        scene.parts.push(part(21, 8, 24, Brick::new(1, 2)));
        assert_eq!(run(&scene).unwrap()["moveCount"], 0);
        // Smooth upper clips hold the leaves but cannot seat the floor beams.
        for p in &mut scene.parts {
            if p.pos[1] == 20 && p.pos[2] == -1 {
                p.brick.shape = Shape::Tile;
            }
        }
        assert_eq!(run(&scene).unwrap()["moveCount"], 12);
    }

    #[test]
    fn falling_doors_leave_the_lintel_seated_on_its_own_end_beams() {
        use frustum_brick::architecture::Piece;
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        for turns in 0..4 {
            for row in [0, 1] {
                for falling in [1, 2] {
                    let mut parts = Vec::new();
                    let mut add = |x, y, z, brick| {
                        let p = Piece::new([x, y, z], brick).turned(turns);
                        let mut item = part(parts.len() as u64 + 1, x, y, p.brick);
                        item.pos = p.at;
                        parts.push(item);
                    };
                    add(0, 4, row, door);
                    add(
                        4,
                        4,
                        row,
                        Brick {
                            direction: 2,
                            ..door
                        },
                    );
                    add(0, 24, 0, Brick::new(8, 2));
                    for x in [-1, 8] {
                        // The rear pillar seats the end beam. A smooth upper
                        // clip lets the post and leaf underneath it fall.
                        for y in (0..24).step_by(4) {
                            add(x, y, 1 - row, Brick::new(1, 1));
                        }
                        for y in (4..24).step_by(4) {
                            let mut post = Brick::new(1, 1);
                            if y == 20 && (x == 8 || falling == 2) {
                                post.shape = Shape::Tile;
                            }
                            add(x, y, row, post);
                        }
                        add(x, 24, 0, Brick::new(1, 2));
                    }
                    let mut editor = Editor::new(model(parts)).unwrap();
                    let before = editor.validate().unwrap();
                    assert_eq!(before["connectedComponents"], 1 + falling);
                    let fall = run(&editor.model).unwrap();
                    assert_eq!(fall["moveCount"], 6 * falling);
                    editor
                        .update(from_value(json!({"changes":fall["changes"]})).unwrap())
                        .unwrap();
                    let after = editor.validate().unwrap();
                    assert_eq!(after["collisions"], json!([]));
                    assert_eq!(after["connectedComponents"], 1 + falling);
                    assert_eq!(run(&editor.model).unwrap()["moveCount"], 0);

                    // A partial or missing end leaves the lintel free to
                    // settle onto the pair once both leaves have dropped.
                    if falling == 2 {
                        let mut loose = editor.model.clone();
                        let narrow = Piece::new([8, 24, 1 - row], Brick::new(1, 1)).turned(turns);
                        let support = loose.parts.last_mut().unwrap();
                        support.pos = narrow.at;
                        support.brick = narrow.brick;
                        let at = Piece::new([0, 20, 0], Brick::new(8, 2)).turned(turns).at;
                        let drop = json!([{"instanceId":3, "at":at}]);
                        assert_eq!(run(&loose).unwrap()["changes"], drop);
                        loose.parts.pop();
                        assert_eq!(run(&loose).unwrap()["changes"], drop);
                    }
                }
            }
        }
    }

    #[test]
    fn bridge_carries_a_hanging_brick_while_a_loose_tile_falls() {
        let one = Brick::new(1, 1);
        let tile = Brick {
            shape: Shape::Tile,
            ..one
        };
        let m = model(vec![
            part(5, 0, 11, Brick::new(3, 1)),
            part(2, 0, 7, one),
            part(3, 1, 7, tile),
            part(4, 2, 7, one),
            part(1, 0, 0, one),
        ]);
        let original = m.clone();
        let result = run(&m).unwrap();
        assert_eq!(m, original);
        assert_eq!(result["groundLayer"], 0);
        assert_eq!(result["moveCount"], 4);
        assert_eq!(
            result["changes"],
            json!([
                {"instanceId":2,"at":[0,4,-1]}, {"instanceId":3,"at":[1,0,-1]},
                {"instanceId":4,"at":[2,4,-1]}, {"instanceId":5,"at":[0,8,-1]}
            ])
        );
        let mut editor = Editor::new(m).unwrap();
        editor
            .update(from_value(json!({"changes":result["changes"]})).unwrap())
            .unwrap();
        assert_eq!(run(&editor.model).unwrap()["changes"], json!([]));
    }

    #[test]
    fn rotated_incline_reserves_one_extra_layer_only_where_a_stud_is_blocked() {
        let upper = Brick {
            shape: Shape::InvertedSlope,
            direction: 1,
            ..Brick::new(1, 3)
        };
        let mut m = model(vec![part(1, 0, 0, Brick::new(1, 1)), part(2, 0, 9, upper)]);
        for (x, y) in [(0, 4), (2, 4), (1, 5)] {
            m.parts[0].pos[0] = x;
            assert_eq!(run(&m).unwrap()["changes"][0]["at"], json!([0, y, -1]));
        }
        m.parts[1].pos[1] = 4;
        assert!(run(&m).is_err()); // stud interference
        m.parts[1].pos[1] = 3;
        assert!(run(&m).is_err()); // body overlap
    }

    #[test]
    fn inverted_inner_corner_settles_against_the_lower_of_its_two_planes() {
        let upper = Brick {
            shape: Shape::InvertedInnerCorner,
            ..Brick::new(3, 3)
        };
        let mut m = model(vec![part(1, 0, 0, Brick::new(1, 1)), part(2, 0, 9, upper)]);
        // The outermost corner clears the stud. Moving one cell along
        // either axis blocks it, then the stud seats on the far edge.
        for (x, z, y) in [(0, 0, 4), (1, 0, 5), (0, 1, 5), (2, 0, 4), (0, 2, 4)] {
            m.parts[0].pos = [x, 0, z - 1];
            assert_eq!(run(&m).unwrap()["changes"][0]["at"], json!([0, y, -1]));
        }
    }

    #[test]
    fn negative_ground_and_mixed_heights_propagate_through_a_stack() {
        let one = Brick::new(1, 1);
        let quad = Brick {
            height: Height::Quad,
            ..one
        };
        let m = model(vec![
            part(1, -32800, 10, quad),
            part(2, -32800, 25, one),
            part(3, -32800, 32800, one),
        ]);
        let args = |y| from_value(json!({"groundLayer":y})).unwrap();
        let result = simulate(&m, args(-32800)).unwrap();
        assert_eq!(
            result["changes"],
            json!([
                {"instanceId":1,"at":[-32800,-32800,-1]},
                {"instanceId":2,"at":[-32800,-32799,-1]},
                {"instanceId":3,"at":[-32800,-32795,-1]}
            ])
        );
        let mut editor = Editor::new(m.clone()).unwrap();
        editor
            .update(from_value(json!({"changes":result["changes"]})).unwrap())
            .unwrap();
        assert!(simulate(&m, args(-32801)).is_err());
        assert!(simulate(&m, args(11)).is_err());
        assert!(from_value::<Gravity>(json!({"apply":true})).is_err());
        assert_eq!(run(&model(vec![])).unwrap()["moveCount"], 0);
    }
}
