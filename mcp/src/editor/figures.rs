//! Figure tools share the blueprint decoder with ordinary batch edits.
use super::{footprint, resize, Add, Body, Editor, Kind, NewBrick};
use crate::blueprint::{FigureSpec, PoseSpec};
use frustum_brick::{id::HAIR_COLORS, Brick, Figure, Height, Pose, Shape, HAIR_STYLES, POSES};
use schemars::{json_schema, JsonSchema, Schema, SchemaGenerator};
use serde::Deserialize;
use serde_json::{json, Value};
use std::borrow::Cow;

// The tree example does not depend on schemars. Keep its wire types and
// provide the tool schemas here so clients can discover joint limits.
impl JsonSchema for PoseSpec {
    fn schema_name() -> Cow<'static, str> {
        "Pose".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "oneOf":[
                {"type":"string", "enum":POSES},
                {"type":"object", "additionalProperties":false,
                 "description":"Joint angles in whole degrees. Positive limb angles swing forward. Omitted joints keep their current values.",
                 "properties":{
                    "head":{"type":"integer","minimum":-90,"maximum":90},
                    "leftArm":{"type":"integer","minimum":-90,"maximum":180},
                    "rightArm":{"type":"integer","minimum":-90,"maximum":180},
                    "leftLeg":{"type":"integer","minimum":-60,"maximum":90},
                    "rightLeg":{"type":"integer","minimum":-60,"maximum":90}
                 }}
            ]
        })
    }
}

impl JsonSchema for FigureSpec {
    fn schema_name() -> Cow<'static, str> {
        "Figure".into()
    }
    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let color = json!({"type":"string","pattern":"^#[0-9a-fA-F]{6}$"});
        json_schema!({
            "type":"object","additionalProperties":false,
            "properties":{
                "headColor":color,"handColor":color,"legColor":color,
                "hairStyle":{"type":"string","enum":HAIR_STYLES},
                "hairColor":{"type":"string","pattern":"^#[0-9a-fA-F]{6}$",
                    "description":"Nearest shade in the shape-42 hair palette. Use list_poses for the palette."},
                "armColor":{"type":"string","pattern":"^(torso|#[0-9a-fA-F]{6})$"},
                "pose":generator.subschema_for::<PoseSpec>()
            }
        })
    }
}

pub(crate) fn configure(brick: &mut Brick, figure: Option<FigureSpec>) -> Result<(), String> {
    if brick.shape == Shape::Door
        && (brick.studs_x, brick.studs_z, brick.height) != (4, 1, Height::Full)
    {
        return Err("A door needs Full height and a local 4×1 footprint. Omit size to infer it after rotation".into());
    }
    if brick.shape == Shape::Minifigure {
        if (brick.studs_x, brick.studs_z, brick.height) != (2, 1, Height::Full) {
            return Err("A minifigure needs Full height and a local 2×1 footprint. Omit size to infer it after rotation".into());
        }
        if let Some(spec) = figure {
            brick.figure = spec.apply(brick.figure)?;
        }
    } else if figure.is_some() {
        return Err("Only a minifigure accepts figure settings".into());
    } else {
        brick.figure = Figure::default();
    }
    Ok(())
}

pub(crate) fn make_brick(
    shape: Option<Kind>,
    size: Option<[u8; 2]>,
    height: Option<Body>,
    direction: Option<u8>,
    figure: Option<FigureSpec>,
) -> Result<Brick, String> {
    let mut brick = Brick {
        shape: shape.unwrap_or(Kind::Brick).into(),
        height: height.unwrap_or(Body::Full).into(),
        direction: direction.unwrap_or(0),
        ..Brick::new(2, 1)
    };
    if let Some(size) = size {
        resize(&mut brick, size);
    } else if brick.shape == Shape::Door {
        brick.studs_x = 4;
    } else if brick.shape != Shape::Minifigure {
        return Err("Provide size except for a minifigure or door".into());
    }
    configure(&mut brick, figure)?;
    Ok(brick)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddFigure {
    /// Minimum corner of the rotated foot grid in [studs, Quad layers, studs].
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    /// Torso colour as #RRGGBB or a palette name.
    color: String,
    #[serde(default, deserialize_with = "super::optional_material")]
    #[schemars(with = "super::Material")]
    material: Option<super::Material>,
    /// Clockwise quarter turns. Direction 0 faces +Z.
    #[schemars(range(min = 0, max = 3))]
    direction: Option<u8>,
    #[serde(flatten)]
    figure: FigureSpec,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PoseFigure {
    instance_id: u64,
    pose: PoseSpec,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetFigure {
    pub instance_id: u64,
}

fn angles(p: Pose) -> Value {
    json!({
        "head": p.head, "leftArm": p.left_arm, "rightArm": p.right_arm,
        "leftLeg": p.left_leg, "rightLeg": p.right_leg
    })
}

pub fn poses() -> Value {
    let poses: Vec<_> = POSES
        .iter()
        .map(|name| {
            let pose = Pose::named(name).expect("known preset");
            let feet = u8::from(pose.left_leg == 0) + u8::from(pose.right_leg == 0);
            json!({"name": name, "pose": angles(pose), "attachableFeet": feet})
        })
        .collect();
    let palette = HAIR_COLORS.map(|rgb| format!("#{rgb:06X}"));
    json!({
        "poses": poses, "units": "degrees", "facing": "+Z at direction 0",
        "hairStyles": HAIR_STYLES, "hairColors": palette
    })
}

impl Editor {
    pub fn add_minifigure(&mut self, args: AddFigure) -> Result<Value, String> {
        let id = self.next_id;
        self.add(Add {
            bricks: vec![NewBrick {
                at: args.at,
                design: super::Design {
                    shape: Some(Kind::Minifigure),
                    direction: args.direction,
                    color: Some(args.color),
                    material: args.material,
                    figure: Some(args.figure),
                    ..Default::default()
                },
            }],
        })?;
        self.get_minifigure(id)
    }

    pub fn get_minifigure(&self, id: u64) -> Result<Value, String> {
        let p = self
            .model
            .parts
            .iter()
            .find(|p| p.instance_id == Some(id))
            .ok_or("Unknown instanceId")?;
        let b = p.brick;
        if b.shape != Shape::Minifigure {
            return Err(format!("Instance {id} is not a minifigure"));
        }
        Ok(json!({
            "instanceId":id, "brickId":p.id(&self.model.palette).to_string(),
            "material":p.finish, "at":p.pos, "size":footprint(b), "direction":b.direction,
            "color":format!("#{:06X}",self.model.palette[p.color].1),
            "figure":FigureSpec::from(b.figure), "angles":angles(b.figure.pose)
        }))
    }

    pub fn pose_minifigure(&mut self, args: PoseFigure) -> Result<Value, String> {
        let mut draft = self.model.clone();
        let p = draft
            .parts
            .iter_mut()
            .find(|p| p.instance_id == Some(args.instance_id))
            .ok_or("Unknown instanceId")?;
        configure(
            &mut p.brick,
            Some(FigureSpec {
                pose: Some(args.pose),
                ..FigureSpec::default()
            }),
        )?;
        if draft != self.model {
            self.commit(draft)?;
        }
        self.get_minifigure(args.instance_id)
    }
}
