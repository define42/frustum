//! Optional content catalogue. All calls use the same serialized blocking
//! worker as editor operations. Only insert_content commits a model revision.
use crate::{
    blueprint::{Model, Part},
    editor::{stats_with_limit, Editor},
    image, render, validate, Frustum,
};
use frustum_brick::id::BrickId;
use frustum_content::{Asset, Placement, Registry, Store};
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

const PREVIEW_TRIANGLES: usize = 1_000_000;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Id {
    /// Asset ID returned by list_content.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Candidate {
    /// Omit to validate all content on disk without reloading it.
    asset: Option<Asset>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    asset: Asset,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Update {
    /// Current asset version from get_content.
    expected_version: u32,
    asset: Asset,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Release {
    release: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Template {
    /// A brick or template ID.
    id: String,
    camera: Option<render::Camera>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Region {
    /// Deterministic generation seed. Defaults to 42.
    seed: Option<u32>,
    /// Minimum [x,z] in 8 × 8 stud plots. Defaults to [0,0].
    origin: Option<[i32; 2]>,
    /// Width and depth in plots, 1–16 each. Defaults to [2,2].
    #[schemars(inner(range(min = 1, max = 16)))]
    size: Option<[u8; 2]>,
    camera: Option<render::Camera>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Biome {
    /// Biome ID to use throughout the preview.
    id: String,
    #[serde(flatten)]
    region: Region,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Insert {
    /// A brick or template ID.
    id: String,
    /// New minimum [x, layer, z] of the expanded assembly.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    /// New group name in the active model.
    name: String,
}

fn store(editor: &mut Editor) -> Result<&mut Store, String> {
    editor
        .content
        .as_mut()
        .ok_or_else(|| "Start with --content-dir DIR to use content tools".into())
}

fn summary(asset: &Asset) -> Value {
    json!({"id":asset.id(), "kind":asset.kind(), "version":asset.version()})
}

// Preserve the packed geometry, pose and RGB666 colour. The editor uses a
// single material finish, so surface-code changes are explicitly reported.
pub(crate) fn model(placements: &[Placement]) -> Result<(Model, usize), String> {
    if placements.is_empty() {
        return Err("Content resolved to an empty model".into());
    }
    let mut model = Model {
        name: "Content".into(),
        seed: 42,
        season: None,
        palette: Vec::new(),
        parts: Vec::with_capacity(placements.len()),
    };
    let mut colors = HashMap::new();
    let mut normalized = 0;
    for placement in placements {
        let id = BrickId::try_from(placement.brick_id).map_err(|e| e.to_string())?;
        let rgb = id.decode().color;
        let color = *colors.entry(rgb).or_insert_with(|| {
            model.palette.push((format!("#{rgb:06X}"), rgb));
            model.palette.len() - 1
        });
        let part = Part {
            brick: id.brick().map_err(|e| e.to_string())?,
            pos: placement.at,
            color,
            instance_id: None,
        };
        normalized += usize::from(part.id(&model.palette) != id);
        model.parts.push(part);
    }
    Ok((model, normalized))
}

// Validation reports at most 32 collision pairs and 64 separated parts.
// Preview IDs are one-based indices into the resolved placements.
fn placement_keys(validation: &Value, placements: &[Placement]) -> Value {
    let mut keys = json!({});
    let collisions = validation["collisions"].as_array().into_iter().flatten();
    for id in collisions
        .filter_map(|pair| pair["instanceIds"].as_array())
        .chain(validation["separated"].as_array())
        .flatten()
        .filter_map(Value::as_u64)
    {
        keys[id.to_string()] = json!(placements[id as usize - 1].key);
    }
    keys
}

pub(crate) fn grid_validation(
    model: &Model,
    placements: &[Placement],
    foundation: &[usize],
) -> Result<Value, String> {
    let ids: Vec<_> = (1..=placements.len() as u64).collect();
    let mut validation = validate::validate_with_foundation(model, &ids, foundation)?;
    validation["placementKeys"] = placement_keys(&validation, placements);
    Ok(validation)
}

fn preview(
    placements: &[Placement],
    camera: Option<render::Camera>,
    revision: u64,
) -> Result<CallToolResult, String> {
    let (model, normalized) = model(placements)?;
    let (mut report, _) = stats_with_limit(&model, PREVIEW_TRIANGLES)?;
    report["validation"] = grid_validation(&model, placements, &[])?;
    report["normalizedMaterialCount"] = json!(normalized);
    report["revision"] = json!(revision);
    let png = render::camera(&model, camera.unwrap_or_default())?;
    let mut result = CallToolResult::structured(report);
    result.content.push(image(png));
    Ok(result)
}

impl Region {
    fn preview(self, editor: &mut Editor, biome: Option<&str>) -> Result<CallToolResult, String> {
        let parts = store(editor)?.registry().preview(
            biome,
            self.seed.unwrap_or(42),
            self.origin.unwrap_or_default(),
            self.size.unwrap_or([2, 2]),
        )?;
        preview(&parts, self.camera, editor.revision)
    }
}

#[tool_router(router = content_router, vis = "pub(crate)")]
impl Frustum {
    #[tool(
        description = "List IDs, kinds and versions in the loaded working registry and the current published release.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_content(&self) -> CallToolResult {
        self.json(|e| {
            let store = store(e)?;
            let assets: Vec<_> = store.registry().iter().map(summary).collect();
            Ok(json!({"assets":assets, "count":assets.len(), "published":store.published()}))
        })
        .await
    }

    #[tool(
        description = "Read a complete brick, template or biome definition by ID in the loaded working registry.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_content(&self, Parameters(args): Parameters<Id>) -> CallToolResult {
        self.json(move |e| {
            let asset = store(e)?
                .registry()
                .get(&args.id)
                .ok_or_else(|| format!("Unknown asset {:?}", args.id))?;
            Ok(json!({"asset":asset}))
        })
        .await
    }

    #[tool(
        description = "Get the JSON Schema of the asset accepted by create_content, update_content and validate_content.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_content_schema(&self) -> CallToolResult {
        self.json(|_| Ok(json!({"schema":frustum_content::schema()})))
            .await
    }

    #[tool(
        description = "Check a candidate against loaded definitions or omit asset to validate all definitions on disk. Does not write or reload. Use a preview for grid checks.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn validate_content(&self, Parameters(args): Parameters<Candidate>) -> CallToolResult {
        self.json(move |e| {
            let store = store(e)?;
            if let Some(asset) = args.asset {
                store.validate(&asset)?;
                Ok(json!({"valid":true,"id":asset.id()}))
            } else {
                let registry = Registry::load(store.root())?;
                Ok(json!({"valid":true,"count":registry.iter().count()}))
            }
        })
        .await
    }

    #[tool(
        description = "Create a versioned brick, template or biome in the configured working registry. This persists independently of model undo.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn create_content(&self, Parameters(args): Parameters<Create>) -> CallToolResult {
        self.json(move |e| {
            let result = summary(&args.asset);
            store(e)?.create(args.asset)?;
            Ok(result)
        })
        .await
    }

    #[tool(
        description = "Write a replacement definition if expectedVersion still matches the current asset. Use get_content first.",
        annotations(open_world_hint = false)
    )]
    async fn update_content(&self, Parameters(args): Parameters<Update>) -> CallToolResult {
        self.json(move |e| {
            let result = summary(&args.asset);
            store(e)?.update(args.asset, args.expected_version)?;
            Ok(result)
        })
        .await
    }

    #[tool(
        description = "Reload the working registry after external edits. Invalid definitions leave the previous registry active.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn reload_content(&self) -> CallToolResult {
        self.json(|e| {
            let store = store(e)?;
            store.reload()?;
            Ok(json!({"count":store.registry().iter().count(),"published":store.published()}))
        })
        .await
    }

    #[tool(
        description = "Publish an immutable numbered release in the local content directory and select it as current.",
        annotations(open_world_hint = false)
    )]
    async fn publish_content(&self) -> CallToolResult {
        self.json(|e| Ok(json!({"release":store(e)?.publish()?})))
            .await
    }

    #[tool(
        description = "Select a previous release as published. Keeps working definitions and the open model unchanged.",
        annotations(open_world_hint = false)
    )]
    async fn rollback_content(&self, Parameters(args): Parameters<Release>) -> CallToolResult {
        self.json(move |e| {
            store(e)?.rollback(args.release)?;
            Ok(json!({"release":args.release}))
        })
        .await
    }

    #[tool(
        description = "Resolve a brick or template in isolation and return a PNG, counts and grid validation. Leaves the model unchanged.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn preview_template(&self, Parameters(args): Parameters<Template>) -> CallToolResult {
        self.run(move |e| {
            let revision = e.revision;
            preview(
                store(e)?.registry().resolve(&args.id)?,
                args.camera,
                revision,
            )
        })
        .await
    }

    #[tool(
        description = "Preview one biome over a seeded area of 8 × 8 stud plots. Return PNG, counts and grid validation without editing the model.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn preview_biome(&self, Parameters(args): Parameters<Biome>) -> CallToolResult {
        self.run(move |e| args.region.preview(e, Some(&args.id)))
            .await
    }

    #[tool(
        description = "Preview a seeded area with automatic biome selection. Return PNG, counts and grid validation without editing the model.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn preview_region(&self, Parameters(args): Parameters<Region>) -> CallToolResult {
        self.run(move |e| args.preview(e, None)).await
    }

    #[tool(
        description = "Insert a brick or template as a named group with fresh instance IDs. One undoable edit, using the working registry.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn insert_content(&self, Parameters(args): Parameters<Insert>) -> CallToolResult {
        self.json(move |e| {
            let (prefab, normalized) = model(store(e)?.registry().resolve(&args.id)?)?;
            let mut result = e.insert_model(prefab, args.at, args.name)?;
            result["normalizedMaterialCount"] = json!(normalized);
            Ok(result)
        })
        .await
    }
}

#[test]
fn preview_budget_counts_instances_even_when_the_mesh_is_shared() {
    let brick = Placement {
        key: "large".into(),
        brick_id: 0x1730_0003_FFFF_B3FF, // 32 × 32 Full brick
        at: [0; 3],
    };
    let error = preview(&vec![brick; 64], None, 0).unwrap_err();
    assert!(error.contains("1000000 triangles"), "{error}");
}
