//! Read-only placement and lift checks for one visitor in a fixed assembly.
use crate::{
    blueprint::{FigureSpec, Model},
    editor::in_grid,
    validate::{cells, ordered_cells, Cell},
};
use frustum_brick::{Brick, Shape};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{hash_map::Entry, HashMap};

type At = [i32; 3];
const MAX_CHECKS: usize = 8192;
const MAX_FAILURES: usize = 32;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Route {
    /// Existing minifigure to move for the checks only.
    instance_id: u64,
    /// Ordered seating positions. Each requires two studs and one connected assembly.
    #[schemars(length(min = 1, max = 512))]
    stops: Vec<Stop>,
    /// Optional pose or appearance override for this check, e.g. {"hairStyle":"bun"}.
    #[serde(default, deserialize_with = "crate::blueprint::optional_figure")]
    #[schemars(with = "FigureSpec", skip_serializing_if = "Option::is_none")]
    figure: Option<FigureSpec>,
    /// Zero (default) checks only stops. Positive values add a vertical lift above
    /// the higher tread and intermediate grid checks. Use axis-aligned segments
    /// and one facing for lifted routes. At most 8192 additional checks.
    #[schemars(range(min = 0, max = 32))]
    lift_layers: Option<u8>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stop {
    /// Minimum corner of the rotated foot grid in [studs, Quad layers, studs].
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: At,
    /// Clockwise quarter turns. Defaults to the figure's original direction.
    #[schemars(range(min = 0, max = 3))]
    direction: Option<u8>,
}

struct Span {
    bottom: i32,
    top: i32,
    stud: bool,
    owner: usize,
}

struct Index {
    columns: HashMap<[i32; 2], Vec<Span>>,
    group: Vec<usize>,
    components: usize,
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while i != parent[i] {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

impl Index {
    // The static assembly can have multiple components: a figure with a foot
    // on each of two baseplates connects them only at some stops.
    fn build(model: &Model, moving: usize) -> Result<Self, String> {
        let mut columns = HashMap::<_, Vec<Span>>::new();
        let mut groups: Vec<_> = (0..model.parts.len()).collect();
        let mut components = groups.len() - 1;
        for (i, c) in ordered_cells(model)? {
            if i == moving {
                continue;
            }
            let [x, y, z] = model.parts[i].pos;
            let col = columns.entry([x + c.dx, z + c.dz]).or_default();
            let bottom = y + c.bottom;
            // Cells arrive bottom first. In a collision-free column only the
            // last part can overlap or have a stud at this next underside.
            if let Some(prev) = col.last() {
                let meets_stud = prev.top == bottom && prev.stud;
                if prev.top > bottom || (meets_stud && c.blocks_stud) {
                    return Err("Fixed parts intersect. Check validate_model first.".into());
                }
                if meets_stud && c.pocket {
                    let a = root(&mut groups, prev.owner);
                    let b = root(&mut groups, i);
                    if a != b {
                        groups[a] = b;
                        components -= 1;
                    }
                }
            }
            col.push(Span {
                bottom,
                top: y + c.top,
                stud: c.stud,
                owner: i,
            });
        }
        let group = (0..groups.len()).map(|i| root(&mut groups, i)).collect();
        Ok(Self {
            columns,
            group,
            components,
        })
    }

    // Only the two feet can connect, and there are no studs on the visitor.
    fn check(
        &self,
        model: &Model,
        [x, y, z]: At,
        layout: &[Cell],
    ) -> (usize, usize, Option<Value>) {
        let mut seated = 0;
        let mut components = self.components + 1;
        let mut joined = None;
        let mut collision = None;
        for c in layout {
            let (u, v) = (x + c.dx, z + c.dz);
            let Some(col) = self.columns.get(&[u, v]) else {
                continue;
            };
            let bottom = y + c.bottom;
            let j = col.partition_point(|s| s.top <= bottom);
            let hit = |s: &Span, kind: &str| {
                json!({
                    "kind":kind, "instanceId":model.parts[s.owner].instance_id,
                    "at":[u,bottom.max(s.bottom),v]
                })
            };
            if j > 0 && col[j - 1].top == bottom && col[j - 1].stud {
                let below = &col[j - 1];
                if c.pocket {
                    seated += 1;
                    let group = self.group[below.owner];
                    if joined != Some(group) {
                        components -= 1;
                        joined = Some(group);
                    }
                } else if c.blocks_stud {
                    collision.get_or_insert_with(|| hit(below, "studInterference"));
                }
            }
            if let Some(s) = col.get(j).filter(|s| s.bottom < y + c.top) {
                collision.get_or_insert_with(|| hit(s, "bodyOverlap"));
            }
        }
        (seated, components, collision)
    }
}

fn clearance(stops: &[(At, u8)], lift: i32) -> Result<Vec<(usize, At)>, String> {
    let mut samples = Vec::new();
    if lift == 0 {
        return Ok(samples);
    }
    for (i, &([x, y, z], dir)) in stops.iter().enumerate() {
        let ([a, b, c], facing) = stops[i.saturating_sub(1)];
        if (x != a && z != c) || facing != dir {
            return Err(
                "Lift checks require axis-aligned segments and a constant direction".into(),
            );
        }
        // At a step test the vertical sweep up to the higher of the two
        // adjoining crossings. Do not duplicate the lift at shared ends.
        let next = stops.get(i + 1).map_or(y, |(at, _)| at[1]);
        let high = b.max(y).max(next) + lift;
        let distance = (x - a).abs() + (z - c).abs();
        if !in_grid([x, high, z])
            || samples.len() + (high - y + (distance - 1).max(0)) as usize > MAX_CHECKS
        {
            return Err("Lift must stay within the grid and 8192 clearance checks".into());
        }
        for k in 1..distance {
            samples.push((
                i,
                [
                    a + k * (x - a).signum(),
                    b.max(y) + lift,
                    c + k * (z - c).signum(),
                ],
            ));
        }
        samples.extend((y + 1..=high).map(|h| (i, [x, h, z])));
    }
    Ok(samples)
}

pub fn validate(model: &Model, args: Route) -> Result<Value, String> {
    let moving = model
        .parts
        .iter()
        .position(|p| p.instance_id == Some(args.instance_id))
        .ok_or("Unknown instanceId")?;
    let mut brick = model.parts[moving].brick;
    if brick.shape != Shape::Minifigure {
        return Err("The route instanceId must identify a minifigure".into());
    }
    if let Some(figure) = args.figure {
        brick.figure = figure.apply(brick.figure)?;
    }
    let lift = args.lift_layers.unwrap_or(0);
    if !(1..=512).contains(&args.stops.len()) || lift > 32 {
        return Err("Supply 1–512 stops and liftLayers from 0 to 32".into());
    }
    let mut layouts = HashMap::new();
    let mut stops = Vec::new();
    for stop in args.stops {
        let direction = stop.direction.unwrap_or(brick.direction);
        if !in_grid(stop.at) || direction > 3 {
            return Err("Stop coordinates must be within ±32800 and directions within 0–3".into());
        }
        if let Entry::Vacant(slot) = layouts.entry(direction) {
            slot.insert(cells(Brick { direction, ..brick })?);
        }
        stops.push((stop.at, direction));
    }
    let raised = clearance(&stops, i32::from(lift))?;
    let index = Index::build(model, moving)?;
    let (mut two_feet, mut clear, mut connected) = (0, 0, 0);
    let (mut count, mut blocked) = (0, 0);
    let mut failures = Vec::new();
    let checks = stops
        .iter()
        .enumerate()
        .map(|(i, &(at, _))| (i, at, false))
        .chain(raised.iter().map(|&(i, at)| (i, at, true)));
    for (i, at, lifted) in checks {
        let direction = stops[i].1;
        let (studs, components, hit) = index.check(model, at, &layouts[&direction]);
        if lifted {
            blocked += usize::from(hit.is_some());
        } else {
            two_feet += usize::from(studs == 2);
            clear += usize::from(hit.is_none());
            connected += usize::from(components == 1);
        }
        if hit.is_some() || (!lifted && (studs != 2 || components != 1)) {
            count += 1;
            if count <= MAX_FAILURES {
                failures.push(json!({
                    "index":i, "at":at, "direction":direction, "lifted":lifted,
                    "seatedStuds":studs, "connectedComponents":components, "collision":hit
                }));
            }
        }
    }
    Ok(json!({
        "valid":count == 0, "instanceId":args.instance_id, "stopCount":stops.len(),
        "twoStudStops":two_feet, "collisionFreeStops":clear, "connectedStops":connected,
        "liftLayers":lift, "clearanceChecks":raised.len(), "clearanceFailures":blocked,
        "failureCount":count, "failures":failures, "failuresTruncated":count > failures.len(),
        "limitations":"Conservative grid bounds as in validate_model. Requires two seated feet and one assembly at stops. Lift samples check collisions only. No continuous motion, turning clearance, balance or print tolerances. Failure indices are zero-based, with intermediate samples assigned to the destination stop. Only the first collision per sample is shown."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{blueprint::Part, connect, editor::Create, validate as grid};
    use frustum_brick::{Height, Pose};
    use serde_json::from_value;

    fn model(parts: Vec<(At, Brick)>) -> Model {
        let visitor = Brick {
            shape: Shape::Minifigure,
            ..Brick::new(2, 1)
        };
        let mut m = Create::default().model().unwrap();
        m.parts = std::iter::once(([0, 4, 0], visitor))
            .chain(parts)
            .enumerate()
            .map(|(i, (pos, brick))| Part {
                finish: Default::default(),
                brick,
                pos,
                color: 0,
                instance_id: Some(i as u64 + 1),
            })
            .collect();
        m
    }

    fn run(m: &Model, args: Value) -> Value {
        validate(m, from_value(args).unwrap()).unwrap()
    }

    #[test]
    fn both_feet_can_bridge_separate_plates() {
        let plate = Brick::new(2, 2);
        let m = model(vec![([0, 0, 0], plate), ([2, 0, 0], plate)]);
        let r = run(
            &m,
            json!({"instanceId":1,"stops":[
                {"at":[1,4,0]}, {"at":[1,4,0],"direction":1}, {"at":[3,4,0]}
            ]}),
        );
        assert_eq!(r["valid"], false);
        assert_eq!(r["connectedStops"], 1);
        assert_eq!(r["twoStudStops"], 2);
        assert_eq!(r["failures"][0]["index"], 1);
        assert_eq!(r["failures"][0]["connectedComponents"], 2);
        assert_eq!(r["failures"][1]["seatedStuds"], 1);
    }

    #[test]
    fn checks_intermediate_headroom_without_editing_the_figure() {
        let mut parts = vec![
            ([-2, 0, -1], Brick::new(6, 7)),
            ([0, 23, 2], Brick::new(4, 1)),
        ];
        let post = Brick::new(1, 1);
        for y in [4, 8, 12, 16] {
            parts.push(([3, y, 2], post));
        }
        for y in 20..23 {
            parts.push((
                [3, y, 2],
                Brick {
                    height: Height::Quad,
                    ..post
                },
            ));
        }
        let m = model(parts);
        let before = m.clone();
        let mut args = json!({"instanceId":1,"stops":[{"at":[0,4,0]},{"at":[0,4,4]}],
            "figure":{"pose":"waving","hairStyle":"swept"},"liftLayers":1});
        let r = run(&m, args.clone());
        assert_eq!(r["valid"], true, "{r}");
        assert_eq!(r["clearanceChecks"], 5);
        args["figure"]["hairStyle"] = json!("bun");
        let tall = run(&m, args);
        assert_eq!(tall["valid"], false);
        assert_eq!(tall["collisionFreeStops"], 2);
        assert_eq!(tall["failures"][0]["lifted"], true);
        assert_eq!(tall["failures"][0]["collision"]["instanceId"], 3);
        assert_eq!(m, before);
    }

    #[test]
    fn placements_match_full_validation_and_neighbors() {
        let mut m = model(vec![
            ([0, 0, 0], Brick::new(4, 4)),
            ([-1, 0, 0], Brick::new(1, 1)),
        ]);
        let index = Index::build(&m, 0).unwrap();
        for dir in 0..4 {
            for name in ["walking", "standing", "waving"] {
                m.parts[0].brick.direction = dir;
                m.parts[0].brick.figure.pose = Pose::named(name).unwrap();
                let layout = cells(m.parts[0].brick).unwrap();
                for at in [[0, 4, 0], [3, 4, 1], [0, 2, 2], [0, 5, 0]] {
                    m.parts[0].pos = at;
                    let (studs, components, hit) = index.check(&m, at, &layout);
                    let report = grid::validate(&m, &[1, 2, 3]).unwrap();
                    let links =
                        connect::neighbors(&m, from_value(json!({"instanceId":1})).unwrap())
                            .unwrap();
                    let seats: u64 = links["below"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|row| row["studCount"].as_u64().unwrap())
                        .sum();
                    assert_eq!(studs as u64, seats);
                    assert_eq!(
                        components,
                        report["connectedComponents"].as_u64().unwrap() as usize
                    );
                    assert_eq!(hit.is_none(), report["collisions"] == json!([]));
                }
            }
        }
    }

    #[test]
    fn stair_sweep_includes_vertical_samples_and_limits_work() {
        let samples = clearance(&[([0, -1, 3], 0), ([0, 1, 1], 0), ([2, 1, 1], 0)], 1).unwrap();
        assert_eq!(
            samples,
            vec![
                (0, [0, 0, 3]),
                (0, [0, 1, 3]),
                (0, [0, 2, 3]),
                (1, [0, 2, 2]),
                (1, [0, 2, 1]),
                (2, [1, 2, 1]),
                (2, [2, 2, 1])
            ]
        );
        for stop in [
            ([1, 0, 1], 0),
            ([0, 0, 0], 1),
            ([0, 32800, 0], 0),
            ([-8200, 0, 0], 0),
        ] {
            assert!(clearance(&[([0, 0, 0], 0), stop], 1).is_err());
        }
    }

    #[test]
    fn rejects_invalid_requests_and_caps_failure_details() {
        let mut m = model(vec![([0, 0, 0], Brick::new(1, 1))]);
        let stop = json!({"at":[0,4,0]});
        let r = run(&m, json!({"instanceId":1,"stops":vec![stop.clone();40]}));
        assert_eq!(r["failureCount"], 40);
        assert_eq!(r["failures"].as_array().unwrap().len(), MAX_FAILURES);
        assert_eq!(r["failuresTruncated"], true);
        for bad in [
            json!({"instanceId":1,"stops":[]}),
            json!({"instanceId":1,"stops":vec![stop.clone();513]}),
            json!({"instanceId":2,"stops":[stop]}),
            json!({"instanceId":1,"stops":[stop],"liftLayers":33}),
            json!({"instanceId":1,"stops":[{"at":[0,4,0],"direction":4}]}),
            json!({"instanceId":1,"stops":[{"at":[32801,4,0]}]}),
        ] {
            assert!(validate(&m, from_value(bad).unwrap()).is_err());
        }
        m.parts.push(Part {
            finish: Default::default(),
            instance_id: Some(3),
            ..m.parts[1].clone()
        });
        assert!(Index::build(&m, 0).is_err());
    }
}
