//! Convert a recipe to ordinary parts and named selections. Only the complete
//! draft is checked and committed, even for a multi-component building.
use super::{groups::check_name, in_grid, Editor, Finish, Part, MAX_PARTS};
use frustum_brick::{
    architecture as build,
    architecture::Piece,
    id::{BrickId, Parameters},
    Height, Shape,
};
use frustum_content::{merge_chunk_bricks, Placement};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Symmetry {
    /// Vertical axis through the grid intersection [x,z].
    #[schemars(inner(range(min = -32800, max = 32800)))]
    center: [i32; 2],
    /// Total number of placements including the original. Use 2 or 4.
    #[schemars(extend("enum" = [2, 4]))]
    copies: u8,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Style {
    /// New group name. Omit for a unique name based on the generator.
    name: Option<String>,
    /// Palette name or #RRGGBB. Defaults to warm white #FFF7E4.
    color: Option<String>,
    #[serde(default, deserialize_with = "super::optional_material")]
    #[schemars(with = "super::Material")]
    material: Option<super::Material>,
    /// Optional second colour for trim. Defaults to the main colour.
    accent_color: Option<String>,
    /// Material overrides for trim. Omitted codes inherit the main material.
    #[serde(default, deserialize_with = "super::optional_material")]
    #[schemars(with = "super::Material")]
    accent_material: Option<super::Material>,
    /// Clockwise quarter turns about the component before placing it.
    #[schemars(range(min = 0, max = 3))]
    direction: Option<u8>,
    /// Repeat this component by turning its placement about a shared axis.
    symmetry: Option<Symmetry>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Profile {
    Onion,
    Hemisphere,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Smoothness {
    Standard,
    High,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Dome {
    /// Base centre [x, layer, z] at a stud grid intersection.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    center: [i32; 3],
    /// Maximum radius in studs.
    #[schemars(range(min = 3, max = 16))]
    radius: u8,
    /// Height in Quad layers, excluding studs.
    #[schemars(range(min = 8, max = 96))]
    height: u16,
    /// Defaults to hemisphere.
    profile: Option<Profile>,
    /// Defaults to high.
    smoothness: Option<Smoothness>,
    /// Leave space inside the shell. Defaults to true.
    hollow: Option<bool>,
    #[serde(flatten)]
    style: Style,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tower {
    /// Base centre [x, layer, z] at a grid intersection.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    center: [i32; 3],
    /// Outside radius in studs.
    #[schemars(range(min = 2, max = 16))]
    radius: u8,
    /// Quad layers.
    #[schemars(range(min = 2, max = 256))]
    height: u16,
    /// Leave space inside the tower. Defaults to true.
    hollow: Option<bool>,
    #[serde(flatten)]
    style: Style,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Wall {
    /// Minimum world corner [x, layer, z] after rotation.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    /// Length along local X in studs.
    #[schemars(range(min = 1, max = 256))]
    width: u16,
    /// Quad layers.
    #[schemars(range(min = 1, max = 256))]
    height: u16,
    /// Thickness in studs. Defaults to 1.
    #[schemars(range(min = 1, max = 32))]
    depth: Option<u8>,
    /// Nominal brick length along the wall. Defaults to 8.
    #[schemars(range(min = 2, max = 32))]
    brick_length: Option<u8>,
    #[serde(flatten)]
    style: Style,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Arch {
    /// Minimum world corner [x, layer, z] after rotation.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    /// Clear width between piers along local X in studs.
    #[schemars(range(min = 1, max = 30))]
    span: u8,
    /// Clear Quad layers below the arch brick. Defaults to 20.
    #[schemars(range(min = 1, max = 256))]
    clearance: Option<u16>,
    /// Passage depth in studs. Defaults to 2.
    #[schemars(range(min = 1, max = 32))]
    depth: Option<u8>,
    /// Width of each pier in studs. Defaults to 2.
    #[schemars(range(min = 1, max = 32))]
    pier_width: Option<u8>,
    #[serde(flatten)]
    style: Style,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stairs {
    /// Minimum world corner [x, layer, z] after rotation. Ascend toward local -Z.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    /// Width across the staircase in studs.
    #[schemars(range(min = 1, max = 32))]
    width: u8,
    /// Number of exposed treads.
    #[schemars(range(min = 1, max = 32))]
    steps: u8,
    /// Rise per step in Quad layers. Defaults to 2.
    #[schemars(range(min = 1, max = 8))]
    rise: Option<u8>,
    /// Depth of each tread in studs. Defaults to 2.
    #[schemars(range(min = 1, max = 16))]
    tread: Option<u8>,
    #[serde(flatten)]
    style: Style,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Component {
    Arch(Arch),
    Dome(Dome),
    Stairs(Stairs),
    Tower(Tower),
    Wall(Wall),
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Assembly {
    /// Components to add together, each with a kind and its generator arguments.
    #[schemars(length(min = 1, max = 128))]
    components: Vec<Component>,
    /// Reject a result with more than one stud-connected component. Defaults to false.
    #[serde(default)]
    require_connected: bool,
}

impl From<Component> for Assembly {
    fn from(piece: Component) -> Self {
        Self {
            components: vec![piece],
            require_connected: false,
        }
    }
}

struct Generated {
    kind: &'static str,
    style: Style,
    finishes: [Finish; 2],
    pieces: Vec<Piece>,
}

// Pack the main body and trim independently, even when they share paint.
// Each pass has one finish. Leave translucent joints and shaped parts intact.
fn merge_courses(pieces: &mut Vec<Piece>, accent: bool, finish: Finish) {
    if finish.opacity != 7 || finish.transmission != 0 {
        return;
    }
    let eligible =
        |p: &Piece| p.accent == accent && matches!(p.brick.shape, Shape::Brick | Shape::Tile);
    let mut parts = Vec::new();
    for p in pieces.iter().filter(|p| eligible(p)) {
        let b = p.brick;
        let id = BrickId::encode(Parameters {
            studs_x: b.studs_x,
            studs_z: b.studs_z,
            height: b.height,
            direction: b.direction,
            shape_type: b.shape as u8,
            ..finish.parameters()
        })
        .expect("generated brick with validated finish");
        parts.push(Placement {
            key: String::new(),
            at: p.at,
            brick_id: id.raw(),
            swing: 0,
        });
    }
    // Both generators are centered on zero with radius at most 16. Place
    // the whole component inside one 64×64 chunk before turning or copying.
    merge_chunk_bricks(&mut parts, [-32; 2], |_| false);
    // Surviving corners are unique and stay in their original order.
    let mut kept = parts.into_iter().peekable();
    pieces.retain_mut(|p| {
        if !eligible(p) {
            return true;
        }
        let Some(part) = kept.next_if(|q| q.at == p.at) else {
            return false;
        };
        let id = BrickId::try_from(part.brick_id).unwrap().decode();
        p.brick.studs_x = id.studs_x;
        p.brick.studs_z = id.studs_z;
        true
    });
    debug_assert!(kept.next().is_none());
}

impl Component {
    fn generate(self) -> Result<Generated, String> {
        let centered = matches!(self, Self::Tower(_) | Self::Dome(_));
        let (kind, style, at, mut pieces) = match self {
            Self::Dome(d) => {
                let profile = match d.profile.unwrap_or(Profile::Hemisphere) {
                    Profile::Onion => build::Profile::Onion,
                    Profile::Hemisphere => build::Profile::Hemisphere,
                };
                let quality = match d.smoothness.unwrap_or(Smoothness::High) {
                    Smoothness::High => build::Smoothness::High,
                    Smoothness::Standard => build::Smoothness::Standard,
                };
                (
                    "dome",
                    d.style,
                    d.center,
                    build::dome(
                        d.radius,
                        d.height,
                        profile,
                        quality,
                        d.hollow.unwrap_or(true),
                    )?,
                )
            }
            Self::Tower(t) => (
                "tower",
                t.style,
                t.center,
                build::tower(t.radius, t.height, t.hollow.unwrap_or(true))?,
            ),
            Self::Wall(w) => (
                "wall",
                w.style,
                w.at,
                build::wall(
                    w.width,
                    w.height,
                    w.depth.unwrap_or(1),
                    w.brick_length.unwrap_or(8),
                )?,
            ),
            Self::Arch(a) => (
                "arch",
                a.style,
                a.at,
                build::arch(
                    a.span,
                    a.clearance.unwrap_or(20),
                    a.depth.unwrap_or(2),
                    a.pier_width.unwrap_or(2),
                )?,
            ),
            Self::Stairs(s) => (
                "stairs",
                s.style,
                s.at,
                build::stairs(s.width, s.steps, s.rise.unwrap_or(2), s.tread.unwrap_or(2))?,
            ),
        };
        let direction = style.direction.unwrap_or(0);
        if direction > 3 || !in_grid(at) {
            return Err("Use direction 0–3 and a placement within the blueprint grid".into());
        }
        let finish = style
            .material
            .unwrap_or_default()
            .apply(Default::default())?;
        let accent_finish = style.accent_material.unwrap_or_default().apply(finish)?;
        if centered {
            merge_courses(&mut pieces, false, finish);
            merge_courses(&mut pieces, true, accent_finish);
        }
        // Keep the centre of round components fixed. Rectangular structures
        // use the same post-turn minimum corner convention as add_bricks.
        let mut offset = at;
        for piece in &mut pieces {
            *piece = piece.turned(direction);
        }
        if !centered {
            for axis in [0, 2] {
                offset[axis] -= pieces.iter().map(|p| p.at[axis]).min().unwrap_or(0);
            }
        }
        for piece in &mut pieces {
            *piece = piece.translated(offset);
        }
        if let Some(Symmetry {
            center: [x, z],
            copies,
        }) = style.symmetry
        {
            if !matches!(copies, 2 | 4) || !in_grid([x, 0, z]) {
                return Err("Use 2 or 4 symmetry copies and a centre within the grid".into());
            }
            let n = pieces.len();
            if n * usize::from(copies) > MAX_PARTS {
                return Err(format!("Limit is {MAX_PARTS} bricks"));
            }
            for i in 1..copies {
                for j in 0..n {
                    pieces.push(
                        pieces[j]
                            .translated([-x, 0, -z])
                            .turned(i * (4 / copies))
                            .translated([x, 0, z]),
                    );
                }
            }
        }
        Ok(Generated {
            kind,
            style,
            finishes: [finish, accent_finish],
            pieces,
        })
    }
}

impl Editor {
    pub fn generate(&mut self, recipe: impl Into<Assembly>) -> Result<Value, String> {
        let Assembly {
            components,
            require_connected,
        } = recipe.into();
        if !(1..=128).contains(&components.len()) {
            return Err("Supply 1–128 architectural components".into());
        }
        let mut draft = self.model.clone();
        let mut groups = self.groups.clone();
        let mut summaries = Vec::new();
        let mut ids = Vec::new();
        let mut palette = super::Palette::new(&mut draft.palette)?;
        for (i, entry) in components.into_iter().enumerate() {
            let Generated {
                kind,
                style,
                finishes: [finish, accent_finish],
                pieces,
            } = entry
                .generate()
                .map_err(|why| format!("Component {} — {why}", i + 1))?;
            if pieces.is_empty() || draft.parts.len() + pieces.len() > MAX_PARTS {
                return Err(format!("Empty component or more than {MAX_PARTS} bricks"));
            }
            let name = match style.name {
                Some(name) => name,
                None => {
                    let mut name = kind.to_owned();
                    let mut n = 2;
                    while groups.contains_key(&name) {
                        name = format!("{kind}-{n}");
                        n += 1;
                    }
                    name
                }
            };
            check_name(&name)?;
            if groups.contains_key(&name) {
                return Err(format!("Group {name:?} already exists"));
            }
            let main = palette.color(style.color.as_deref().unwrap_or("#FFF7E4"))?;
            let accent = match style.accent_color {
                Some(c) => palette.color(&c)?,
                None => main,
            };
            let first = ids.len();
            let mut min = [i32::MAX; 3];
            let mut end = [i32::MIN; 3];
            for piece in pieces {
                let id = self.next_id + ids.len() as u64;
                let [w, d] = piece.footprint();
                let h = if piece.brick.height == Height::Full {
                    4
                } else {
                    1
                };
                for (i, len) in [w, h, d].into_iter().enumerate() {
                    min[i] = min[i].min(piece.at[i]);
                    end[i] = end[i].max(piece.at[i] + len);
                }
                draft.parts.push(Part {
                    finish: if piece.accent { accent_finish } else { finish },
                    brick: piece.brick,
                    pos: piece.at,
                    color: if piece.accent { accent } else { main },
                    instance_id: Some(id),
                });
                ids.push(id);
            }
            groups.insert(name.clone(), ids[first..].to_vec());
            summaries.push(json!({"kind":kind,"group":name,"at":min,"endExclusive":end,
                 "firstInstanceId":ids[first],"brickCount":ids.len()-first}));
        }
        let checks = if require_connected {
            super::Checks::Connected
        } else {
            super::Checks::NoOverlap
        };
        let mut result = self.commit_checked(draft, groups, checks)?;
        if summaries.len() == 1 {
            result["group"] = summaries[0]["group"].clone();
        }
        result["addedCount"] = json!(ids.len());
        result["instanceIds"] = json!(ids);
        result["components"] = json!(summaries);
        Ok(result)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Suggest {
    /// Target angle from horizontal along the local Z axis.
    #[schemars(range(min = 0, max = 90))]
    angle_degrees: f64,
    /// Local X width in studs. Defaults to 1.
    #[schemars(range(min = 1, max = 32))]
    width: Option<u8>,
    /// Longest local Z footprint, including any flat stud row. Defaults to 32.
    #[schemars(range(min = 1, max = 32))]
    max_length: Option<u8>,
    /// Defaults to Full.
    height: Option<super::Body>,
    /// Compare inverted slopes instead of standard slopes.
    #[serde(default)]
    inverted: bool,
    /// Maximum results. Defaults to 3.
    #[schemars(range(min = 1, max = 32))]
    limit: Option<u8>,
}

pub fn suggest(args: Suggest) -> Result<Value, String> {
    use frustum_brick::{Brick, Shape};
    let width = args.width.unwrap_or(1);
    let len = args.max_length.unwrap_or(32);
    let limit = args.limit.unwrap_or(3);
    if !(0.0..=90.0).contains(&args.angle_degrees)
        || [width, len, limit].iter().any(|v| !(1..=32).contains(v))
    {
        return Err(
            "Use an angle from 0 to 90 degrees, and dimensions and limit from 1 to 32".into(),
        );
    }
    let shape = if args.inverted {
        Shape::InvertedSlope
    } else {
        Shape::Slope
    };
    let height = args.height.map(Height::from).unwrap_or_default();
    let mut ranked = Vec::new();
    for length in 1..=len {
        // Frustum's actual profile includes clearance, toe and pocket constraints.
        let brick = Brick {
            shape,
            height,
            ..Brick::new(width, length)
        };
        let mesh = brick.mesh().map_err(|e| e.to_string())?;
        let angle = mesh
            .slope
            .ok_or("Expected a slope profile")?
            .z
            .angle_degrees();
        let error = (angle - args.angle_degrees).abs();
        ranked.push((
            error,
            json!({
                "shape":super::shape_name(shape), "size":[width,length],
                "height":if height==Height::Full {"full"} else {"quad"},
                "angleDegrees":angle,"differenceDegrees":error,
                "studCount":mesh.stud_count,"pocketCount":mesh.pocket_count
            }),
        ));
    }
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let choices: Vec<_> = ranked
        .into_iter()
        .take(usize::from(limit))
        .map(|(_, v)| v)
        .collect();
    Ok(json!({"suggestions":choices}))
}

#[test]
fn joined_courses_preserve_every_piece_and_its_trim_role() {
    use std::collections::BTreeMap;

    let tower = build::tower(4, 8, true).unwrap();
    let dome = build::dome(10, 38, build::Profile::Onion, build::Smoothness::High, true).unwrap();
    for original in [tower, dome] {
        let mut packed = original.clone();
        for accent in [false, true] {
            merge_courses(&mut packed, accent, Finish::default());
        }
        assert!(packed.len() < original.len());
        let cells = |p: &Piece| {
            let [x, y, z] = p.at;
            let [w, d] = p.footprint();
            (x..x + w).flat_map(move |u| (z..z + d).map(move |v| [u, y, v]))
        };
        let mut owners = BTreeMap::new();
        for p in &packed {
            for cell in cells(p) {
                assert!(owners.insert(cell, p).is_none());
            }
        }
        for p in original {
            let owner = owners[&p.at];
            // Each source piece must fit wholly in one output brick.
            if *owner != p {
                assert_eq!(p.brick.shape, Shape::Brick);
                assert_eq!(owner.brick.shape, Shape::Brick);
                assert!(owner.footprint().into_iter().all(|n| n <= 8));
                assert_eq!(owner.brick.height, p.brick.height);
                assert_eq!(owner.accent, p.accent);
            }
            for cell in cells(&p) {
                assert_eq!(owners.remove(&cell), Some(owner));
            }
        }
        assert!(owners.is_empty());
    }
}
