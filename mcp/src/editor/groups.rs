//! Named selections are session state. Prefabs are portable v1 blueprints.
use super::{footprint, resize, unique_ids, Editor, Groups, Model, Part, MAX_PARTS};
use frustum_brick::Shape;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateGroup {
    name: String,
    instance_ids: Vec<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Duplicate {
    group: String,
    /// Translation [studs, layers, studs] from the original.
    offset: [i16; 3],
    /// Optional new group containing the copies.
    name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    group: String,
    /// Translation per copy [studs, layers, studs].
    step: [i16; 3],
    /// Number of additional copies.
    #[schemars(range(min = 1, max = 9999))]
    count: usize,
    /// Optional new group containing all the copies.
    name: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Axis {
    X,
    Z,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mirror {
    group: String,
    axis: Axis,
    /// Reflect across the grid line x=plane or z=plane, in studs.
    plane: i16,
    /// Optional new group containing the reflected copies.
    name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SavePrefab {
    group: String,
    /// Optional file stem in the configured export directory.
    name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertPrefab {
    /// Frustum v1 blueprint object returned by save_prefab. IDs are reassigned.
    blueprint: serde_json::Map<String, Value>,
    /// Place the minimum corner of the assembly here.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    name: String,
}

pub(super) fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 64
        || name.chars().any(char::is_control)
    {
        return Err("Use a nonempty name of up to 64 bytes without surrounding whitespace or control characters".into());
    }
    Ok(())
}

fn add_group(groups: &mut Groups, name: String, ids: &[u64]) -> Result<(), String> {
    check_name(&name)?;
    if groups.contains_key(&name) {
        return Err(format!("Group {name:?} already exists"));
    }
    groups.insert(name, ids.to_vec());
    Ok(())
}

fn reflect(part: &mut Part, axis: Axis, plane: i16) {
    let size = footprint(part.brick);
    let (i, span) = match axis {
        Axis::X => (0, size[0]),
        Axis::Z => (2, size[1]),
    };
    part.pos[i] = 2 * i32::from(plane) - part.pos[i] - i32::from(span);
    // At turn zero ramps have a +Z ridge and corners point to (+X,+Z).
    // Reflecting a corner swaps the local axes even for rectangular pieces.
    let turns = match part.brick.shape {
        Shape::Brick | Shape::Tile | Shape::RidgeTile | Shape::RoundBrick | Shape::ArchBrick => {
            return
        }
        Shape::Slope | Shape::InvertedSlope => 0,
        Shape::Minifigure => {
            let pose = &mut part.brick.figure.pose;
            pose.head = -pose.head;
            std::mem::swap(&mut pose.left_arm, &mut pose.right_arm);
            std::mem::swap(&mut pose.left_leg, &mut pose.right_leg);
            0
        }
        Shape::InnerCorner
        | Shape::ConvexCorner
        | Shape::ConvexInvertedSlope
        | Shape::InvertedInnerCorner => 1,
    };
    let base = match axis {
        Axis::X => 4,
        Axis::Z => 6,
    };
    part.brick.direction = (base + turns - part.brick.direction) % 4;
    resize(&mut part.brick, size);
}

fn relocate(parts: &mut [Part], at: [i32; 3]) {
    let min: [i32; 3] = std::array::from_fn(|i| parts.iter().map(|p| p.pos[i]).min().unwrap_or(0));
    for part in parts {
        part.pos = std::array::from_fn(|i| part.pos[i] - min[i] + at[i]);
    }
}

impl Editor {
    pub(super) fn group_ids(&self, name: &str) -> Result<&[u64], String> {
        self.groups
            .get(name)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("Unknown group {name:?}"))
    }

    fn members(&self, name: &str) -> Result<Vec<Part>, String> {
        let ids = self.group_ids(name)?;
        let index: HashMap<_, _> = self
            .model
            .parts
            .iter()
            .map(|p| (p.instance_id.unwrap(), p))
            .collect();
        Ok(ids.iter().map(|id| index[id].clone()).collect())
    }

    pub fn create_group(&mut self, args: CreateGroup) -> Result<Value, String> {
        let mut ids = unique_ids(&args.instance_ids)?;
        for p in &self.model.parts {
            ids.remove(&p.instance_id.unwrap());
        }
        if !ids.is_empty() {
            return Err("Unknown instanceId in group".into());
        }
        let mut groups = self.groups.clone();
        add_group(&mut groups, args.name.clone(), &args.instance_ids)?;
        let mut result = self.commit_grouped(self.model.clone(), groups)?;
        result["group"] = json!(args.name);
        result["instanceIds"] = json!(args.instance_ids);
        Ok(result)
    }

    fn append_parts(
        &mut self,
        mut draft: Model,
        parts: Vec<Part>,
        name: Option<String>,
    ) -> Result<Value, String> {
        let mut ids = Vec::with_capacity(parts.len());
        for mut part in parts {
            let id = self.next_id + ids.len() as u64;
            ids.push(id);
            part.instance_id = Some(id);
            draft.parts.push(part);
        }
        let mut groups = self.groups.clone();
        if let Some(name) = &name {
            add_group(&mut groups, name.clone(), &ids)?;
        }
        let mut result = self.commit_grouped(draft, groups)?;
        result["group"] = json!(name);
        result["instanceIds"] = json!(ids);
        Ok(result)
    }

    pub fn duplicate(&mut self, args: Duplicate) -> Result<Value, String> {
        self.repeat(Repeat {
            group: args.group,
            step: args.offset,
            name: args.name,
            count: 1,
        })
    }

    pub fn repeat(&mut self, args: Repeat) -> Result<Value, String> {
        let source = self.members(&args.group)?;
        if args.step == [0; 3]
            || args.count == 0
            || args.count > (MAX_PARTS - self.model.parts.len()) / source.len()
        {
            return Err(format!(
                "Use a nonzero step and a positive copy count within {MAX_PARTS} total bricks"
            ));
        }
        let mut parts = Vec::with_capacity(args.count * source.len());
        for copy in 1..=args.count as i32 {
            for mut part in source.iter().cloned() {
                part.pos = std::array::from_fn(|i| part.pos[i] + copy * i32::from(args.step[i]));
                parts.push(part);
            }
        }
        self.append_parts(self.model.clone(), parts, args.name)
    }

    pub fn mirror(&mut self, args: Mirror) -> Result<Value, String> {
        let mut parts = self.members(&args.group)?;
        for p in &mut parts {
            reflect(p, args.axis, args.plane);
        }
        self.append_parts(self.model.clone(), parts, args.name)
    }

    pub fn save_prefab(&self, args: SavePrefab, dir: &Path) -> Result<Value, String> {
        let mut parts = self.members(&args.group)?;
        relocate(&mut parts, [0; 3]);
        let mut palette = Vec::new();
        let mut indices = HashMap::new();
        for p in &mut parts {
            if !super::in_grid(p.pos) {
                return Err("Group spans more than the prefab grid".into());
            }
            p.instance_id = None;
            p.color = *indices.entry(p.color).or_insert_with(|| {
                palette.push(self.model.palette[p.color].clone());
                palette.len() - 1
            });
        }
        let prefab = Model {
            name: args.group,
            seed: self.model.seed,
            season: None,
            palette,
            parts,
        };
        let stem = args
            .name
            .unwrap_or_else(|| format!("prefab-r{}", self.revision));
        let data = prefab.resolved_json().map_err(|e| e.to_string())?;
        let (path, _) = crate::export::write_file(dir, &stem, "json", data.as_bytes())?;
        Ok(json!({"path":path, "brickCount":prefab.parts.len(), "blueprint":prefab.resolved()}))
    }

    pub fn insert_prefab(&mut self, args: InsertPrefab) -> Result<Value, String> {
        let mut prefab = Model::from_json(&Value::Object(args.blueprint).to_string(), None, None)?;
        let mut draft = self.model.clone();
        if !super::in_grid(args.at) {
            return Err("Placement outside blueprint grid".into());
        }
        relocate(&mut prefab.parts, args.at);
        // Two models may give the same paint name different meanings.
        let mut colours: HashMap<_, _> = draft
            .palette
            .iter()
            .enumerate()
            .map(|(i, (_, rgb))| (*rgb, i))
            .collect();
        let mut names: HashSet<_> = draft.palette.iter().map(|(name, _)| name.clone()).collect();
        for p in &mut prefab.parts {
            let (name, rgb) = &prefab.palette[p.color];
            p.color = *colours.entry(*rgb).or_insert_with(|| {
                let mut candidate = name.clone();
                let mut suffix = 1;
                while !names.insert(candidate.clone()) {
                    candidate = format!("{name}-{suffix}");
                    suffix += 1;
                }
                draft.palette.push((candidate, *rgb));
                draft.palette.len() - 1
            });
        }
        self.append_parts(draft, prefab.parts, Some(args.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{editor::Create, validate::cells};
    use frustum_brick::Brick;
    use serde_json::from_value;

    #[test]
    fn mirrors_all_rotations_and_connectors_on_both_axes() {
        for shape in [
            Shape::Brick,
            Shape::Tile,
            Shape::RidgeTile,
            Shape::RoundBrick,
            Shape::ArchBrick,
            Shape::Slope,
            Shape::InvertedSlope,
            Shape::ConvexCorner,
            Shape::InnerCorner,
            Shape::ConvexInvertedSlope,
            Shape::InvertedInnerCorner,
        ] {
            for direction in 0..4 {
                let brick = Brick {
                    shape,
                    direction,
                    ..Brick::new(4, 3)
                };
                let original = Part {
                    brick,
                    pos: [-8, 11, 4],
                    color: 0,
                    instance_id: Some(71),
                };
                let [w, d] = footprint(brick).map(i32::from);
                for axis in [Axis::X, Axis::Z] {
                    let mut p = original.clone();
                    reflect(&mut p, axis, 3);
                    assert_eq!(footprint(p.brick), footprint(brick));
                    if matches!(
                        shape,
                        Shape::RidgeTile | Shape::RoundBrick | Shape::ArchBrick
                    ) {
                        assert_eq!(p.brick, brick);
                    }
                    let expected = match axis {
                        Axis::X => [6 + 8 - w, 11, 4],
                        Axis::Z => [-8, 11, 6 - 4 - d],
                    };
                    assert_eq!(p.pos, expected);
                    let reflected = cells(p.brick).unwrap();
                    for c in cells(brick).unwrap() {
                        let target = match axis {
                            Axis::X => (w - c.dx - 1, c.dz),
                            Axis::Z => (c.dx, d - c.dz - 1),
                        };
                        let r = reflected.iter().find(|r| (r.dx, r.dz) == target).unwrap();
                        assert_eq!(
                            (r.stud, r.pocket, r.blocks_stud),
                            (c.stud, c.pocket, c.blocks_stud)
                        );
                    }
                    reflect(&mut p, axis, 3);
                    assert_eq!(p, original);
                }
            }
        }
    }

    #[test]
    fn failed_copies_leave_groups_and_id_counter_unchanged() {
        let mut e = Editor::new(Create::default().model().unwrap()).unwrap();
        e.add(
            from_value(json!({"bricks":[{"at":[0,0,0],"size":[2,1],"color":"#000000"}]})).unwrap(),
        )
        .unwrap();
        let create = || from_value(json!({"name":"a","instanceIds":[1]})).unwrap();
        e.create_group(create()).unwrap();
        let stats = e.statistics();
        assert!(e.create_group(create()).is_err());
        assert!(e
            .repeat(Repeat {
                group: "a".into(),
                step: [32767, 0, 0],
                count: 2,
                name: Some("b".into())
            })
            .is_err());
        assert!(e
            .mirror(Mirror {
                group: "a".into(),
                axis: Axis::X,
                plane: 1,
                name: Some("a".into())
            })
            .is_err());
        assert_eq!(e.statistics(), stats);
        assert!(e.group_ids("b").is_err());
        assert_eq!(e.next_id, 2);
        e.remove(from_value(json!({"instanceIds":[1]})).unwrap())
            .unwrap();
        assert!(e.groups.is_empty());
        e.undo().unwrap();
        assert_eq!(e.group_ids("a").unwrap(), &[1]);
        e.undo().unwrap();
        assert!(e.groups.is_empty());
    }
}
