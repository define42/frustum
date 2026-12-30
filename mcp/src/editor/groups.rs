//! Named selections are session state. Prefabs are portable v1 blueprints.
use super::{footprint, resize, unique_ids, Editor, Groups, Model, Part, MAX_PARTS};
use frustum_brick::Shape;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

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
    #[schemars(range(min = 1, max = MAX_PARTS - 1))]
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

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertSavedPrefab {
    /// Exact saved stem returned by save_prefab or list_prefabs. No path or extension.
    prefab: String,
    /// Place the minimum corner of the assembly here.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    /// New group name for the inserted parts.
    name: String,
}

fn check_library(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if !meta.is_dir() => Err("Expected a regular prefab directory".into()),
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

// Saved prefabs have an empty marker next to the ordinary JSON export.
// This avoids reading unrelated JSON files (including full model exports).
fn prefab_path(dir: &Path, stem: &str) -> Option<(PathBuf, fs::Metadata)> {
    // The writer may add a suffix up to "-10000" to a 100-byte stem.
    if !crate::export::valid_stem(stem, 106) {
        return None;
    }
    let path = dir.join(format!("{stem}.json"));
    let marker = fs::symlink_metadata(path.with_extension("prefab")).ok()?;
    if !marker.is_file() || marker.len() != 0 {
        return None;
    }
    let meta = fs::symlink_metadata(&path).ok()?;
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return None;
    }
    meta.is_file().then_some((path, meta))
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
        // A door is symmetric front to back. Preserve the reflected hinge
        // edge by reversing its local X axis on the mirrored side.
        Shape::Door => 2,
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
                // Stop at the first out-of-grid copy, before a long run of
                // large steps could overflow the coordinate calculation.
                if !super::in_grid(part.pos) {
                    return Err("Placement outside blueprint grid".into());
                }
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
        check_library(dir)?;
        let (path, file) = crate::export::write_file(dir, &stem, "json", data.as_bytes())?;
        if let Err(e) = fs::File::create_new(path.with_extension("prefab")) {
            let _ = fs::remove_file(&path);
            return Err(format!("Could not mark saved prefab: {e}"));
        }
        let saved = file.trim_end_matches(".json");
        Ok(
            json!({"path":path, "prefab":saved, "brickCount":prefab.parts.len(), "blueprint":prefab.resolved()}),
        )
    }

    pub fn list_prefabs(&self, dir: &Path) -> Result<Value, String> {
        check_library(dir)?;
        let mut names = Vec::new();
        let files = match fs::read_dir(dir) {
            Ok(files) => files,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(json!({"prefabs": [], "count": 0}))
            }
            Err(e) => return Err(e.to_string()),
        };
        for entry in files {
            let name = entry.map_err(|e| e.to_string())?.file_name();
            if let Some(stem) = name.to_str().and_then(|s| s.strip_suffix(".prefab")) {
                if prefab_path(dir, stem).is_some() {
                    names.push(stem.to_owned());
                }
            }
        }
        names.sort_unstable();
        Ok(json!({"prefabs":names, "count":names.len()}))
    }

    pub fn insert_saved_prefab(
        &mut self,
        args: InsertSavedPrefab,
        dir: &Path,
    ) -> Result<Value, String> {
        check_library(dir)?;
        let (path, _meta) = prefab_path(dir, &args.prefab).ok_or("Unknown saved prefab")?;
        let file = fs::File::open(path).map_err(|e| e.to_string())?;
        // Reject replacement between the no-symlink check and opening the file.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let opened = file.metadata().map_err(|e| e.to_string())?;
            if (opened.dev(), opened.ino()) != (_meta.dev(), _meta.ino()) {
                return Err("Saved prefab changed while opening".into());
            }
        }
        let blueprint: serde_json::Map<String, Value> =
            serde_json::from_reader(BufReader::new(file)).map_err(|_| "Invalid saved prefab")?;
        // A saved selection is a resolved list without scene instance IDs.
        let parts = blueprint
            .get("parts")
            .and_then(Value::as_array)
            .ok_or("Expected a saved prefab")?;
        if parts.len() > MAX_PARTS || parts.iter().any(|p| p.get("instanceId").is_some()) {
            return Err("Expected a saved prefab without instance IDs".into());
        }
        self.insert_prefab(InsertPrefab {
            blueprint,
            at: args.at,
            name: args.name,
        })
    }

    pub fn insert_prefab(&mut self, args: InsertPrefab) -> Result<Value, String> {
        let prefab = Model::from_json(&Value::Object(args.blueprint).to_string(), None, None)?;
        self.insert_model(prefab, args.at, args.name)
    }

    pub(crate) fn insert_model(
        &mut self,
        mut prefab: Model,
        at: [i32; 3],
        name: String,
    ) -> Result<Value, String> {
        let mut draft = self.model.clone();
        if !super::in_grid(at) {
            return Err("Placement outside blueprint grid".into());
        }
        relocate(&mut prefab.parts, at);
        // Two models may give the same paint name different meanings.
        let mut palette = super::Palette::new(&mut draft.palette)?;
        for p in &mut prefab.parts {
            let (name, rgb) = &prefab.palette[p.color];
            p.color = palette.rgb(*rgb, Some(name));
        }
        self.append_parts(draft, prefab.parts, Some(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{editor::Create, validate::cells};
    use frustum_brick::Brick;
    use serde_json::from_value;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap();
            let dir = std::env::temp_dir().join(format!(
                "frustum-prefabs-{}-{}",
                std::process::id(),
                time.as_nanos()
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn source() -> Editor {
        let mut editor = Editor::new(Create::default().model().unwrap()).unwrap();
        editor
            .add(
                from_value(json!({"bricks":[{"at":[3,4,5],"size":[3,2],"color":"#000000"}]}))
                    .unwrap(),
            )
            .unwrap();
        editor
            .create_group(CreateGroup {
                name: "span".into(),
                instance_ids: vec![1],
            })
            .unwrap();
        editor
    }

    fn save() -> SavePrefab {
        SavePrefab {
            group: "span".into(),
            name: Some("beam".into()),
        }
    }

    fn insert(prefab: &str) -> InsertSavedPrefab {
        InsertSavedPrefab {
            prefab: prefab.into(),
            at: [-7, 6, 9],
            name: "new".into(),
        }
    }

    #[test]
    fn library_tracks_actual_export_names_across_sessions() {
        let tmp = TempDir::new();
        let dir = tmp.0.join("library");
        let a = source();
        assert_eq!(a.list_prefabs(&dir).unwrap()["count"], 0);
        assert!(!dir.exists());
        assert_eq!(a.save_prefab(save(), &dir).unwrap()["prefab"], "beam");
        assert_eq!(a.save_prefab(save(), &dir).unwrap()["prefab"], "beam-2");
        fs::copy(dir.join("beam.json"), dir.join("unmarked.json")).unwrap();
        let mut b = Editor::new(Create::default().model().unwrap()).unwrap();
        assert_eq!(
            b.list_prefabs(&dir).unwrap(),
            json!({"prefabs":["beam","beam-2"],"count":2})
        );
        assert!(b.insert_saved_prefab(insert("unmarked"), &dir).is_err());
        b.insert_saved_prefab(insert("beam-2"), &dir).unwrap();
        assert_eq!(b.model.parts[0].pos, [-7, 6, 9]);
        assert_eq!(b.group_ids("new").unwrap(), &[1]);
    }

    #[test]
    fn reject_invalid_library_entries_without_changing_model_or_files() {
        let tmp = TempDir::new();
        let mut e = source();
        e.save_prefab(save(), &tmp.0).unwrap();
        let stats = e.statistics();
        let dir = tmp.0.join("library");
        fs::create_dir(&dir).unwrap();
        let marker = dir.join("beam.prefab");
        fs::write(&marker, b"existing").unwrap();
        assert!(e.list_prefabs(&marker).is_err());
        assert!(e.save_prefab(save(), &dir).is_err());
        assert!(!dir.join("beam.json").exists());
        assert_eq!(fs::read(&marker).unwrap(), b"existing");
        fs::write(&marker, b"").unwrap();
        fs::write(dir.join("beam.json"), b"invalid JSON").unwrap();
        for bad in ["", "beam.json", "../beam", r"..\beam", "beam", "missing"] {
            assert!(e.insert_saved_prefab(insert(bad), &dir).is_err(), "{bad}");
        }
        assert_eq!(e.statistics(), stats);
    }

    #[cfg(unix)]
    #[test]
    fn ignore_linked_prefabs_markers_and_directories() {
        use std::os::unix::fs::symlink;
        let tmp = TempDir::new();
        let root = &tmp.0;
        let mut e = source();
        e.save_prefab(save(), root).unwrap();
        let dir = root.join("library");
        fs::create_dir(&dir).unwrap();
        symlink(root.join("beam.json"), dir.join("linked.json")).unwrap();
        fs::write(dir.join("linked.prefab"), b"").unwrap();
        symlink(root.join("beam.prefab"), dir.join("fake.prefab")).unwrap();
        fs::copy(root.join("beam.json"), dir.join("fake.json")).unwrap();
        assert_eq!(e.list_prefabs(&dir).unwrap()["count"], 0);
        assert!(e.insert_saved_prefab(insert("linked"), &dir).is_err());
        assert!(e.insert_saved_prefab(insert("fake"), &dir).is_err());
        let alias = root.join("alias");
        symlink(root, &alias).unwrap();
        assert!(e.list_prefabs(&alias).is_err());
        assert!(e.insert_saved_prefab(insert("beam"), &alias).is_err());
    }

    #[test]
    fn mirrors_all_rotations_and_connectors_on_both_axes() {
        for shape in [
            Shape::Brick,
            Shape::Tile,
            Shape::RidgeTile,
            Shape::RoundBrick,
            Shape::ArchBrick,
            Shape::Door,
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
                    ..Brick::new(4, if shape == Shape::Door { 1 } else { 3 })
                };
                let original = Part {
                    finish: Default::default(),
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
                    if shape == Shape::Door {
                        let flip = match axis {
                            Axis::X => direction % 2 == 0,
                            Axis::Z => direction % 2 == 1,
                        };
                        assert_eq!(
                            p.brick.direction,
                            if flip { (direction + 2) % 4 } else { direction }
                        );
                    }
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
    fn long_repeats_respect_the_model_budget_and_grid() {
        let mut e = source();
        let repeat = |step, count| Repeat {
            group: "span".into(),
            step: [step, 0, 0],
            count,
            name: None,
        };
        assert!(e.repeat(repeat(i16::MAX, 70_000)).is_err());
        let result = e.repeat(repeat(3, 10_000)).unwrap();
        assert_eq!(result["brickCount"], 10_001);
        assert!(result["triangleCount"].as_u64().unwrap() > 1_000_000);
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
