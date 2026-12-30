//! A tool call edits a draft. Only a completely checked draft replaces the
//! active model, its statistics and the preview's cached GLB.
use crate::blueprint::{FigureSpec, Finish, Model, Palette, Part};
use crate::glb;
use axum::body::Bytes;
use frustum_brick::{
    id::{BrickId, HANDLE_COLORS},
    Brick, Height, Shape, DOOR_DESIGNS,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub mod architecture;
pub mod figures;
pub mod groups;
pub mod tools;

type Groups = BTreeMap<String, Vec<u64>>;
type Snapshot = (Model, Groups);
const HISTORY: usize = 32;
const MAX_PARTS: usize = 1_000_000;
const MAX_TRIANGLES: usize = 500_000_000;
const MAX_ID: u64 = (1 << 53) - 1;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Template {
    Maple,
    Sapling,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Create {
    /// Display name. Defaults to the blueprint name or Untitled.
    name: Option<String>,
    /// Generate a built-in model instead of starting empty.
    template: Option<Template>,
    /// A Frustum v1 JSON object with groups or resolved parts. Omit template when supplied.
    blueprint: Option<serde_json::Map<String, Value>>,
    /// Optional generator override for editable groups or templates.
    seed: Option<u32>,
    /// summer, autumn or spring for editable groups or templates.
    season: Option<String>,
}

impl Create {
    pub fn model(self) -> Result<Model, String> {
        let input = match (self.template, self.blueprint) {
            (Some(_), Some(_)) => return Err("Supply only one of template or blueprint".into()),
            (Some(Template::Maple), None) => {
                Some(include_str!("../../examples/tree/maple.json").to_owned())
            }
            (Some(Template::Sapling), None) => {
                Some(include_str!("../../examples/tree/sapling.json").to_owned())
            }
            (None, Some(obj)) => Some(Value::Object(obj).to_string()),
            (None, None) => None,
        };
        let mut model = match input {
            Some(data) => Model::from_json(&data, self.seed, self.season)?,
            None => {
                if self.seed.is_some() || self.season.is_some() {
                    return Err("Supply a template or blueprint to use seed or season".into());
                }
                Model {
                    name: "Untitled".into(),
                    seed: 42,
                    season: None,
                    parts: Vec::new(),
                    palette: Vec::new(),
                }
            }
        };
        if let Some(name) = self.name {
            model.name = name;
        }
        Ok(model)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    Brick,
    Slope,
    InnerCorner,
    Tile,
    ConvexCorner,
    InvertedSlope,
    ConvexInvertedSlope,
    InvertedInnerCorner,
    RidgeTile,
    RoundBrick,
    ArchBrick,
    Door,
    Minifigure,
}

impl From<Kind> for Shape {
    fn from(k: Kind) -> Shape {
        match k {
            Kind::Brick => Shape::Brick,
            Kind::Slope => Shape::Slope,
            Kind::InnerCorner => Shape::InnerCorner,
            Kind::Tile => Shape::Tile,
            Kind::ConvexCorner => Shape::ConvexCorner,
            Kind::InvertedSlope => Shape::InvertedSlope,
            Kind::ConvexInvertedSlope => Shape::ConvexInvertedSlope,
            Kind::InvertedInnerCorner => Shape::InvertedInnerCorner,
            Kind::RidgeTile => Shape::RidgeTile,
            Kind::RoundBrick => Shape::RoundBrick,
            Kind::ArchBrick => Shape::ArchBrick,
            Kind::Door => Shape::Door,
            Kind::Minifigure => Shape::Minifigure,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Body {
    Full,
    Quad,
}

impl From<Body> for Height {
    fn from(h: Body) -> Height {
        match h {
            Body::Full => Height::Full,
            Body::Quad => Height::Quad,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Add {
    /// Bricks to add in one undoable operation.
    bricks: Vec<NewBrick>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewBrick {
    /// Minimum corner [x, y, z]. X/Z count studs and Y counts Quad layers.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    #[serde(flatten)]
    design: Design,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Update {
    /// Change each instance at most once. Unspecified fields stay unchanged.
    changes: Vec<Change>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    instance_id: u64,
    /// New minimum [x, layer, z] corner.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: Option<[i32; 3]>,
    #[serde(flatten)]
    design: Design,
}

/// Raw v1 Brick ID codes. Omitted fields retain their current values on update.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Material {
    #[serde(default, deserialize_with = "crate::blueprint::present")]
    #[schemars(with = "u8", range(min = 0, max = 15))]
    #[schemars(skip_serializing_if = "Option::is_none")]
    roughness: Option<u8>,
    #[serde(default, deserialize_with = "crate::blueprint::present")]
    #[schemars(with = "u8", range(min = 0, max = 7))]
    #[schemars(skip_serializing_if = "Option::is_none")]
    ior_code: Option<u8>,
    #[serde(default, deserialize_with = "crate::blueprint::present")]
    #[schemars(with = "u8", range(min = 0, max = 1))]
    #[schemars(skip_serializing_if = "Option::is_none")]
    metalness: Option<u8>,
    #[serde(default, deserialize_with = "crate::blueprint::present")]
    #[schemars(with = "u8", range(min = 0, max = 7))]
    #[schemars(skip_serializing_if = "Option::is_none")]
    transmission: Option<u8>,
    #[serde(default, deserialize_with = "crate::blueprint::present")]
    #[schemars(with = "u8", range(min = 0, max = 7))]
    #[schemars(skip_serializing_if = "Option::is_none")]
    opacity: Option<u8>,
    #[serde(default, deserialize_with = "crate::blueprint::present")]
    #[schemars(with = "u8", range(min = 0, max = 7))]
    #[schemars(skip_serializing_if = "Option::is_none")]
    emission: Option<u8>,
}

impl Material {
    fn apply(self, base: Finish) -> Result<Finish, String> {
        let finish = Finish {
            roughness: self.roughness.unwrap_or(base.roughness),
            ior_code: self.ior_code.unwrap_or(base.ior_code),
            metalness: self.metalness.unwrap_or(base.metalness),
            transmission: self.transmission.unwrap_or(base.transmission),
            opacity: self.opacity.unwrap_or(base.opacity),
            emission: self.emission.unwrap_or(base.emission),
        };
        BrickId::encode(finish.parameters()).map_err(|e| e.to_string())?;
        Ok(finish)
    }
}

fn optional_material<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Material>, D::Error> {
    crate::blueprint::object(d).map(Some)
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Design {
    /// Complete v1 design. Supply only brickId and optional matching figure settings, or use individual fields.
    #[schemars(regex(pattern = r"^0[xX][0-9A-Fa-f]{16}$"))]
    brick_id: Option<String>,
    /// World footprint after rotation. Required on add except for a door, minifigure or brickId.
    #[schemars(inner(range(min = 1, max = 32)))]
    size: Option<[u8; 2]>,
    /// Use #RRGGBB or a palette name. Required on add unless using brickId.
    color: Option<String>,
    shape: Option<Kind>,
    /// Door only. 0 Classic, 1 Panelled, 2 French, 3 Porthole, 4 Cottage.
    #[schemars(range(min = 0, max = 4))]
    door_design: Option<u8>,
    /// Door handle palette index. Defaults to 0 (brass). Use 1 for silver or 2 for black.
    #[schemars(range(min = 0, max = 31))]
    handle_color: Option<u8>,
    /// Per-instance pose and colours for a minifigure.
    #[serde(default, deserialize_with = "crate::blueprint::optional_figure")]
    #[schemars(with = "FigureSpec", skip_serializing_if = "Option::is_none")]
    figure: Option<FigureSpec>,
    /// Full (4 layers) or quad (1 layer). Doors use Full with a 20-layer opening.
    height: Option<Body>,
    /// Clockwise quarter turns. Turning without resizing preserves the local part.
    #[schemars(range(min = 0, max = 3))]
    direction: Option<u8>,
    #[serde(default, deserialize_with = "optional_material")]
    #[schemars(with = "Material")]
    material: Option<Material>,
}

impl Design {
    fn resolve(
        self,
        palette: &mut Palette<'_>,
        current: Option<&Part>,
    ) -> Result<(Brick, usize, Finish), String> {
        if let Some(raw) = self.brick_id {
            if self.size.is_some()
                || self.color.is_some()
                || self.shape.is_some()
                || self.door_design.is_some()
                || self.handle_color.is_some()
                || self.height.is_some()
                || self.direction.is_some()
                || self.material.is_some()
            {
                return Err(
                    "Supply brickId or separate design fields. Only figure can accompany brickId"
                        .into(),
                );
            }
            let id = raw.parse::<BrickId>().map_err(|e| e.to_string())?;
            let previous = current
                .filter(|p| p.brick.shape == Shape::Minifigure)
                .map(|p| p.brick.figure);
            let brick = crate::blueprint::brick_from_id(id, self.figure, previous)?;
            let params = id.decode();
            let color = palette.rgb(params.color, None);
            return Ok((brick, color, params.into()));
        }
        let mut brick = if let Some(p) = current {
            let mut b = p.brick;
            if let Some(v) = self.direction {
                b.direction = v;
            }
            if let Some(size) = self.size {
                resize(&mut b, size);
            }
            if let Some(v) = self.height {
                b.height = v.into();
            }
            if let Some(v) = self.shape {
                b.shape = v.into();
                if matches!(b.shape, Shape::Minifigure | Shape::Door) {
                    if self.size.is_none() {
                        b.studs_x = if b.shape == Shape::Door { 4 } else { 2 };
                        b.studs_z = 1;
                    }
                    if self.height.is_none() {
                        b.height = Height::Full;
                    }
                }
            }
            figures::configure(&mut b, self.figure)?;
            b
        } else {
            figures::make_brick(
                self.shape,
                self.size,
                self.height,
                self.direction,
                self.figure,
            )?
        };
        configure_door(&mut brick, self.door_design, self.handle_color)?;
        let color = match self.color {
            Some(c) => palette.color(&c)?,
            None => current.ok_or("Provide color or brickId")?.color,
        };
        let mut finish = current.map(|p| p.finish).unwrap_or_default();
        if let Some(patch) = self.material {
            finish = patch.apply(finish)?;
        }
        Ok((brick, color, finish))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Remove {
    pub instance_ids: Vec<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Inspect {
    /// Restrict results to these placements. Omit to read the whole model.
    instance_ids: Option<Vec<u64>>,
    /// Restrict results to one named group instead of supplying instanceIds.
    group: Option<String>,
    /// Include brickId, size, shape, colour, material codes, height and direction in a separate array.
    details: Option<bool>,
    /// Zero-based index within the selection, in layer order.
    offset: Option<usize>,
    /// Maximum number of placements to return. Omit for all.
    #[schemars(range(min = 1))]
    limit: Option<usize>,
}

impl Palette<'_> {
    fn color(&mut self, name: &str) -> Result<usize, String> {
        // A colour returned by get_model must reproduce the same paint even
        // if an imported swatch uses that hex string as a name for another RGB.
        if name.starts_with('#') {
            if let Ok(rgb) = crate::blueprint::paint_rgb(name) {
                return Ok(self.rgb(rgb, Some(name)));
            }
        }
        self.by_name.get(name).copied().ok_or_else(|| {
            format!("Unknown palette colour {name:?}. Use #RRGGBB or a palette name.")
        })
    }
}

pub(crate) fn resize(b: &mut Brick, [w, d]: [u8; 2]) {
    (b.studs_x, b.studs_z) = if b.direction % 2 == 0 { (w, d) } else { (d, w) };
}

pub(crate) fn footprint(b: Brick) -> [u8; 2] {
    if b.direction % 2 == 0 {
        [b.studs_x, b.studs_z]
    } else {
        [b.studs_z, b.studs_x]
    }
}

fn configure_door(
    b: &mut Brick,
    design: Option<u8>,
    handle_color: Option<u8>,
) -> Result<(), String> {
    if b.shape == Shape::Door {
        b.door_design = design.unwrap_or(b.door_design);
        if b.door_design as usize >= DOOR_DESIGNS.len() {
            return Err("Choose a doorDesign from 0 to 4".into());
        }
        b.handle_color = handle_color.unwrap_or(b.handle_color);
        if b.handle_color as usize >= HANDLE_COLORS.len() {
            return Err("Choose a handleColor from 0 to 31".into());
        }
    } else {
        if design.is_some() || handle_color.is_some() {
            return Err("Only a door accepts doorDesign or handleColor".into());
        }
        b.door_design = 0;
        b.handle_color = 0;
    }
    Ok(())
}

pub fn origin_mm(p: &Part) -> [f64; 3] {
    let [x, y, z] = p.pos.map(f64::from);
    let [w, d] = footprint(p.brick).map(f64::from);
    [(x + w / 2.) * 10., y * 10. / 3., (z + d / 2.) * 10.]
}

fn mesh_stats(b: Brick) -> Result<(usize, [f64; 3], [f64; 3]), String> {
    let mesh = b.mesh().map_err(|e| e.to_string())?;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &mesh.positions {
        for i in 0..3 {
            min[i] = min[i].min(v[i].into());
            max[i] = max[i].max(v[i].into());
        }
    }
    Ok((mesh.triangle_count(), min, max))
}

fn stats(model: &Model) -> Result<Value, String> {
    stats_with_limit(model, MAX_TRIANGLES).map(|(summary, _)| summary)
}

pub(crate) fn stats_with_limit(
    model: &Model,
    max_triangles: usize,
) -> Result<(Value, usize), String> {
    if model.name.trim().is_empty() || model.name.len() > 256 {
        return Err("Use a nonempty model name of up to 256 bytes".into());
    }
    if model.parts.len() > MAX_PARTS {
        return Err(format!("Limit is {MAX_PARTS} bricks"));
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut by_shape = BTreeMap::new();
    let mut designs = HashSet::new();
    let mut cache = HashMap::new();
    let mut triangles = 0;
    for p in &model.parts {
        let b = p.brick;
        let key = (
            b.shape as u8,
            b.height as u8,
            b.studs_x,
            b.studs_z,
            b.direction,
            b.door_design,
            b.handle_color,
            b.figure.hair_style,
            b.figure.pose,
        );
        let (count, min, max) = if let Some(&v) = cache.get(&key) {
            v
        } else {
            let v = mesh_stats(b)?;
            cache.insert(key, v);
            v
        };
        triangles += count;
        if triangles > max_triangles {
            return Err(format!("Preview limit is {max_triangles} triangles"));
        }
        let base = origin_mm(p);
        for i in 0..3 {
            lo[i] = lo[i].min(base[i] + min[i]);
            hi[i] = hi[i].max(base[i] + max[i]);
        }
        designs.insert(p.id(&model.palette));
        *by_shape.entry(shape_name(b.shape)).or_insert(0usize) += 1;
    }
    let dimensions = (!model.parts.is_empty())
        .then(|| [0, 1, 2].map(|i| ((hi[i] - lo[i]) * 1000.).round() / 1000.));
    Ok((
        json!({"brickCount":model.parts.len(),"triangleCount":triangles,"uniqueDesigns":designs.len(),
        "dimensionsMm":dimensions,"byShape":by_shape}),
        triangles,
    ))
}

fn shape_name(shape: Shape) -> &'static str {
    match shape {
        Shape::Brick => "brick",
        Shape::Slope => "slope",
        Shape::InnerCorner => "innerCorner",
        Shape::Tile => "tile",
        Shape::ConvexCorner => "convexCorner",
        Shape::InvertedSlope => "invertedSlope",
        Shape::ConvexInvertedSlope => "convexInvertedSlope",
        Shape::InvertedInnerCorner => "invertedInnerCorner",
        Shape::RidgeTile => "ridgeTile",
        Shape::RoundBrick => "roundBrick",
        Shape::ArchBrick => "archBrick",
        Shape::Door => "door",
        Shape::Minifigure => "minifigure",
    }
}

#[derive(PartialEq)]
enum Checks {
    AllowOverlap,
    NoOverlap,
    Connected,
}

fn validate_draft(index: &mut crate::validate::Index, model: &Model) -> Result<Value, String> {
    let ids = model
        .parts
        .iter()
        .map(|p| p.instance_id.ok_or("Missing instanceId"))
        .collect::<Result<Vec<_>, _>>()?;
    index.check(model, &ids)
}

pub struct Editor {
    // Shares the session lock, but is independent of model history and checkpoints.
    pub(crate) content: Option<frustum_content::Store>,
    pub(crate) world: Option<crate::world::Session>,
    pub model: Model,
    pub revision: u64,
    next_id: u64,
    groups: Groups,
    history: VecDeque<Snapshot>,
    checkpoints: BTreeMap<String, Snapshot>,
    summary: Value,
    cached_glb: Option<Bytes>,
    index: crate::validate::Index,
    cached_validation: Option<Value>,
}

impl Editor {
    pub fn new(mut model: Model) -> Result<Self, String> {
        let mut next = 1;
        prepare(&mut model, &mut next)?;
        let summary = stats(&model)?;
        Ok(Self {
            content: None,
            world: None,
            model,
            revision: 0,
            next_id: next,
            groups: Groups::new(),
            history: VecDeque::new(),
            checkpoints: BTreeMap::new(),
            summary,
            cached_glb: None,
            index: Default::default(),
            cached_validation: None,
        })
    }

    pub fn statistics(&self) -> Value {
        let mut result = self.summary.clone();
        result["name"] = json!(self.model.name);
        result["revision"] = json!(self.revision);
        result["undoDepth"] = json!(self.history.len());
        result["groupCount"] = json!(self.groups.len());
        result["checkpoints"] = json!(self.checkpoints.keys().collect::<Vec<_>>());
        result
    }

    pub fn inspect(&self, request: Inspect) -> Result<Value, String> {
        let mut model = self.model.clone();
        let selection = match (request.group, &request.instance_ids) {
            (Some(_), Some(_)) => return Err("Supply only one of group or instanceIds".into()),
            (Some(name), None) => Some(self.group_ids(&name)?),
            (None, ids) => ids.as_deref(),
        };
        if let Some(ids) = selection {
            let ids = unique_ids(ids)?;
            model
                .parts
                .retain(|p| ids.contains(&p.instance_id.unwrap()));
            if model.parts.len() != ids.len() {
                return Err("Unknown instanceId in selection".into());
            }
        }
        let offset = request.offset.unwrap_or(0);
        let limit = request.limit.unwrap_or(MAX_PARTS);
        if limit == 0 || offset > model.parts.len() {
            return Err("Use a positive limit and an offset within the selection".into());
        }
        let count = model.parts.len();
        model.parts.drain(..offset);
        model.parts.truncate(limit);
        let end = offset + model.parts.len();
        let mut result = json!({
            "name": model.name,
            "brickCount": self.model.parts.len(),
            "nextOffset": (end < count).then_some(end),
            "blueprint": null,
            "groups": self.groups,
        });
        if !model.parts.is_empty() {
            result["blueprint"] = json!(model.resolved());
        }
        if request.details.unwrap_or(false) {
            result["details"] = Value::Array(
                model
                    .parts
                    .iter()
                    .map(|p| {
                        let b = p.brick;
                        let mut detail = json!({
                            "instanceId": p.instance_id,
                            "brickId": p.id(&model.palette).to_string(),
                            "material": p.finish,
                            "shape": shape_name(b.shape),
                            "size": footprint(b),
                            "direction": b.direction,
                            "at": p.pos,
                            "height": if b.height==Height::Full {"full"} else {"quad"},
                            "color": format!("#{:06X}",model.palette[p.color].1),
                        });
                        if b.shape == Shape::Door {
                            detail["doorDesign"] = json!(b.door_design);
                            detail["doorDesignName"] = json!(DOOR_DESIGNS[b.door_design as usize]);
                            detail["handleColor"] = json!(b.handle_color);
                            detail["handleColorHex"] =
                                json!(format!("#{:06X}", HANDLE_COLORS[b.handle_color as usize]));
                            detail["heightLayers"] = json!(b.height_layers());
                        }
                        if b.shape == Shape::Minifigure {
                            detail["figure"] = json!(FigureSpec::from(b.figure));
                        }
                        detail
                    })
                    .collect(),
            );
        }
        Ok(result)
    }

    fn commit(&mut self, draft: Model) -> Result<Value, String> {
        self.commit_grouped(draft, self.groups.clone())
    }

    fn commit_grouped(&mut self, draft: Model, groups: Groups) -> Result<Value, String> {
        self.commit_checked(draft, groups, Checks::AllowOverlap)
    }

    fn commit_checked(
        &mut self,
        mut draft: Model,
        mut groups: Groups,
        checks: Checks,
    ) -> Result<Value, String> {
        let mut next = self.next_id;
        prepare(&mut draft, &mut next)?;
        let summary = stats(&draft)?;
        if !groups.is_empty() {
            let live: HashSet<_> = draft.parts.iter().filter_map(|p| p.instance_id).collect();
            groups.retain(|_, ids| {
                ids.retain(|id| live.contains(id));
                !ids.is_empty()
            });
            if groups.values().map(Vec::len).sum::<usize>() > 4 * MAX_PARTS {
                return Err("Too many group memberships".into());
            }
        }
        // Enforce the part and mesh budgets before building the spatial index.
        // On error only the reusable spatial index advances to the draft.
        let validation = if checks == Checks::AllowOverlap {
            None
        } else {
            let report = validate_draft(&mut self.index, &draft)?;
            if let Some(first) = report["collisions"].as_array().and_then(|v| v.first()) {
                // Generated IDs have not yet been returned to the caller. Name
                // the affected groups so a recipe can be corrected in place.
                let names: Vec<_> = groups
                    .iter()
                    .filter(|(_, members)| {
                        first["instanceIds"].as_array().is_some_and(|ids| {
                            ids.iter()
                                .filter_map(Value::as_u64)
                                .any(|id| members.contains(&id))
                        })
                    })
                    .take(4)
                    .map(|(name, _)| name)
                    .collect();
                return Err(format!(
                    "Expected a collision-free result, found {first} (groups {names:?})"
                ));
            }
            if checks == Checks::Connected && report["valid"] != true {
                return Err(format!(
                    "Expected one connected assembly, found {} components",
                    report["connectedComponents"]
                ));
            }
            Some(report)
        };
        let old = std::mem::replace(&mut self.model, draft);
        let old_groups = std::mem::replace(&mut self.groups, groups);
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back((old, old_groups));
        self.next_id = next;
        self.summary = summary;
        self.revision += 1;
        self.cached_glb = None;
        let mut result = self.statistics();
        if let Some(report) = &validation {
            result["connectedComponents"] = report["connectedComponents"].clone();
        }
        self.cached_validation = validation;
        Ok(result)
    }

    pub fn create(&mut self, request: Create) -> Result<Value, String> {
        self.commit_grouped(request.model()?, Groups::new())
    }

    pub fn add(&mut self, request: Add) -> Result<Value, String> {
        self.add_checked(request, Checks::AllowOverlap)
    }

    fn add_checked(&mut self, request: Add, checks: Checks) -> Result<Value, String> {
        if request.bricks.is_empty() || self.model.parts.len() + request.bricks.len() > MAX_PARTS {
            return Err(format!(
                "Add at least one brick and stay within {MAX_PARTS} total"
            ));
        }
        let mut draft = self.model.clone();
        let mut ids = Vec::new();
        let mut palette = Palette::new(&mut draft.palette)?;
        for spec in request.bricks {
            let (brick, color, finish) = spec.design.resolve(&mut palette, None)?;
            let id = self.next_id + ids.len() as u64;
            ids.push(id);
            draft.parts.push(Part {
                finish,
                brick,
                color,
                pos: spec.at,
                instance_id: Some(id),
            });
        }
        let mut result = self.commit_checked(draft, self.groups.clone(), checks)?;
        result["instanceIds"] = json!(ids);
        Ok(result)
    }

    pub fn update(&mut self, request: Update) -> Result<Value, String> {
        let ids = request
            .changes
            .iter()
            .map(|c| c.instance_id)
            .collect::<Vec<_>>();
        unique_ids(&ids)?;
        let mut draft = self.model.clone();
        let mut index: HashMap<_, _> = draft
            .parts
            .iter_mut()
            .map(|p| (p.instance_id.unwrap(), p))
            .collect();
        let mut palette = Palette::new(&mut draft.palette)?;
        for c in request.changes {
            let p = index
                .remove(&c.instance_id)
                .ok_or_else(|| format!("Unknown instanceId {}", c.instance_id))?;
            if let Some(at) = c.at {
                p.pos = at;
            }
            (p.brick, p.color, p.finish) = c.design.resolve(&mut palette, Some(p))?;
        }
        if draft == self.model {
            return Err("No changes supplied".into());
        }
        self.commit(draft)
    }

    pub fn remove(&mut self, request: Remove) -> Result<Value, String> {
        let ids = unique_ids(&request.instance_ids)?;
        let mut draft = self.model.clone();
        draft
            .parts
            .retain(|p| !ids.contains(&p.instance_id.unwrap()));
        if self.model.parts.len() - draft.parts.len() != ids.len() {
            return Err("Unknown instanceId in removal".into());
        }
        self.commit(draft)
    }

    pub fn undo(&mut self) -> Result<Value, String> {
        let (restored, groups) = self.history.pop_back().ok_or("Nothing to undo")?;
        self.summary = stats(&restored)?;
        self.model = restored;
        self.groups = groups;
        self.revision += 1;
        self.cached_glb = None;
        self.cached_validation = None;
        Ok(self.statistics())
    }

    pub fn glb(&mut self) -> Result<Bytes, String> {
        if self.model.parts.is_empty() {
            return Err("Model is empty".into());
        }
        if let Some(bytes) = &self.cached_glb {
            return Ok(bytes.clone());
        }
        let (data, _) =
            glb::encode(&self.model.parts, &self.model.palette).map_err(|e| e.to_string())?;
        let bytes = Bytes::from(data);
        self.cached_glb = Some(bytes.clone());
        Ok(bytes)
    }
}

pub(crate) fn in_grid(pos: [i32; 3]) -> bool {
    pos.iter().all(|v| (-32800..=32800).contains(v))
}

fn prepare(model: &mut Model, next: &mut u64) -> Result<(), String> {
    // Imported instance IDs survive round trips. Newly created IDs never
    // recycle a deleted placement, even after undo.
    for part in &model.parts {
        if !in_grid(part.pos) {
            return Err("Placement outside blueprint grid".into());
        }
        let Some(id) = part.instance_id else { continue };
        if id > MAX_ID {
            return Err("Instance ID space exhausted".into());
        }
        *next = (*next).max(id + 1);
    }
    for p in &mut model.parts {
        if p.instance_id.is_none() {
            if *next > MAX_ID {
                return Err("Instance ID space exhausted".into());
            }
            p.instance_id = Some(*next);
            *next += 1;
        }
    }
    model.parts.sort_by_key(|p| p.pos[1]);
    Ok(())
}

pub(crate) fn unique_ids(values: &[u64]) -> Result<HashSet<u64>, String> {
    let set = values.iter().copied().collect::<HashSet<_>>();
    if set.is_empty() || set.len() != values.len() {
        return Err("Provide a nonempty list of distinct instance IDs".into());
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::from_value;

    #[test]
    #[ignore = "allocates a million placements"]
    fn accepts_both_model_limits_and_rejects_excess_independently() {
        // A 1×20 brick has exactly 500 display triangles. The editor counts
        // each placement while computing mesh statistics only once.
        let mut model = Create::default().model().unwrap();
        model.palette.push(("Red".into(), 0xff0000));
        model.parts.reserve_exact(1_000_001);
        for i in 0..1_000_000 {
            model.parts.push(Part {
                finish: Default::default(),
                brick: Brick::new(1, 20),
                pos: [i % 1000, 0, (i / 1000) * 20],
                color: 0,
                instance_id: None,
            });
        }
        let summary = stats(&model).unwrap();
        assert_eq!(summary["brickCount"], 1_000_000);
        assert_eq!(summary["triangleCount"], 500_000_000);

        model.parts.push(model.parts[0].clone());
        assert_eq!(stats(&model).unwrap_err(), "Limit is 1000000 bricks");
        model.parts.pop();
        model.parts[0].brick = Brick::new(1, 21);
        assert_eq!(
            stats(&model).unwrap_err(),
            "Preview limit is 500000000 triangles"
        );
    }

    #[test]
    fn door_handles_are_independent_despite_matching_leaf_meshes() {
        let mut editor = Editor::new(Create::default().model().unwrap()).unwrap();
        let stats = editor
            .add(
                from_value(json!({"bricks":[
                    {"at":[0,0,0],"shape":"door","color":"#287da1"},
                    {"at":[4,0,0],"shape":"door","color":"#287da1","handleColor":1}
                ]}))
                .unwrap(),
            )
            .unwrap();
        assert_eq!(stats["uniqueDesigns"], 2);
        let details = editor
            .inspect(Inspect {
                details: Some(true),
                ..Inspect::default()
            })
            .unwrap();
        assert_eq!(details["details"][0]["handleColor"], 0);
        assert_eq!(details["details"][0]["handleColorHex"], "#FFB32E");
        assert_eq!(details["details"][1]["handleColor"], 1);
        assert_eq!(details["details"][1]["handleColorHex"], "#C4CBD3");
        // The GLB cache must retain two distinct sets of vertex colours.
        let original = editor.glb().unwrap();
        let end = 20 + u32::from_le_bytes(original[12..16].try_into().unwrap()) as usize;
        let gltf: Value = serde_json::from_slice(&original[20..end]).unwrap();
        assert_ne!(gltf["nodes"][0]["mesh"], gltf["nodes"][1]["mesh"]);
        let changed = editor
            .update(
                from_value(json!({"changes":[
                    {"instanceId":1,"handleColor":1}
                ]}))
                .unwrap(),
            )
            .unwrap();
        assert_eq!(changed["uniqueDesigns"], 1);
        assert_ne!(editor.glb().unwrap(), original);
        editor.undo().unwrap();
        assert_eq!(editor.glb().unwrap(), original);
    }

    #[test]
    fn editing_a_packed_door_preserves_its_material_and_untouched_fields() {
        let mut editor = Editor::new(Create::default().model().unwrap()).unwrap();
        let mut params = frustum_brick::id::Parameters::new(4, 1, 0x287da1);
        params.shape_type = Shape::Door as u8;
        params.direction = 3;
        params.door_design = 2;
        params.handle_color = 6;
        params.roughness = 3;
        params.emission = 4;
        let id = BrickId::encode(params).unwrap();
        let add = json!({"bricks":[{"at":[0,0,0],"brickId":id.to_string()}]});
        editor.add(from_value(add).unwrap()).unwrap();
        assert_eq!(editor.model.parts[0].id(&editor.model.palette), id);
        let update = |v: Value| from_value(json!({"changes":[v]})).unwrap();
        for field in ["doorDesign", "handleColor"] {
            let mixed = json!({"instanceId":1,"brickId":id.to_string(), (field):0});
            assert!(editor.update(update(mixed)).is_err());
        }
        editor
            .update(update(
                json!({"instanceId":1,"handleColor":7,"material":{"metalness":1}}),
            ))
            .unwrap();
        params.handle_color = 7;
        params.metalness = 1;
        let changed = BrickId::encode(params).unwrap();
        assert_eq!(editor.model.parts[0].id(&editor.model.palette), changed);
        let restored =
            Model::from_json(&editor.model.resolved_json().unwrap(), None, None).unwrap();
        assert_eq!(restored.parts[0].id(&restored.palette), changed);
    }

    #[test]
    fn door_designs_survive_edits_cache_keys_and_resolved_blueprints() {
        let mut editor = Editor::new(Create::default().model().unwrap()).unwrap();
        let stats = editor
            .add(
                from_value(json!({"bricks":[
                    {"at":[0,0,0],"shape":"door","color":"#287da1"},
                    {"at":[4,0,0],"shape":"door","doorDesign":3,"color":"#287da1"}
                ]}))
                .unwrap(),
            )
            .unwrap();
        assert_eq!(stats["uniqueDesigns"], 2);
        assert_eq!(stats["byShape"]["door"], 2);
        let counts: Vec<_> = editor
            .model
            .parts
            .iter()
            .map(|p| p.brick.mesh().unwrap().triangle_count())
            .collect();
        assert_ne!(counts[0], counts[1]);
        assert_eq!(stats["triangleCount"], counts[0] + counts[1]);
        let update = |v: Value| from_value(json!({"changes":[v]})).unwrap();
        editor
            .update(update(json!({"instanceId":1,"handleColor":31})))
            .unwrap();
        editor
            .update(update(json!({"instanceId":1,"doorDesign":2,"direction":3})))
            .unwrap();
        let record = editor
            .inspect(Inspect {
                details: Some(true),
                ..Inspect::default()
            })
            .unwrap();
        let d = &record["details"][0];
        assert_eq!(d["size"], json!([1, 4]));
        assert_eq!(d["doorDesign"], 2);
        assert_eq!(d["doorDesignName"], "French");
        assert_eq!(d["handleColor"], 31);
        assert_eq!(d["handleColorHex"], "#C4A5E6");
        assert_eq!(d["heightLayers"], 20);
        let restored = Model::from_json(&record["blueprint"].to_string(), None, None).unwrap();
        assert_eq!(restored.parts, editor.model.parts);
        let glb = editor.glb().unwrap();
        for change in [
            json!({"instanceId":1,"size":[4,1]}),
            json!({"instanceId":1,"height":"quad"}),
            json!({"instanceId":1,"doorDesign":5}),
            json!({"instanceId":1,"handleColor":32}),
            json!({"instanceId":1,"shape":"brick","handleColor":0}),
            json!({"instanceId":1,"shape":"brick","doorDesign":0}),
        ] {
            assert!(editor.update(update(change)).is_err());
            assert_eq!(editor.glb().unwrap(), glb);
        }
        editor
            .update(update(
                json!({"instanceId":1,"shape":"brick","size":[2,2],"height":"quad"}),
            ))
            .unwrap();
        assert_eq!(editor.model.parts[0].brick.door_design, 0);
        assert_eq!(editor.model.parts[0].brick.handle_color, 0);
        editor
            .update(update(json!({"instanceId":1,"shape":"door"})))
            .unwrap();
        assert_eq!(footprint(editor.model.parts[0].brick), [1, 4]);
    }

    #[test]
    fn undo_preserves_ids_and_failed_batches_do_not_consume_them() {
        let mut e = Editor::new(Create::default().model().unwrap()).unwrap();
        let add = |c: &str| {
            from_value(json!({"bricks":[{"at":[0,0,0],"size":[1,1],"color":c}]})).unwrap()
        };
        assert_eq!(e.add(add("#FF0000")).unwrap()["instanceIds"], json!([1]));
        e.undo().unwrap();
        assert!(e.add(add("Unknown")).is_err());
        assert_eq!(e.add(add("#FF0000")).unwrap()["instanceIds"], json!([2]));
        for _ in 0..HISTORY + 1 {
            e.create(Create::default()).unwrap();
        }
        for _ in 0..HISTORY {
            e.undo().unwrap();
        }
        assert!(e.undo().is_err());
    }

    #[test]
    fn duplicate_or_unsafe_imported_ids_do_not_replace_the_model() {
        let mut e = Editor::new(
            Create {
                template: Some(Template::Sapling),
                ..Create::default()
            }
            .model()
            .unwrap(),
        )
        .unwrap();
        let original = e.glb().unwrap();
        for bad in [0, 1, MAX_ID + 1] {
            let mut input = json!(e.model.resolved());
            input["parts"][1]["instanceId"] = json!(bad);
            assert!(e
                .create(from_value(json!({"blueprint":input})).unwrap())
                .is_err());
            assert_eq!(e.revision, 0);
            assert_eq!(e.glb().unwrap(), original);
        }
    }
}
