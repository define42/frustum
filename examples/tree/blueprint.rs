//! Version 1 accepts either editable groups or a resolved list of placements.
//! Both paths produce the same layer-ordered parts for GLB and the viewer.

use super::builder::Builder;
use frustum_brick::id::{BrickId, Parameters};
use frustum_brick::{Brick, Height, Shape};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub brick: Brick,
    // Minimum corner. X and Z count cells, Y counts Quad layers.
    pub pos: [i32; 3],
    pub color: usize,
    pub instance_id: Option<u64>,
}

impl Part {
    pub fn id(&self, palette: &[(String, u32)]) -> BrickId {
        let b = self.brick;
        BrickId::encode(Parameters {
            shape_type: b.shape as u8,
            height: b.height,
            direction: b.direction,
            roughness: 11, // 0.4, as in the GLB
            ..Parameters::new(b.studs_x, b.studs_z, palette[self.color].1)
        })
        .expect("validated standard brick and 24-bit palette colour")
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
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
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

impl Paint {
    fn resolve(&self, season: Option<&str>) -> Result<u32, String> {
        let parse = |text: &str| {
            let digits = text
                .strip_prefix('#')
                .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(|| format!("{}: expected #RRGGBB, got {text:?}", self.name))?;
            let rgb = u32::from_str_radix(digits, 16).unwrap();
            // The GLB and the IDs must use the same canonical RGB666 colour.
            Ok::<_, String>(
                BrickId::encode(Parameters::new(1, 1, rgb))
                    .unwrap()
                    .decode()
                    .color,
            )
        };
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
    Crown {
        at: [i16; 3],
        radius: u8,
        colors: [String; 6],
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    at: [i16; 3],
    size: [u8; 2],
    #[serde(default, with = "BodyHeight")]
    height: Height,
    #[serde(default)]
    direction: u8,
    color: Color,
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
    fn expand(self, builder: &mut Builder, names: &HashMap<&str, usize>) -> Result<(), String> {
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
            Self::Crown { at, radius, colors } => {
                // Three rows above a 5 × 5 underside, at most 31 studs across.
                if !(3..=15).contains(&radius) {
                    return Err("crown radius must be 3–15".into());
                }
                let mut shades = [0; 6];
                for (shade, name) in shades.iter_mut().zip(colors) {
                    *shade = index(&name)?;
                }
                builder.crown(at.map(i32::from), radius.into(), shades);
                return Ok(());
            }
        };
        if !p.size.iter().all(|n| (1..=32).contains(n)) {
            return Err("size must be 1–32 cells on each axis".into());
        }
        if p.direction > 3 {
            return Err("direction must be 0–3 quarter-turns".into());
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
        builder.put(
            p.at.map(i32::from),
            p.size,
            p.height,
            shape,
            p.direction,
            color,
        );
        Ok(())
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
        if spec.name.trim().is_empty() || spec.palette.is_empty() {
            return Err("provide a model name and a non-empty palette".into());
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
        let mut names = HashMap::new();
        // Two swatches may round to the same RGB666. Use the same first
        // material for both so reloading IDs preserves the exact GLB.
        let mut by_rgb = HashMap::new();
        let mut palette = Vec::new();
        for paint in &spec.palette {
            let rgb = paint.resolve(season.as_deref())?;
            let index = *by_rgb.entry(rgb).or_insert(palette.len());
            if paint.name.trim().is_empty() || names.insert(paint.name.as_str(), index).is_some() {
                return Err(format!("empty or repeated palette name {:?}", paint.name));
            }
            palette.push((paint.name.clone(), rgb));
        }

        let mut builder = Builder::new(seed);
        match (spec.groups, spec.parts) {
            (Some(groups), None) => {
                for group in groups {
                    if group.name.trim().is_empty() || group.parts.is_empty() {
                        return Err("each group needs a name and at least one part".into());
                    }
                    for (i, instruction) in group.parts.into_iter().enumerate() {
                        instruction
                            .expand(&mut builder, &names)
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
                    let brick = id.brick().map_err(|e| format!("part {}: {e}", i + 1))?;
                    let color = *by_rgb
                        .get(&id.decode().color)
                        .ok_or_else(|| format!("part {}: missing colour for {id}", i + 1))?;
                    let part = Part {
                        brick,
                        instance_id: p.instance_id,
                        pos: p.at,
                        color,
                    };
                    if !p.at.iter().all(|v| (-32800..=32800).contains(v)) {
                        return Err(format!("part {}: placement outside grid", i + 1));
                    }
                    if part.id(&palette) != id {
                        return Err(format!(
                            "part {}: expected the demo's nonmetallic finish with roughness 0.4",
                            i + 1
                        ));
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
                    })
                    .collect(),
            ),
        }
    }
}
