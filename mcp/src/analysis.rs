//! Grid-based assembly checks and conservative full-edge rectangle merges.

use crate::{
    blueprint::{Model, Part},
    connect::contacts,
    editor::{footprint, resize, unique_ids},
    validate::DoorColumns,
};
use frustum_brick::{Dimensions, Height, Shape};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Optimize {
    /// Apply the proposed merges in one edit. Defaults to a dry run.
    pub apply: Option<bool>,
    /// Only merge placements within this selection. Grouped placements are skipped.
    pub instance_ids: Option<Vec<u64>>,
}

struct Rectangle {
    part: Part,
    removed: Vec<u64>,
}

// Match the entire shared edge of parts in the same layer with the same
// shape, height, colour and finish. Joining them preserves each stud and pocket.
fn sweep(rectangles: &mut Vec<Rectangle>, model: &Model, axis: usize) {
    let span = |r: &Rectangle| {
        let p = &r.part;
        (
            p.pos[1],
            p.brick.shape as u8,
            p.brick.height as u8,
            model.palette[p.color].1,
            p.finish,
            p.pos[2 * (1 - axis)],
            footprint(p.brick)[1 - axis],
        )
    };
    let along = 2 * axis;
    rectangles.sort_unstable_by_key(|r| (span(r), r.part.pos[along], r.part.instance_id));
    // dedup_by passes the later element first and retains the earlier one.
    rectangles.dedup_by(|right, left| {
        let mut size = footprint(left.part.brick);
        let origin = left.part.pos;
        if span(left) != span(right)
            || origin[along] + i32::from(size[axis]) != right.part.pos[along]
        {
            return false;
        }
        size[axis] += footprint(right.part.brick)[axis];
        if size[axis] > 32 {
            return false;
        }
        // Keep the smallest instance ID and its orientation, even if the
        // surviving placement was originally on the far side of the join.
        if left.part.instance_id > right.part.instance_id {
            std::mem::swap(&mut left.part, &mut right.part);
        }
        left.part.pos = origin;
        resize(&mut left.part.brick, size);
        left.removed.push(right.part.instance_id.unwrap());
        left.removed.append(&mut right.removed);
        true
    });
}

pub fn optimize(
    model: &mut Model,
    args: Optimize,
    protected: &HashSet<u64>,
) -> Result<Value, String> {
    let selection = args.instance_ids.as_deref().map(unique_ids).transpose()?;
    let mut rectangles = Vec::new();
    let mut selected = 0;
    let mut skipped = 0;
    let mut has_span = false;
    for p in &model.parts {
        let id = p.instance_id.ok_or("Missing instanceId")?;
        if selection.as_ref().is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        selected += 1;
        if protected.contains(&id) {
            skipped += 1;
        } else if matches!(p.brick.shape, Shape::Brick | Shape::Tile)
            && p.brick.dimensions == Dimensions::default()
        {
            has_span |= p.brick.shape == Shape::Brick
                && p.brick.height == Height::Full
                && matches!(footprint(p.brick), [8, 2] | [2, 8]);
            rectangles.push(Rectangle {
                part: p.clone(),
                removed: Vec::new(),
            });
        }
    }
    if selection.is_some_and(|ids| ids.len() != selected) {
        return Err("Unknown instanceId in selection".into());
    }

    // Greedy X then Z. Bound the number of sorts even for overlapping drafts.
    for _ in 0..32 {
        let before = rectangles.len();
        sweep(&mut rectangles, model, 0);
        sweep(&mut rectangles, model, 1);
        if rectangles.len() == before {
            break;
        }
    }

    // Widening a paired-door lintel removes its side connections. Check the
    // whole model, since a selection may omit doors or either end support.
    let mut lintels = HashMap::new();
    if has_span && rectangles.iter().any(|r| !r.removed.is_empty()) {
        let id = |i: usize| model.parts[i].instance_id.unwrap();
        for lintel in DoorColumns::collect(model)?.lintels(model, &mut |_, _| {}) {
            lintels.insert(id(lintel.beam), lintel.ends.map(|end| end.map(id)));
        }
    }

    let before = model.parts.len();
    let mut replacements = Vec::new();
    let mut removed = HashSet::new();
    let mut updates = HashMap::new();
    rectangles.sort_unstable_by_key(|r| r.part.instance_id);
    for mut r in rectangles.into_iter().filter(|r| !r.removed.is_empty()) {
        let p = r.part;
        r.removed.sort_unstable();
        // A single replacement that contains the beam and every support
        // keeps the entire joint rigid, whichever instance ID survives.
        let kept = p.instance_id.unwrap();
        if !lintels.is_empty() {
            let contains = |id: &u64| *id == kept || r.removed.binary_search(id).is_ok();
            if std::iter::once(&kept)
                .chain(&r.removed)
                .filter_map(|id| lintels.get(id))
                .any(|ends| !ends.iter().flatten().all(contains))
            {
                continue;
            }
        }
        replacements.push(json!({
            "instanceId": p.instance_id, "removedInstanceIds": r.removed,
            "at": p.pos, "size": footprint(p.brick), "brickId": p.id(&model.palette).to_string()
        }));
        removed.extend(r.removed);
        updates.insert(kept, p);
    }
    let applied = args.apply.unwrap_or(false) && !removed.is_empty();
    if applied {
        model.parts.retain_mut(|p| {
            let id = p.instance_id.unwrap();
            if let Some(replacement) = updates.remove(&id) {
                *p = replacement;
            }
            !removed.contains(&id)
        });
    }
    Ok(json!({
        "applied": applied, "beforeCount": before, "afterCount": before - removed.len(),
        "savedCount": removed.len(), "skippedGroupedCount": skipped, "replacements": replacements
    }))
}

/// Trace downward paths through seated studs. Check each supported part's
/// footprint against the outer rows and columns carrying it, ignoring loads.
pub fn support(model: &Model) -> Result<Value, String> {
    const LIMIT: usize = 64;
    let mut seats = HashMap::<_, Vec<_>>::new();
    for (lower, upper, at) in contacts(model)? {
        seats.entry(upper).or_default().push((lower, at));
    }
    let mut parts: Vec<_> = model.parts.iter().collect();
    parts.sort_unstable_by_key(|p| (p.pos[1], p.instance_id));
    let base = parts.first().map(|p| p.pos[1]);
    let mut supported = HashSet::new();
    let mut unsupported = Vec::new();
    let mut overhangs = Vec::new();
    let mut overhang_count = 0;
    for p in parts {
        let id = p.instance_id.ok_or("Missing instanceId")?;
        if Some(p.pos[1]) == base {
            supported.insert(id);
            continue;
        }
        let size = footprint(p.brick).map(i32::from);
        // Half-open bounds in local grid cells. A nonempty span always ends
        // at least one cell beyond zero on both axes.
        let mut lo = size;
        let mut hi = [0, 0];
        for (lower, [x, _, z]) in seats.remove(&id).unwrap_or_default() {
            if supported.contains(&lower) {
                let cell = [x - p.pos[0], z - p.pos[2]];
                for i in 0..2 {
                    lo[i] = lo[i].min(cell[i]);
                    hi[i] = hi[i].max(cell[i] + 1);
                }
            }
        }
        if hi[0] == 0 {
            unsupported.push(id);
            continue;
        }
        supported.insert(id);
        let extent = lo[0].max(lo[1]).max(size[0] - hi[0]).max(size[1] - hi[1]);
        if extent > 0 {
            overhang_count += 1;
            if overhangs.len() < LIMIT {
                let outside = (0..2).any(|i| size[i] < 2 * lo[i] || size[i] > 2 * hi[i]);
                overhangs.push(json!({
                    "instanceId": id, "maxOverhangCells": extent, "centerOutsideSupportSpan": outside
                }));
            }
        }
    }
    Ok(json!({
        "baseLayer": base, "supportedCount": supported.len(),
        "unsupportedCount": unsupported.len(), "unsupportedInstanceIds": &unsupported[..unsupported.len().min(LIMIT)],
        "unsupportedTruncated": unsupported.len() > LIMIT, "overhangCount": overhang_count,
        "overhangs": overhangs, "overhangsTruncated": overhang_count > LIMIT,
        "limitations": "Assumes all lowest-layer parts rest on the base. Follows downward seated studs only. Overhang measures the footprint beyond supported rows and columns. Ignores internal gaps, loads, friction and balance."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_brick::Brick;
    use serde_json::from_value;

    fn part(id: u64, pos: [i32; 3], width: u8) -> Part {
        Part {
            finish: Default::default(),
            brick: Brick::new(width, 1),
            color: 0,
            pos,
            instance_id: Some(id),
        }
    }

    fn model(parts: Vec<Part>) -> Model {
        let mut m = crate::editor::Create::default().model().unwrap();
        m.palette = vec![("red".into(), 0xff0000), ("blue".into(), 0xff)];
        m.parts = parts;
        m
    }

    #[test]
    fn dry_run_matches_applied_two_axis_merge_with_rotated_survivor() {
        let mut m = model(vec![
            part(4, [-1, -3, 0], 1),
            part(1, [1, -3, 1], 1),
            part(3, [0, -3, 0], 2),
            part(2, [-1, -3, 1], 2),
        ]);
        m.parts[1].brick.direction = 1;
        let original = m.clone();
        let plan = optimize(&mut m, from_value(json!({})).unwrap(), &HashSet::new()).unwrap();
        assert_eq!(m, original);
        assert_eq!(plan["applied"], false);
        assert_eq!(plan["savedCount"], 3);
        m.parts.reverse();
        let apply = || from_value(json!({"apply":true})).unwrap();
        let result = optimize(&mut m, apply(), &HashSet::new()).unwrap();
        assert_eq!(result["applied"], true);
        assert_eq!(result["replacements"], plan["replacements"]);
        assert_eq!(
            result["replacements"][0]["removedInstanceIds"],
            json!([2, 3, 4])
        );
        assert_eq!(m.parts.len(), 1);
        assert_eq!(m.parts[0].instance_id, Some(1));
        assert_eq!(m.parts[0].pos, [-1, -3, 0]);
        assert_eq!(
            m.parts[0].brick,
            Brick {
                direction: 1,
                ..Brick::new(2, 3)
            }
        );
        assert_eq!(
            optimize(&mut m, apply(), &HashSet::new()).unwrap()["applied"],
            false
        );
    }

    #[test]
    fn large_grid_keeps_all_body_cells_studs_and_pockets() {
        let mut m = model(vec![]);
        for y in [0, 4] {
            for z in 0..33 {
                for x in 0..33 {
                    let mut p = part(m.parts.len() as u64 + 1, [x, y, z], 1);
                    p.brick.direction = ((x + z + 1) % 4) as u8;
                    if y == 4 {
                        p.brick.shape = Shape::Tile;
                    }
                    m.parts.push(p);
                }
            }
        }
        let args = from_value(json!({"apply":true})).unwrap();
        let report = optimize(&mut m, args, &HashSet::new()).unwrap();
        assert_eq!(report["afterCount"], 8);
        let mut occupied = HashSet::new();
        for p in &m.parts {
            let [x, y, z] = p.pos;
            for c in crate::validate::cells(p.brick).unwrap() {
                assert!((0..33).contains(&(x + c.dx)) && (0..33).contains(&(z + c.dz)));
                assert!(occupied.insert([x + c.dx, y, z + c.dz]));
                assert_eq!(c.stud, y == 0);
                assert!(c.pocket);
            }
        }
        assert_eq!(occupied.len(), 2 * 33 * 33);
    }

    #[test]
    fn optimization_preserves_paired_door_lintels_even_for_partial_selections() {
        use crate::{gravity, validate};
        use frustum_brick::architecture::Piece;
        let door = Brick {
            shape: Shape::Door,
            ..Brick::new(4, 1)
        };
        let mut frame = vec![
            part(1, [-1, 0, 0], 10),
            part(2, [0, 4, 0], 4),
            part(3, [4, 4, 0], 4),
            part(4, [-1, 28, 0], 1),
            part(5, [0, 28, 0], 8),
            part(6, [8, 28, 0], 1),
            // Same dimensions above the lintel, with no side links to lose.
            part(7, [-1, 32, 0], 1),
            part(8, [0, 32, 0], 8),
        ];
        frame[1].brick = door;
        frame[2].brick = Brick {
            direction: 2,
            ..door
        };
        for p in &mut frame[3..] {
            p.brick.studs_z = 2;
        }
        // The right end hangs from the lintel, one course above its post.
        for (x, height) in [(-1, 28), (8, 24)] {
            for y in (4..height).step_by(4) {
                frame.push(part(frame.len() as u64 + 1, [x, y, 0], 1));
            }
        }
        let stable = |m: &Model| {
            let ids: Vec<_> = m.parts.iter().map(|p| p.instance_id.unwrap()).collect();
            let report = validate::validate(m, &ids).unwrap();
            assert_eq!(report["valid"], true, "{report}");
            let fall = gravity::simulate(m, gravity::Gravity { ground_layer: None }).unwrap();
            assert_eq!(fall["moveCount"], 0, "{fall}");
        };
        for turns in 0..4 {
            let mut original = model(frame.clone());
            for p in &mut original.parts {
                let piece = Piece::new(p.pos, p.brick).turned(turns);
                p.pos = piece.at;
                p.brick = piece.brick;
            }
            stable(&original);
            for (color, selection, grouped, saved) in [
                (1, None, HashSet::new(), 1),
                (0, Some(vec![4, 5]), HashSet::new(), 0),
                (0, Some(vec![5, 6]), HashSet::new(), 0),
                (0, Some(vec![4, 5, 7, 8]), HashSet::new(), 1),
                (0, None, HashSet::from([6]), 1),
                // Joining all three pieces keeps both ends attached.
                (0, Some(vec![4, 5, 6]), HashSet::new(), 2),
                (0, None, HashSet::new(), 3),
            ] {
                let mut m = original.clone();
                m.parts[5].color = color;
                let before = m.clone();
                let args = |apply| Optimize {
                    apply: Some(apply),
                    instance_ids: selection.clone(),
                };
                let preview = optimize(&mut m, args(false), &grouped).unwrap();
                assert_eq!(m, before);
                assert_eq!(preview["savedCount"], saved, "turn {turns}: {preview}");
                assert_eq!(preview["skippedGroupedCount"], grouped.len());
                if saved == 1 {
                    assert_eq!(preview["replacements"][0]["removedInstanceIds"], json!([8]));
                }
                let applied = optimize(&mut m, args(true), &grouped).unwrap();
                assert_eq!(applied["replacements"], preview["replacements"]);
                assert_eq!(applied["applied"], saved != 0);
                assert_eq!(m.parts.len(), before.parts.len() - saved as usize);
                stable(&m);
            }
        }
    }

    #[test]
    fn selection_and_protection_are_checked_before_merging() {
        let mut m = model((0..5).map(|x| part(x as u64 + 1, [x, 0, 0], 1)).collect());
        for p in &mut m.parts {
            p.brick.shape = Shape::Tile;
            p.brick.height = Height::Quad;
        }
        let grouped = HashSet::from([2]);
        let args = |ids: &[u64]| from_value(json!({"apply":true,"instanceIds":ids})).unwrap();
        for ids in [&[][..], &[1, 1], &[1, 3, 4, 99]] {
            assert!(optimize(&mut m, args(ids), &grouped).is_err());
            assert_eq!(m.parts.len(), 5);
        }
        let report = optimize(&mut m, args(&[1, 2, 3, 4]), &grouped).unwrap();
        assert_eq!(report["skippedGroupedCount"], 1);
        assert_eq!(report["afterCount"], 4);
        assert_eq!(report["replacements"][0]["instanceId"], 3);
        assert_eq!(report["replacements"][0]["removedInstanceIds"], json!([4]));
        assert_eq!(m.parts[2].brick.shape, Shape::Tile);
        assert_eq!(m.parts[2].brick.height, Height::Quad);
        assert_eq!(footprint(m.parts[2].brick), [2, 1]);
    }

    #[test]
    fn no_merge_across_limits_holes_or_incompatible_parts() {
        let mut m = model(vec![
            part(1, [0, 0, 0], 32),
            part(2, [32, 0, 0], 1),
            part(3, [34, 0, 0], 1),
            part(4, [35, 0, 0], 1),
            part(5, [36, 0, 0], 1),
            part(6, [37, 0, 0], 1),
            part(7, [38, 0, 0], 1),
            part(8, [39, 0, 0], 1),
            part(9, [40, 0, 0], 1),
            part(10, [41, 4, 0], 1),
            part(11, [42, 0, 0], 1),
            part(12, [43, 0, 0], 1),
        ]);
        m.parts[3].color = 1;
        m.parts[4].brick.height = Height::Quad;
        m.parts[5].brick.shape = Shape::Tile;
        m.parts[6].brick.shape = Shape::Slope;
        m.parts[7].brick.shape = Shape::Slope;
        m.parts[10].brick.shape = Shape::RoundBrick;
        m.parts[11].brick.shape = Shape::RoundBrick;
        let report = optimize(&mut m, from_value(json!({})).unwrap(), &HashSet::new()).unwrap();
        assert_eq!(report["savedCount"], 0);
    }

    #[test]
    fn downward_paths_distinguish_bridges_cantilevers_and_a_stack_on_a_tile() {
        let mut m = model(vec![
            part(7, [10, -2, 0], 1),
            part(8, [10, 2, 0], 1),
            part(6, [10, -6, 0], 1),
            part(3, [0, -2, 0], 3),
            part(2, [2, -6, 0], 1),
            part(1, [0, -6, 0], 1),
            part(4, [2, 2, 0], 4),
            part(5, [4, 6, 0], 1),
        ]);
        m.parts[2].brick.shape = Shape::Tile;
        let report = support(&m).unwrap();
        assert_eq!(report["baseLayer"], -6);
        assert_eq!(report["supportedCount"], 6);
        assert_eq!(report["unsupportedInstanceIds"], json!([7, 8]));
        assert_eq!(
            report["overhangs"],
            json!([{
                "instanceId":4,"maxOverhangCells":3,"centerOutsideSupportSpan":true
            }])
        );
    }

    #[test]
    fn support_uses_rotated_pockets_and_handles_empty_models() {
        let empty = support(&model(vec![])).unwrap();
        assert!(empty["baseLayer"].is_null());
        assert_eq!(empty["supportedCount"], 0);
        let mut m = model(vec![part(1, [2, 0, 0], 1), part(2, [0, 4, 0], 1)]);
        m.parts[1].brick = Brick {
            shape: Shape::InvertedSlope,
            direction: 1,
            ..Brick::new(1, 3)
        };
        assert_eq!(support(&m).unwrap()["unsupportedInstanceIds"], json!([2]));
        m.parts[0].pos[0] = 0;
        assert_eq!(support(&m).unwrap()["unsupportedCount"], 0);
        assert_eq!(support(&m).unwrap()["overhangs"][0]["maxOverhangCells"], 2);
    }
}
