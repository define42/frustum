#![forbid(unsafe_code)]

// Share the tree example's blueprint loader, generator, and GLB writer.
#[path = "../../examples/tree/blueprint.rs"]
mod blueprint;
#[path = "../../examples/tree/builder.rs"]
mod builder;
mod editor;
mod export;
#[path = "../../examples/tree/glb.rs"]
mod glb;
mod preview;
mod render;
mod validate;

use base64::{engine::general_purpose::STANDARD, Engine};
use blueprint::Model;
use editor::{Add, Create, Editor, Inspect, Remove, Update};
use export::Export;
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router, ServerHandler, ServiceExt,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

type Shared = Arc<Mutex<Editor>>;

#[derive(Clone)]
struct Frustum {
    editor: Shared,
    output_dir: PathBuf,
    preview: Option<String>,
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Camera {
    /// Pixels, 64 to 1600. Default 800.
    #[schemars(range(min = 64, max = 1600))]
    width: Option<u32>,
    /// Pixels, 64 to 1600. Default 800.
    #[schemars(range(min = 64, max = 1600))]
    height: Option<u32>,
    /// Degrees around Y, from +Z towards +X. Default 29.
    yaw: Option<f64>,
    /// Elevation in degrees. 90 is top, -90 underside. Default 20.
    #[schemars(range(min=-90, max=90))]
    pitch: Option<f64>,
}

impl Frustum {
    // All operations see a single complete revision. Keep CPU work off the
    // async runtime, including for large renders and STL writes.
    async fn run(
        &self,
        action: impl FnOnce(&mut Editor) -> Result<CallToolResult, String> + Send + 'static,
    ) -> CallToolResult {
        let session = self.editor.clone();
        let result =
            tokio::task::spawn_blocking(move || action(&mut session.blocking_lock())).await;
        match result {
            Ok(Ok(reply)) => reply,
            Ok(Err(message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
            Err(error) => {
                CallToolResult::error(vec![ContentBlock::text(format!("Worker failed: {error}"))])
            }
        }
    }

    async fn json(
        &self,
        action: impl FnOnce(&mut Editor) -> Result<Value, String> + Send + 'static,
    ) -> CallToolResult {
        let preview = self.preview.clone();
        self.run(move |e| {
            let mut value = action(e)?;
            value["revision"] = json!(e.revision);
            if let Some(url) = preview {
                value["previewUrl"] = json!(url);
            }
            Ok(CallToolResult::structured(value))
        })
        .await
    }
}

#[tool_router]
impl Frustum {
    #[tool(
        description = "Replace the active model with an empty one, a maple or sapling template, or a Frustum v1 blueprint. This is undoable.",
        annotations(open_world_hint = false)
    )]
    async fn create_model(&self, Parameters(args): Parameters<Create>) -> CallToolResult {
        self.json(move |e| e.create(args)).await
    }

    #[tool(
        description = "Read the resolved blueprint with placement instanceIds, brickIds and grid positions. Use limit and offset for large models. Request details for dimensions, turns and colours. An empty model has a null blueprint.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_model(&self, Parameters(args): Parameters<Inspect>) -> CallToolResult {
        self.json(move |e| e.inspect(args)).await
    }

    #[tool(
        description = "Add a batch of bricks atomically. Returns instanceIds in input order. Overlaps are allowed during editing, use validate_model to check.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn add_bricks(&self, Parameters(args): Parameters<Add>) -> CallToolResult {
        self.json(move |e| e.add(args)).await
    }

    #[tool(
        description = "Move, rotate, resize, recolour or reshape placements by instanceId. One undoable batch.",
        annotations(open_world_hint = false)
    )]
    async fn update_bricks(&self, Parameters(args): Parameters<Update>) -> CallToolResult {
        self.json(move |e| e.update(args)).await
    }

    #[tool(
        description = "Remove placements by unique instanceId in one undoable batch.",
        annotations(open_world_hint = false)
    )]
    async fn remove_bricks(&self, Parameters(args): Parameters<Remove>) -> CallToolResult {
        self.json(move |e| e.remove(args)).await
    }

    #[tool(
        description = "Return a fitted PNG of the current model directly as MCP image content. Angles are in degrees.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn render_model(&self, Parameters(c): Parameters<Camera>) -> CallToolResult {
        self.run(move |e| {
            let pitch = c.pitch.unwrap_or(20.);
            if !(-90.0..=90.0).contains(&pitch) {
                return Err("Use a pitch between -90 and 90 degrees".into());
            }
            let png = render::render(
                &e.model,
                c.width.unwrap_or(800),
                c.height.unwrap_or(800),
                c.yaw.unwrap_or(29.),
                pitch,
            )?;
            Ok(CallToolResult::success(vec![ContentBlock::image(
                STANDARD.encode(png),
                "image/png",
            )]))
        })
        .await
    }

    #[tool(
        description = "Check occupied grid cells, stud interference and disconnected assemblies. Sloped body bounds are conservative. Reports instance IDs.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn validate_model(&self) -> CallToolResult {
        self.json(|e| {
            let ids = e
                .model
                .parts
                .iter()
                .map(|p| p.instance_id.unwrap())
                .collect::<Vec<_>>();
            validate::validate(&e.model, &ids)
        })
        .await
    }

    #[tool(
        description = "Get counts, dimensions in millimetres [x,y,z], revision, undo depth and the browser preview URL when enabled.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_statistics(&self) -> CallToolResult {
        self.json(|e| Ok(e.statistics())).await
    }

    #[tool(
        description = "Undo the most recent successful edit, including replacing the model. Keeps the last 32 revisions.",
        annotations(open_world_hint = false)
    )]
    async fn undo(&self) -> CallToolResult {
        self.json(Editor::undo).await
    }

    #[tool(
        description = "Save JSON, GLB or STL to the configured local output directory. Creates a fresh file and returns its absolute path. Enable embed for the data too.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn export_model(&self, Parameters(args): Parameters<Export>) -> CallToolResult {
        let dir = self.output_dir.clone();
        self.run(move |e| export::export(e, &dir, args)).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Frustum {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("frustum-mcp",env!("CARGO_PKG_VERSION")))
            .with_instructions("Edit one Frustum model in this session. Start with get_statistics. Grid positions are [x,y,z] minimum corners. X and Z count studs and Y counts Quad layers (a Full brick is 4). An instanceId identifies one placement. A brickId describes its design. Validate and render after edits. Export before disconnecting to keep the result.")
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut input = None;
    let mut output_dir = PathBuf::from("frustum-exports");
    let mut port = Some(0_u16);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--input" => input = Some(args.next().ok_or("Missing --input JSON file")?),
            "--output-dir" => output_dir = args.next().ok_or("Missing --output-dir path")?.into(),
            "--no-preview" => port = None,
            "--preview-port" => port = Some(args.next().ok_or("Missing port")?.parse()?),
            "--help" | "-h" => {
                println!("frustum-mcp [--input blueprint.json] [--output-dir frustum-exports] [--preview-port PORT | --no-preview]\nRun as an MCP stdio server. The read-only viewer uses an available loopback port by default.");
                return Ok(());
            }
            _ => return Err(format!("Unknown option {flag}").into()),
        }
    }
    let model = match input {
        Some(file) => Model::from_json(&std::fs::read_to_string(file)?, None, None)?,
        None => Create::default().model()?,
    };
    let editor = Arc::new(Mutex::new(Editor::new(model)?));
    let preview = if let Some(port) = port {
        let url = preview::start(editor.clone(), port).await?;
        eprintln!("Frustum preview at {url}");
        Some(url)
    } else {
        None
    };
    let server = Frustum {
        editor,
        output_dir: std::env::current_dir()?.join(output_dir),
        preview,
        tool_router: Frustum::tool_router(),
    };
    server
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
