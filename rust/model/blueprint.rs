//! Version 1 accepts either editable groups or a resolved list of placements.
//! Both paths produce the same layer-ordered parts for GLB and the viewer.

use super::builder::Builder;
use frustum_brick::id::{hair_color_index, BrickId, Parameters, HAIR_COLORS, HANDLE_COLORS};
use frustum_brick::{Brick, Figure, Height, Pose, Shape, HAIR_STYLES, POSES};
use serde::{
    de::{value::MapAccessDeserializer, MapAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use std::collections::HashMap;

/// Raw v1 material codes. Palette entries supply the independent RGB666 paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Finish {
    pub roughness: u8,
    pub ior_code: u8,
    pub metalness: u8,
    pub transmission: u8,
    pub opacity: u8,
    pub emission: u8,
}

impl From<Parameters> for Finish {
    fn from(p: Parameters) -> Self {
        Self {
            roughness: p.roughness,
            ior_code: p.ior_code,
            metalness: p.metalness,
            transmission: p.transmission,
            opacity: p.opacity,
            emission: p.emission,
        }
    }
}

impl Default for Finish {
    fn default() -> Self {
        Parameters::new(1, 1, 0).into()
    }
}

impl Finish {
    pub(crate) fn parameters(self) -> Parameters {
        Parameters {
            roughness: self.roughness,
            ior_code: self.ior_code,
            metalness: self.metalness,
            transmission: self.transmission,
            opacity: self.opacity,
            emission: self.emission,
            ..Parameters::new(1, 1, 0)
        }
    }

    pub fn material_bits(self) -> u32 {
        self.parameters().material_bits()
    }
}

pub fn material<'de, D: Deserializer<'de>>(d: D) -> Result<Finish, D::Error> {
    let finish: Finish = object(d)?;
    BrickId::encode(finish.parameters()).map_err(serde::de::Error::custom)?;
    Ok(finish)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub brick: Brick,
    // Minimum corner. X and Z count cells, Y counts Quad layers.
    pub pos: [i32; 3],
    pub color: usize,
    pub finish: Finish,
    pub instance_id: Option<u64>,
}

impl Part {
    pub fn id(&self, palette: &[(String, u32)]) -> BrickId {
        let b = self.brick;
        BrickId::encode(Parameters {
            studs_x: b.studs_x,
            studs_z: b.studs_z,
            color: palette[self.color].1,
            shape_type: b.shape as u8,
            height: b.height,
            direction: b.direction,
            door_design: b.door_design,
            handle_color: b.handle_color,
            figure: b.figure,
            ..self.finish.parameters()
        })
        .expect("validated brick, finish and 24-bit palette colour")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub name: String,
    pub seed: u32,
    pub season: Option<String>,
    pub palette: Vec<(String, u32)>,
    pub parts: Vec<Part>,
}

// Optional keys may be omitted. An explicit JSON null is a type error.
pub(crate) fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Blueprint {
    version: u8,
    name: String,
    #[serde(default, deserialize_with = "present")]
    seed: Option<u32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    season: Option<String>,
    #[serde(default)]
    palette: Vec<Paint>,
    #[serde(default, deserialize_with = "present", skip_serializing)]
    groups: Option<Vec<Group>>,
    #[serde(default, deserialize_with = "present")]
    parts: Option<Vec<Placement>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Paint {
    name: String,
    rgb: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    autumn: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    spring: Option<String>,
}

fn parse_rgb(text: &str) -> Result<u32, String> {
    let digits = text
        .strip_prefix('#')
        .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| format!("expected #RRGGBB, got {text:?}"))?;
    Ok(u32::from_str_radix(digits, 16).unwrap())
}

// Require named fields for materials and figures. Serde structs also accept
// positional arrays, which could silently patch the wrong joint or finish.
pub(crate) fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    struct Object<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object")
        }
        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object(std::marker::PhantomData))
}

pub fn optional_figure<'de, D: Deserializer<'de>>(d: D) -> Result<Option<FigureSpec>, D::Error> {
    object(d).map(Some)
}

/// Per-placement colours, hairstyle and joint angles. The ID also records hair and sitting.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FigureSpec {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub hair_style: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub hair_color: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub head_color: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub arm_color: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub hand_color: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub leg_color: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pose: Option<PoseSpec>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PoseSpec {
    Named(String),
    Angles(#[serde(deserialize_with = "object")] Angles),
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Angles {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub head: Option<i16>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub left_arm: Option<i16>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub right_arm: Option<i16>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub left_leg: Option<i16>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub right_leg: Option<i16>,
}

impl FigureSpec {
    /// Apply only the supplied fields. A named pose replaces all five angles.
    pub fn apply(self, mut current: Figure) -> Result<Figure, String> {
        if let Some(name) = self.hair_style {
            current.hair_style = HAIR_STYLES.iter().position(|&s| s == name).ok_or_else(|| {
                format!(
                    "unknown hair style {name:?}, choose from {}",
                    HAIR_STYLES.join(", ")
                )
            })? as u8;
        }
        if let Some(text) = self.hair_color {
            current.hair_color = hair_color_index(parse_rgb(&text)?);
        }
        if let Some(text) = self.head_color {
            current.head_color = parse_rgb(&text)?;
        }
        if let Some(text) = self.arm_color {
            current.arm_color = if text == "torso" {
                None
            } else {
                Some(parse_rgb(&text)?)
            };
        }
        if let Some(text) = self.hand_color {
            current.hand_color = parse_rgb(&text)?;
        }
        if let Some(text) = self.leg_color {
            current.leg_color = parse_rgb(&text)?;
        }
        if let Some(pose) = self.pose {
            let p = current.pose;
            current.pose = match pose {
                PoseSpec::Named(name) => Pose::named(&name).ok_or_else(|| {
                    format!("unknown pose {name:?}, choose from {}", POSES.join(", "))
                })?,
                PoseSpec::Angles(a) => Pose {
                    head: a.head.unwrap_or(p.head),
                    left_arm: a.left_arm.unwrap_or(p.left_arm),
                    right_arm: a.right_arm.unwrap_or(p.right_arm),
                    left_leg: a.left_leg.unwrap_or(p.left_leg),
                    right_leg: a.right_leg.unwrap_or(p.right_leg),
                },
            };
        }
        current.validate().map_err(|e| e.to_string())?;
        Ok(current)
    }
}

impl From<Figure> for FigureSpec {
    fn from(figure: Figure) -> Self {
        let color = |rgb: u32| format!("#{rgb:06X}");
        let p = figure.pose;
        let pose = match POSES.iter().find(|name| Pose::named(name) == Some(p)) {
            Some(name) => PoseSpec::Named((*name).into()),
            None => PoseSpec::Angles(Angles {
                head: Some(p.head),
                left_arm: Some(p.left_arm),
                right_arm: Some(p.right_arm),
                left_leg: Some(p.left_leg),
                right_leg: Some(p.right_leg),
            }),
        };
        Self {
            hair_style: Some(HAIR_STYLES[figure.hair_style as usize].into()),
            hair_color: Some(color(HAIR_COLORS[figure.hair_color as usize])),
            head_color: Some(color(figure.head_color)),
            arm_color: Some(
                figure
                    .arm_color
                    .map(color)
                    .unwrap_or_else(|| "torso".into()),
            ),
            hand_color: Some(color(figure.hand_color)),
            leg_color: Some(color(figure.leg_color)),
            pose: Some(pose),
        }
    }
}

// Editor input, GLB materials and IDs share one canonical RGB666 colour.
pub(crate) fn paint_rgb(text: &str) -> Result<u32, String> {
    let rgb = parse_rgb(text)?;
    Ok(BrickId::encode(Parameters::new(1, 1, rgb))
        .unwrap()
        .decode()
        .color)
}

impl Paint {
    fn resolve(&self, season: Option<&str>) -> Result<u32, String> {
        let parse = |text: &str| paint_rgb(text).map_err(|e| format!("{}: {e}", self.name));
        let base = parse(&self.rgb)?;
        let autumn = self.autumn.as_deref().map(parse).transpose()?;
        let spring = self.spring.as_deref().map(parse).transpose()?;
        Ok(match season {
            Some("autumn") => autumn.unwrap_or(base),
            Some("spring") => spring.unwrap_or(base),
            _ => base,
        })
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Placement {
    brick_id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    instance_id: Option<u64>,
    at: [i32; 3],
    #[serde(
        default,
        deserialize_with = "optional_figure",
        skip_serializing_if = "Option::is_none"
    )]
    figure: Option<FigureSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    parts: Vec<Instruction>,
}

#[derive(Deserialize)]
#[serde(tag = "shape", rename_all = "camelCase", deny_unknown_fields)]
enum Instruction {
    Brick(Piece),
    Slope(Piece),
    InnerCorner(Piece),
    Tile(Piece),
    ConvexCorner(Piece),
    InvertedSlope(Piece),
    ConvexInvertedSlope(Piece),
    InvertedInnerCorner(Piece),
    RidgeTile(Piece),
    RoundBrick(Piece),
    ArchBrick(Piece),
    Door(Piece),
    Minifigure(Piece),
    Crown {
        at: [i16; 3],
        radius: u8,
        colors: [String; 6],
        #[serde(default, deserialize_with = "material")]
        material: Finish,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    at: [i16; 3],
    #[serde(default, deserialize_with = "present")]
    size: Option<[u8; 2]>,
    #[serde(default, deserialize_with = "optional_figure")]
    figure: Option<FigureSpec>,
    #[serde(default, rename = "doorDesign", deserialize_with = "present")]
    door_design: Option<u8>,
    #[serde(default, rename = "handleColor", deserialize_with = "present")]
    handle_color: Option<u8>,
    #[serde(default, with = "BodyHeight")]
    height: Height,
    #[serde(default)]
    direction: u8,
    color: Color,
    #[serde(default, deserialize_with = "material")]
    material: Finish,
}

#[derive(Deserialize)]
#[serde(remote = "Height", rename_all = "lowercase")]
enum BodyHeight {
    Full,
    Quad,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Color {
    Fixed(String),
    Choose(Vec<String>),
}

impl Instruction {
    fn expand(self, builder: &mut Builder, names: &HashMap<String, usize>) -> Result<(), String> {
        let index = |name: &str| {
            names
                .get(name)
                .copied()
                .ok_or_else(|| format!("unknown colour {name:?}"))
        };
        let (shape, p) = match self {
            Self::Brick(p) => (Shape::Brick, p),
            Self::Slope(p) => (Shape::Slope, p),
            Self::InnerCorner(p) => (Shape::InnerCorner, p),
            Self::Tile(p) => (Shape::Tile, p),
            Self::ConvexCorner(p) => (Shape::ConvexCorner, p),
            Self::InvertedSlope(p) => (Shape::InvertedSlope, p),
            Self::ConvexInvertedSlope(p) => (Shape::ConvexInvertedSlope, p),
            Self::InvertedInnerCorner(p) => (Shape::InvertedInnerCorner, p),
            Self::RidgeTile(p) => (Shape::RidgeTile, p),
            Self::RoundBrick(p) => (Shape::RoundBrick, p),
            Self::ArchBrick(p) => (Shape::ArchBrick, p),
            Self::Door(p) => (Shape::Door, p),
            Self::Minifigure(p) => (Shape::Minifigure, p),
            Self::Crown {
                at,
                radius,
                colors,
                material,
            } => {
                // Three rows above a 5 × 5 underside, at most 31 studs across.
                if !(3..=15).contains(&radius) {
                    return Err("crown radius must be 3–15".into());
                }
                let mut shades = [0; 6];
                for (shade, name) in shades.iter_mut().zip(colors) {
                    *shade = index(&name)?;
                }
                builder.crown(at.map(i32::from), radius.into(), shades, material);
                return Ok(());
            }
        };
        if p.direction > 3 {
            return Err("direction must be 0–3 quarter-turns".into());
        }
        if let Some(design) = p.door_design {
            if shape != Shape::Door || design as usize >= frustum_brick::DOOR_DESIGNS.len() {
                return Err("doorDesign must select an available design on a door".into());
            }
        }
        if let Some(color) = p.handle_color {
            if shape != Shape::Door || color as usize >= HANDLE_COLORS.len() {
                return Err("handleColor must select a door handle colour from 0 to 31".into());
            }
        }
        let size = if matches!(shape, Shape::Minifigure | Shape::Door) {
            let (kind, width) = if shape == Shape::Door {
                ("door", 4)
            } else {
                ("minifigure", 2)
            };
            let footprint = if p.direction % 2 == 0 {
                [width, 1]
            } else {
                [1, width]
            };
            if p.height != Height::Full || p.size.is_some_and(|s| s != footprint) {
                return Err(format!(
                    "a {kind} needs Full height and size {footprint:?} for this direction"
                ));
            }
            footprint
        } else {
            p.size.ok_or("missing size")?
        };
        if !size.iter().all(|n| (1..=32).contains(n)) {
            return Err("size must be 1–32 cells on each axis".into());
        }
        let color = match p.color {
            Color::Fixed(name) => index(&name)?,
            Color::Choose(choices) => {
                if choices.is_empty() {
                    return Err("empty colour choice".into());
                }
                // Validate every alternative, even if this seed won't use it.
                let shades = choices
                    .iter()
                    .map(|name| index(name))
                    .collect::<Result<Vec<_>, _>>()?;
                shades[builder.pick(shades.len() as u32)]
            }
        };
        let part = builder.put(
            p.at.map(i32::from),
            size,
            p.height,
            shape,
            p.direction,
            color,
        );
        part.finish = p.material;
        part.brick.door_design = p.door_design.unwrap_or_default();
        part.brick.handle_color = p.handle_color.unwrap_or_default();
        set_figure(&mut part.brick, p.figure)
    }
}

fn set_figure(brick: &mut Brick, spec: Option<FigureSpec>) -> Result<(), String> {
    if let Some(spec) = spec {
        if brick.shape != Shape::Minifigure {
            return Err("only a minifigure can have a figure object".into());
        }
        brick.figure = spec.apply(brick.figure)?;
    }
    Ok(())
}

/// Supplemental colours and joint angles may augment an ID. Hair and the
/// sitting bit are already encoded and must agree with any supplied settings.
pub(crate) fn brick_from_id(
    id: BrickId,
    figure: Option<FigureSpec>,
    previous: Option<Figure>,
) -> Result<Brick, String> {
    let mut brick = id.brick().map_err(|e| e.to_string())?;
    if let Some(mut f) = previous.filter(|_| brick.shape == Shape::Minifigure) {
        // Replacing a design leaves per-instance colours and joints intact,
        // except for the legs when the ID switches sitting state.
        let encoded = brick.figure;
        f.hair_style = encoded.hair_style;
        f.hair_color = encoded.hair_color;
        let sitting = |pose: Pose| pose.left_leg == 90 && pose.right_leg == 90;
        // A single lowered leg can clear the sitting bit. Keep the opposite
        // leg at its current angle if the edit already establishes the posture.
        let lowers_leg = matches!(
            figure.as_ref().and_then(|spec| spec.pose.as_ref()),
            Some(PoseSpec::Angles(a)) if [a.left_leg, a.right_leg].into_iter().flatten().any(|angle| angle != 90)
        );
        if sitting(f.pose) != sitting(encoded.pose) && !lowers_leg {
            f.pose.left_leg = encoded.pose.left_leg;
            f.pose.right_leg = encoded.pose.right_leg;
        }
        brick.figure = f;
    }
    if figure.is_some() {
        set_figure(&mut brick, figure)?;
        let updated = BrickId::encode(Parameters {
            figure: brick.figure,
            ..id.decode()
        })
        .map_err(|e| e.to_string())?;
        if updated != id {
            return Err(format!(
                "brickId {id} must match the hair and sitting state"
            ));
        }
    }
    Ok(brick)
}

// Build these indices once per batch. A palette name can itself be a hex
// string referring to a different RGB, so packed IDs always look up RGB first.
pub(crate) struct Palette<'a> {
    entries: &'a mut Vec<(String, u32)>,
    pub(crate) by_name: HashMap<String, usize>,
    by_rgb: HashMap<u32, usize>,
}

impl<'a> Palette<'a> {
    pub(crate) fn new(entries: &'a mut Vec<(String, u32)>) -> Result<Self, String> {
        let mut by_name = HashMap::with_capacity(entries.len());
        let mut by_rgb = HashMap::with_capacity(entries.len());
        for (i, (name, rgb)) in entries.iter().enumerate() {
            // All swatches rounding to one RGB666 share its first palette index.
            let index = *by_rgb.entry(*rgb).or_insert(i);
            if name.trim().is_empty() || by_name.insert(name.clone(), index).is_some() {
                return Err(format!("empty or repeated palette name {name:?}"));
            }
        }
        Ok(Self {
            entries,
            by_name,
            by_rgb,
        })
    }

    pub(crate) fn rgb(&mut self, rgb: u32, preferred: Option<&str>) -> usize {
        *self.by_rgb.entry(rgb).or_insert_with(|| {
            let name = preferred
                .map(str::to_owned)
                .unwrap_or_else(|| format!("#{rgb:06X}"));
            let mut candidate = name.clone();
            let mut suffix = 1;
            while self.by_name.contains_key(&candidate) {
                candidate = format!("{name}-{suffix}");
                suffix += 1;
            }
            let index = self.entries.len();
            self.by_name.insert(candidate.clone(), index);
            self.entries.push((candidate, rgb));
            index
        })
    }
}

impl Model {
    pub fn from_json(
        json: &str,
        seed: Option<u32>,
        season: Option<String>,
    ) -> Result<Self, String> {
        let spec: Blueprint = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if spec.version != 1 {
            return Err(format!("unsupported blueprint version {}", spec.version));
        }
        if spec.name.trim().is_empty() {
            return Err("provide a model name".into());
        }
        if spec.groups.is_some() && spec.palette.is_empty() {
            return Err("provide a non-empty palette for editable groups".into());
        }
        if spec.parts.is_some() && (seed.is_some() || season.is_some()) {
            return Err(
                "apply seed or season overrides to the original groups, not resolved parts".into(),
            );
        }
        let seed = seed.or(spec.seed).unwrap_or(42);
        for value in season.iter().chain(&spec.season) {
            if !matches!(value.as_str(), "summer" | "autumn" | "spring") {
                return Err("choose summer, autumn or spring for season".into());
            }
        }
        let season = season.or(spec.season);
        let mut palette = Vec::with_capacity(spec.palette.len());
        for paint in spec.palette {
            let rgb = paint.resolve(season.as_deref())?;
            palette.push((paint.name, rgb));
        }
        let mut paints = Palette::new(&mut palette)?;
        let mut builder = Builder::new(seed);
        match (spec.groups, spec.parts) {
            (Some(groups), None) => {
                for group in groups {
                    if group.name.trim().is_empty() || group.parts.is_empty() {
                        return Err("each group needs a name and at least one part".into());
                    }
                    for (i, instruction) in group.parts.into_iter().enumerate() {
                        instruction
                            .expand(&mut builder, &paints.by_name)
                            .map_err(|e| format!("{} part {}: {e}", group.name, i + 1))?;
                    }
                }
            }
            (None, Some(parts)) => {
                let mut ids = std::collections::HashSet::new();
                for (i, p) in parts.into_iter().enumerate() {
                    if let Some(id) = p.instance_id {
                        if !(1..=9_007_199_254_740_991).contains(&id) || !ids.insert(id) {
                            return Err(format!("part {}: invalid or repeated instanceId", i + 1));
                        }
                    }
                    let id = p
                        .brick_id
                        .parse::<BrickId>()
                        .map_err(|e| format!("part {}: {e}", i + 1))?;
                    let brick = brick_from_id(id, p.figure, None)
                        .map_err(|e| format!("part {}: {e}", i + 1))?;
                    let parameters = id.decode();
                    // The ID supplies the colour even if an import omits swatches.
                    let color = paints.rgb(parameters.color, None);
                    let part = Part {
                        brick,
                        instance_id: p.instance_id,
                        pos: p.at,
                        color,
                        finish: parameters.into(),
                    };
                    if !p.at.iter().all(|v| (-32800..=32800).contains(v)) {
                        return Err(format!("part {}: placement outside grid", i + 1));
                    }
                    builder.parts.push(part);
                }
            }
            _ => return Err("provide exactly one of groups or parts".into()),
        }
        if builder.parts.is_empty() {
            return Err("the model has no parts".into());
        }
        // Keep file order for pieces starting on the same layer.
        builder.parts.sort_by_key(|p| p.pos[1]);
        Ok(Self {
            name: spec.name,
            seed,
            season,
            palette,
            parts: builder.parts,
        })
    }

    pub fn title(&self) -> String {
        let mut title = self.name.clone();
        if let Some(season) = &self.season {
            title = format!("{season} {title}");
            title[..1].make_ascii_uppercase();
        }
        title
    }

    pub fn resolved_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.resolved())
    }

    pub fn resolved(&self) -> impl Serialize {
        Blueprint {
            version: 1,
            name: self.name.clone(),
            seed: Some(self.seed),
            season: self.season.clone(),
            palette: self
                .palette
                .iter()
                .map(|(name, rgb)| Paint {
                    name: name.clone(),
                    rgb: format!("#{rgb:06x}"),
                    autumn: None,
                    spring: None,
                })
                .collect(),
            groups: None,
            parts: Some(
                self.parts
                    .iter()
                    .map(|part| Placement {
                        brick_id: part.id(&self.palette).to_string(),
                        instance_id: part.instance_id,
                        at: part.pos,
                        figure: (part.brick.shape == Shape::Minifigure)
                            .then(|| part.brick.figure.into()),
                    })
                    .collect(),
            ),
        }
    }
}
