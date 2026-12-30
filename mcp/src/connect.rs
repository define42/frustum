//! Query the same rotated grid and contact surfaces used by validation.

use crate::blueprint::{FigureSpec, Model};
use crate::editor::{figures::make_brick, in_grid, unique_ids, Body, Kind};
use crate::validate::{cells, Cell};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

type At = [i32; 3];
type Contact = (u64, u64, At);

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Available {
    /// Only show studs on these instances. Other parts still obstruct studs.
    instance_ids: Option<Vec<u64>>,
    /// Exact seating height in Quad layers.
    layer: Option<i32>,
    /// Zero-based offset in the filtered list, ordered by layer, X, Z and ID.
    offset: Option<usize>,
    /// Maximum results per page. Defaults to 100.
    #[schemars(range(min = 1, max = 256))]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Find {
    /// Complete v1 design in place of size, shape, height and direction.
    #[schemars(regex(pattern = r"^0[xX][0-9A-Fa-f]{16}$"))]
    brick_id: Option<String>,
    /// World footprint [width, depth] after rotation. Required except for a minifigure or brickId.
    #[schemars(inner(range(min = 1, max = 32)))]
    size: Option<[u8; 2]>,
    /// Optional pose and colour settings for a minifigure.
    #[serde(default, deserialize_with = "crate::blueprint::optional_figure")]
    #[schemars(with = "FigureSpec", skip_serializing_if = "Option::is_none")]
    figure: Option<FigureSpec>,
    /// Defaults to brick.
    shape: Option<Kind>,
    /// Full (four layers, default) or quad (one layer).
    height: Option<Body>,
    /// Clockwise quarter turns from above. Defaults to zero.
    #[schemars(range(min = 0, max = 3))]
    direction: Option<u8>,
    /// Require a pocket to seat on this stud at [x, layer, z].
    at: Option<At>,
    /// Require at least one support from these instances.
    instance_ids: Option<Vec<u64>>,
    /// Restrict origins to this Quad layer.
    layer: Option<i32>,
    /// Maximum results, ranked by seated studs below and then above. Defaults to 20.
    #[schemars(range(min = 1, max = 100))]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Neighbors {
    /// Placement ID to inspect, distinct from the 64-bit brick design ID.
    instance_id: u64,
    /// Zero-based offset across above, below, then side-adjacent instances.
    offset: Option<usize>,
    /// Maximum instances across all three groups. Defaults to 100.
    #[schemars(range(min = 1, max = 256))]
    limit: Option<usize>,
}

fn page(
    total: usize,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<(usize, usize), String> {
    let start = offset.unwrap_or(0);
    let size = limit.unwrap_or(100);
    if start > total || !(1..=256).contains(&size) {
        return Err("Use a limit of 1–256 and an offset within the selection".into());
    }
    Ok((start, total.min(start + size)))
}

// Keep lists of owners because the editor permits temporary overlaps.
#[derive(Default)]
struct Grid {
    occupied: HashMap<At, Vec<u64>>,
    studs: HashMap<At, Vec<u64>>,
    pockets: HashMap<At, Vec<u64>>,
    blocks_stud: HashSet<At>,
}

impl Grid {
    fn new(model: &Model) -> Result<Self, String> {
        let mut grid = Self::default();
        for part in &model.parts {
            let id = part.instance_id.ok_or("Missing instanceId")?;
            let [x, y, z] = part.pos;
            for c in cells(part.brick)? {
                let top = y + c.top;
                let bottom = y + c.bottom;
                let (u, v) = (x + c.dx, z + c.dz);
                for layer in bottom..top {
                    grid.occupied.entry([u, layer, v]).or_default().push(id);
                }
                if c.stud {
                    grid.studs.entry([u, top, v]).or_default().push(id);
                }
                if c.pocket {
                    grid.pockets.entry([u, bottom, v]).or_default().push(id);
                } else if c.blocks_stud {
                    grid.blocks_stud.insert([u, bottom, v]);
                }
            }
        }
        Ok(grid)
    }

    fn free(
        &self,
        model: &Model,
        ids: Option<Vec<u64>>,
        layer: Option<i32>,
        target: Option<At>,
    ) -> Result<Vec<(At, u64)>, String> {
        let selected = ids.as_deref().map(unique_ids).transpose()?;
        if let Some(selected) = &selected {
            if model
                .parts
                .iter()
                .filter_map(|p| p.instance_id)
                .filter(|id| selected.contains(id))
                .count()
                != selected.len()
            {
                return Err("Unknown instanceId in selection".into());
            }
        }
        let mut result = Vec::new();
        for (&at, owners) in &self.studs {
            if layer.is_some_and(|y| y != at[1])
                || target.is_some_and(|p| p != at)
                || self.occupied.contains_key(&at)
            {
                continue;
            }
            for &id in owners {
                if selected.as_ref().is_none_or(|ids| ids.contains(&id)) {
                    result.push((at, id));
                }
            }
        }
        result.sort_unstable_by_key(|&([x, y, z], id)| (y, x, z, id));
        Ok(result)
    }

    // Test every layer of the body and both mating faces. No volume is
    // reserved for a stud that clears an inverted incline.
    fn score(&self, [x, y, z]: At, layout: &[Cell]) -> Option<(usize, usize)> {
        let (mut below, mut above) = (0, 0);
        for c in layout {
            let (u, v) = (x + c.dx, z + c.dz);
            if (y + c.bottom..y + c.top).any(|l| self.occupied.contains_key(&[u, l, v])) {
                return None;
            }
            if self.studs.contains_key(&[u, y + c.bottom, v]) {
                if c.blocks_stud {
                    return None;
                }
                below += usize::from(c.pocket);
            }
            if c.stud {
                let tip = [u, y + c.top, v];
                if self.blocks_stud.contains(&tip) {
                    return None;
                }
                above += usize::from(self.pockets.contains_key(&tip));
            }
        }
        Some((below, above))
    }
}

/// Each seated stud gives one (lower ID, upper ID, world grid cell).
pub(crate) fn contacts(model: &Model) -> Result<Vec<Contact>, String> {
    let grid = Grid::new(model)?;
    let mut result = Vec::new();
    for (at, lower) in grid.studs {
        let Some(upper) = grid.pockets.get(&at) else {
            continue;
        };
        // A large number of overlapping instances can otherwise produce a
        // quadratic number of duplicate connections at the same coordinate.
        if lower.len() * upper.len() > 200_000 - result.len() {
            return Err("Too many overlapping connections. Check validate_model first.".into());
        }
        for a in lower {
            for &b in upper {
                result.push((a, b, at));
            }
        }
    }
    result.sort_unstable();
    Ok(result)
}

pub fn available(model: &Model, args: Available) -> Result<Value, String> {
    let free = Grid::new(model)?.free(model, args.instance_ids, args.layer, None)?;
    let total = free.len();
    let (start, end) = page(total, args.offset, args.limit)?;
    let studs: Vec<_> = free[start..end]
        .iter()
        .map(|(at, id)| json!({"instanceId":id,"at":at}))
        .collect();
    Ok(
        json!({"studs":studs, "total":total, "offset":start, "nextOffset":(end < total).then_some(end)}),
    )
}

pub fn find(model: &Model, args: Find) -> Result<Value, String> {
    let limit = args.limit.unwrap_or(20);
    if !(1..=100).contains(&limit) {
        return Err("Use a limit of 1–100".into());
    }
    let b = if let Some(raw) = args.brick_id {
        if args.shape.is_some()
            || args.size.is_some()
            || args.height.is_some()
            || args.direction.is_some()
        {
            return Err("Supply brickId or separate geometry fields".into());
        }
        let id = raw
            .parse::<frustum_brick::id::BrickId>()
            .map_err(|e| e.to_string())?;
        crate::blueprint::brick_from_id(id, args.figure, None)?
    } else {
        make_brick(
            args.shape,
            args.size,
            args.height,
            args.direction,
            args.figure,
        )?
    };
    let layout = cells(b)?;
    let pockets: Vec<_> = layout.iter().filter(|c| c.pocket).collect();
    let grid = Grid::new(model)?;
    let free = grid.free(model, args.instance_ids, args.layer, args.at)?;
    let mut seen = HashSet::new();
    let mut matches = Vec::new();
    // Bound broad searches but always allow every alignment of a single
    // target stud, even for a 32×32 brick.
    let mut budget = 1_100_000;
    let mut complete = true;
    'search: for ([x, y, z], _) in free {
        for c in &pockets {
            if budget == 0 {
                complete = false;
                break 'search;
            }
            budget -= 1;
            let at = [x - c.dx, y, z - c.dz];
            if !in_grid(at) || !seen.insert(at) {
                continue;
            }
            if layout.len() > budget || seen.len() > 100_000 {
                seen.remove(&at);
                complete = false;
                break 'search;
            }
            budget -= layout.len();
            if let Some((below, above)) = grid.score(at, &layout) {
                matches.push((Reverse(below), Reverse(above), y, at[0], at[2]));
            }
        }
    }
    matches.sort_unstable();
    let truncated = !complete || matches.len() > limit;
    let placements: Vec<_> = matches
        .into_iter()
        .take(limit)
        .map(|(Reverse(below), Reverse(above), y, x, z)| {
            json!({"at":[x,y,z], "supportCount":below, "aboveCount":above})
        })
        .collect();
    Ok(json!({
        "placements":placements, "checked":seen.len(),
        "searchComplete":complete, "truncated":truncated
    }))
}

pub fn neighbors(model: &Model, args: Neighbors) -> Result<Value, String> {
    let id = args.instance_id;
    let part = model
        .parts
        .iter()
        .find(|p| p.instance_id == Some(id))
        .ok_or("Unknown instanceId")?;
    let grid = Grid::new(model)?;
    let mut above = BTreeMap::new();
    let mut below = BTreeMap::new();
    let mut side = HashSet::new();
    let mut overlapping = HashSet::new();
    let [x, y, z] = part.pos;
    for c in cells(part.brick)? {
        let (u, v) = (x + c.dx, z + c.dz);
        for layer in y + c.bottom..y + c.top {
            // Use the occupied cells for round edges and posed limbs. A part
            // sharing a cell is overlapping, even if it also shares a face.
            if let Some(owners) = grid.occupied.get(&[u, layer, v]) {
                overlapping.extend(owners.iter().copied());
            }
            for at in [
                [u + 1, layer, v],
                [u - 1, layer, v],
                [u, layer, v + 1],
                [u, layer, v - 1],
            ] {
                if let Some(owners) = grid.occupied.get(&at) {
                    side.extend(owners.iter().copied());
                }
            }
        }
        if c.stud {
            for &other in grid.pockets.get(&[u, y + c.top, v]).into_iter().flatten() {
                *above.entry(other).or_insert(0) += 1;
            }
        }
        if c.pocket {
            for &other in grid.studs.get(&[u, y + c.bottom, v]).into_iter().flatten() {
                *below.entry(other).or_insert(0) += 1;
            }
        }
    }
    let mut side: Vec<_> = side.difference(&overlapping).copied().collect();
    side.sort_unstable();
    let total = above.len() + below.len() + side.len();
    let (start, end) = page(total, args.offset, args.limit)?;
    let mut result = json!({"instanceId":id, "above":[], "below":[], "adjacent":[],
        "total":total, "offset":start, "nextOffset":(end < total).then_some(end)});
    let links = above
        .into_iter()
        .map(|(i, n)| ("above", i, n))
        .chain(below.into_iter().map(|(i, n)| ("below", i, n)))
        .chain(side.into_iter().map(|i| ("adjacent", i, 0)));
    for (group, other, n) in links.skip(start).take(end - start) {
        let row = if n == 0 {
            json!(other)
        } else {
            json!({"instanceId":other, "studCount":n})
        };
        result[group].as_array_mut().unwrap().push(row);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::Part;
    use crate::editor::{Create, Editor};
    use crate::validate::validate;
    use frustum_brick::{Brick, Height, Shape};
    use serde_json::from_value;

    fn model(parts: &[(Brick, At)]) -> Model {
        let mut model = Create::default().model().unwrap();
        for (i, &(brick, pos)) in parts.iter().enumerate() {
            model.parts.push(Part {
                finish: Default::default(),
                brick,
                pos,
                color: 0,
                instance_id: Some((i as u64 + 1) * 10),
            });
        }
        model
    }

    fn search(model: &Model, params: Value) -> Value {
        find(model, from_value(params).unwrap()).unwrap()
    }

    #[test]
    fn free_studs_and_neighbor_pages_count_only_seated_connections() {
        let base = Brick::new(2, 1);
        let plate = Brick {
            height: Height::Quad,
            ..base
        };
        let tile = Brick {
            shape: Shape::Tile,
            ..Brick::new(1, 1)
        };
        let stack = model(&[
            (base, [0, 0, 0]),
            (plate, [0, 4, 0]),
            (tile, [0, 5, 0]),
            (Brick::new(1, 1), [2, 4, 0]),
        ]);
        assert_eq!(
            contacts(&stack).unwrap(),
            [
                (10, 20, [0, 4, 0]),
                (10, 20, [1, 4, 0]),
                (20, 30, [0, 5, 0]),
            ]
        );
        let studs = |params| available(&stack, from_value(params).unwrap());
        assert_eq!(studs(json!({})).unwrap()["total"], 2);
        let page = studs(json!({"instanceIds":[10,20,30], "layer":5})).unwrap();
        assert_eq!(page["studs"], json!([{"at":[1,5,0],"instanceId":20}]));
        assert!(studs(json!({"instanceIds":[11]})).is_err());
        let links = |params| neighbors(&stack, from_value(params).unwrap()).unwrap();
        let first = links(json!({"instanceId":20,"limit":2}));
        assert_eq!(first["above"], json!([{"instanceId":30,"studCount":1}]));
        assert_eq!(first["below"], json!([{"instanceId":10,"studCount":2}]));
        assert_eq!(first["nextOffset"], 2);
        assert_eq!(
            links(json!({"instanceId":20,"offset":2}))["adjacent"],
            json!([40])
        );
    }

    #[test]
    fn rotated_studs_and_pockets_use_world_dimensions_and_incline_clearance() {
        let slope = Brick {
            shape: Shape::Slope,
            direction: 1,
            ..Brick::new(1, 3)
        };
        let deck = model(&[(slope, [0, 0, 0])]);
        let query = json!({"size":[3,1],"shape":"invertedSlope","direction":1,"instanceIds":[10]});
        assert_eq!(
            search(&deck, query.clone())["placements"],
            json!([{"at":[0,4,0],"supportCount":1,"aboveCount":0}])
        );
        let unit = Brick::new(1, 1);
        let mut deck = model(&[(unit, [0, 0, 0]), (unit, [1, 0, 0])]);
        assert_eq!(search(&deck, query.clone())["placements"], json!([]));
        deck.parts[1].pos[0] = 2;
        assert_eq!(search(&deck, query)["placements"][0]["supportCount"], 1);
        assert_eq!(
            search(&deck, json!({"shape":"invertedSlope","size":[3,1]}))["placements"],
            json!([])
        );
    }

    #[test]
    fn placements_check_overhead_stud_clearance_and_the_entire_body() {
        let inverted = Brick {
            shape: Shape::InvertedSlope,
            direction: 1,
            ..Brick::new(1, 3)
        };
        let mut stack = model(&[(Brick::new(1, 1), [0, 0, 0]), (inverted, [0, 8, 0])]);
        let query = json!({"size":[1,1],"layer":4});
        assert_eq!(
            search(&stack, query.clone())["placements"][0]["aboveCount"],
            1
        );
        stack.parts[0].pos[0] = 1;
        assert_eq!(search(&stack, query.clone())["placements"], json!([]));
        let tile = json!({"size":[1,1],"shape":"tile","layer":4});
        assert_eq!(
            search(&stack, tile.clone())["placements"][0]["aboveCount"],
            0
        );
        stack.parts[1].pos[1] = 6;
        assert_eq!(search(&stack, tile)["placements"], json!([]));
        assert_eq!(
            search(&stack, json!({"size":[1,1],"height":"quad","layer":4}))["placements"][0]["at"],
            json!([1, 4, 0])
        );
    }

    #[test]
    fn opposite_corner_rotations_offset_the_origin_from_the_target_stud() {
        let corner = Brick {
            shape: Shape::ConvexCorner,
            direction: 3,
            ..Brick::new(2, 3)
        };
        let deck = model(&[(corner, [-4, 0, -1])]);
        let result = search(
            &deck,
            json!({"shape":"convexInvertedSlope", "size":[3,2], "direction":1, "at":[-2,4,-1]}),
        );
        assert_eq!(
            result["placements"],
            json!([{"at":[-2,4,-2],"supportCount":1,"aboveCount":0}])
        );
    }

    #[test]
    fn round_neighbors_follow_the_occupied_cells_at_the_rim() {
        let round = Brick {
            shape: Shape::RoundBrick,
            ..Brick::new(7, 7)
        };
        let unit = Brick::new(1, 1);
        let m = model(&[(round, [0, 0, 0]), (unit, [0, 0, 0]), (unit, [7, 0, 0])]);
        let side = |id| {
            let args = from_value(json!({"instanceId":id})).unwrap();
            neighbors(&m, args).unwrap()["adjacent"].clone()
        };
        // The unit in the unused corner shares a face with the rim. The
        // unit beyond the other unused corner touches only the bounding box.
        assert_eq!(side(10), json!([20]));
        assert_eq!(side(20), json!([10]));
        assert_eq!(side(30), json!([]));
    }

    #[test]
    fn round_placement_counts_full_pockets_only() {
        let deck = model(&[(Brick::new(3, 3), [0, 0, 0])]);
        for size in [[1, 2], [2, 1], [2, 2]] {
            let query = json!({"size":size,"shape":"roundBrick"});
            assert_eq!(search(&deck, query)["placements"], json!([]));
        }
        let query = json!({"size":[3,3],"shape":"roundBrick","at":[1,4,1],"limit":1});
        assert_eq!(
            search(&deck, query)["placements"],
            json!([{"at":[0,4,0],"supportCount":5,"aboveCount":0}])
        );
    }

    #[test]
    fn placement_under_a_round_rim_clears_the_stud_without_counting_a_link() {
        let round = Brick {
            shape: Shape::RoundBrick,
            ..Brick::new(3, 3)
        };
        let mut stack = model(&[(Brick::new(1, 1), [0, 0, 0]), (round, [0, 8, 0])]);
        for (x, above) in [(0, 0), (1, 1)] {
            stack.parts[0].pos[0] = x;
            let result = search(&stack, json!({"size":[1,1],"layer":4}));
            assert_eq!(
                result["placements"],
                json!([{"at":[x,4,0],"supportCount":1,"aboveCount":above}])
            );
        }
    }

    #[test]
    fn placements_are_unique_ranked_and_bounded() {
        let deck = model(&[(Brick::new(2, 1), [0, 0, 0])]);
        let result = search(&deck, json!({"size":[2,1],"limit":1}));
        assert_eq!(result["checked"], 3);
        assert_eq!(
            result["placements"],
            json!([{"at":[0,4,0],"supportCount":2,"aboveCount":0}])
        );
        assert_eq!(result["truncated"], true);
        assert_eq!(result["searchComplete"], true);
        for invalid in [
            json!({"size":[0,1]}),
            json!({"size":[1,1],"direction":4}),
            json!({"size":[1,1],"limit":101}),
        ] {
            assert!(find(&deck, from_value(invalid).unwrap()).is_err());
        }
    }

    #[test]
    fn exposed_maple_stud_can_anchor_a_valid_tile() {
        let maple = include_str!("../../examples/tree/maple.json");
        let mut tree = Editor::new(Model::from_json(maple, None, None).unwrap())
            .unwrap()
            .model;
        let page = |offset| {
            available(
                &tree,
                from_value(json!({"offset":offset,"limit":1})).unwrap(),
            )
            .unwrap()
        };
        let first = page(0);
        assert_eq!(first["nextOffset"], 1);
        let last = page(first["total"].as_u64().unwrap() - 1);
        assert_eq!(last["nextOffset"], Value::Null);
        let at = &last["studs"][0]["at"];
        let result = search(
            &tree,
            json!({"size":[1,1],"at":at,"height":"quad","shape":"tile"}),
        );
        assert_eq!(&result["placements"][0]["at"], at);
        let tile = Brick {
            shape: Shape::Tile,
            height: Height::Quad,
            ..Brick::new(1, 1)
        };
        tree.parts.push(Part {
            finish: Default::default(),
            brick: tile,
            pos: from_value(at.clone()).unwrap(),
            color: 0,
            instance_id: Some(10000),
        });
        let ids: Vec<_> = tree.parts.iter().map(|p| p.instance_id.unwrap()).collect();
        assert_eq!(validate(&tree, &ids).unwrap()["valid"], true);
    }
}
