#![forbid(unsafe_code)]

mod analysis;
// Share the tree example's blueprint loader, generator, and GLB writer.
#[path = "../../examples/tree/blueprint.rs"]
mod blueprint;
#[path = "../../examples/tree/builder.rs"]
mod builder;
mod connect;
mod content;
mod editor;
mod export;
#[path = "../../examples/tree/glb.rs"]
mod glb;
mod gravity;
mod live;
mod preview;
mod render;
mod route;
mod validate;
mod world;

use base64::{engine::general_purpose::STANDARD, Engine};
use blueprint::Model;
use editor::{architecture, figures, groups, tools, Add, Create, Editor, Inspect, Remove, Update};
use export::Export;
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router, ServerHandler, ServiceExt,
};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

type Shared = Arc<Mutex<Editor>>;

#[derive(Clone)]
struct Frustum {
    editor: Shared,
    live: Option<Arc<live::Client>>,
    output_dir: PathBuf,
    preview: Option<String>,
    tool_router: ToolRouter<Self>,
}

fn image(png: Vec<u8>) -> ContentBlock {
    ContentBlock::image(STANDARD.encode(png), "image/png")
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

    async fn png(
        &self,
        action: impl FnOnce(&Model) -> Result<Vec<u8>, String> + Send + 'static,
    ) -> CallToolResult {
        self.run(move |e| {
            let mut result = CallToolResult::success(vec![image(action(&e.model)?)]);
            result.structured_content = Some(json!({"revision": e.revision}));
            Ok(result)
        })
        .await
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
        description = "Read named groups and the resolved blueprint with placement instanceIds, brickIds and grid positions. Use limit and offset for large models. Request details for dimensions, turns and colours. An empty model has a null blueprint.",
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
        description = "Build an open passage with studded piers and a real Arch Brick. Clearance is in Quad layers. Reject collisions. One undoable edit.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn generate_arch(
        &self,
        Parameters(args): Parameters<architecture::Arch>,
    ) -> CallToolResult {
        self.json(move |e| e.generate(architecture::Component::Arch(args)))
            .await
    }

    #[tool(
        description = "Build a hollow or solid hemisphere or onion dome with sloped bricks. Center is the base grid intersection, height counts Quad layers. Reject collisions. One undoable edit.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn generate_dome(
        &self,
        Parameters(args): Parameters<architecture::Dome>,
    ) -> CallToolResult {
        self.json(move |e| e.generate(architecture::Component::Dome(args)))
            .await
    }

    #[tool(
        description = "Build interlocked stairs with studded treads for minifigures, ascending towards local -Z. Reject collisions. One undoable edit.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn generate_stairs(
        &self,
        Parameters(args): Parameters<architecture::Stairs>,
    ) -> CallToolResult {
        self.json(move |e| e.generate(architecture::Component::Stairs(args)))
            .await
    }

    #[tool(
        description = "Build a hollow octagonal or solid round tower with contrasting trim at a base centre. Reject collisions. One undoable edit.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn generate_tower(
        &self,
        Parameters(args): Parameters<architecture::Tower>,
    ) -> CallToolResult {
        self.json(move |e| e.generate(architecture::Component::Tower(args)))
            .await
    }

    #[tool(
        description = "Build an interlocking wall in offset courses, with optional cap colour. Reject collisions. One undoable edit.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn generate_wall(
        &self,
        Parameters(args): Parameters<architecture::Wall>,
    ) -> CallToolResult {
        self.json(move |e| e.generate(architecture::Component::Wall(args)))
            .await
    }

    #[tool(
        description = "Generate a recipe of arches, domes, stairs, towers and walls together. Each component becomes a named editable group. Set requireConnected to require one stud-connected assembly. Reject collisions. One undoable edit.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn generate_assembly(
        &self,
        Parameters(args): Parameters<architecture::Assembly>,
    ) -> CallToolResult {
        self.json(move |e| e.generate(args)).await
    }

    #[tool(
        description = "Check minifigure stops, two-foot attachment and optional lift clearance against a fixed assembly, without editing it.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn validate_route(&self, Parameters(args): Parameters<route::Route>) -> CallToolResult {
        self.json(move |e| route::validate(&e.model, args)).await
    }

    #[tool(
        description = "Add one articulated minifigure (shape 42). Each straight leg accepts a standard stud. Use list_poses for presets and validate_model after placement.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn add_minifigure(
        &self,
        Parameters(args): Parameters<figures::AddFigure>,
    ) -> CallToolResult {
        self.json(move |e| e.add_minifigure(args)).await
    }

    #[tool(
        description = "Inspect the base brickId, attachment position, colours, pose and joint angles of a minifigure.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_minifigure(
        &self,
        Parameters(args): Parameters<figures::GetFigure>,
    ) -> CallToolResult {
        self.json(move |e| e.get_minifigure(args.instance_id)).await
    }

    #[tool(
        description = "Set a named minifigure pose or adjust individual joints in degrees. The instanceId stays fixed. Sitting changes the brickId. Use update_bricks for colours and hair.",
        annotations(open_world_hint = false)
    )]
    async fn pose_minifigure(
        &self,
        Parameters(args): Parameters<figures::PoseFigure>,
    ) -> CallToolResult {
        self.json(move |e| e.pose_minifigure(args)).await
    }

    #[tool(
        description = "List minifigure poses, joint angles, attachable feet, hair styles and the hair colour palette.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_poses(&self) -> CallToolResult {
        self.json(|_| Ok(figures::poses())).await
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
        description = "Return a fitted PNG and revision. Use the same dimensions, angles and revision with pick_brick.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn render_model(&self, Parameters(args): Parameters<render::Camera>) -> CallToolResult {
        self.png(move |model| render::camera(model, args)).await
    }

    #[tool(
        description = "Show selected instanceIds in orange on a muted PNG without changing the model.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn highlight_bricks(
        &self,
        Parameters(args): Parameters<render::Highlight>,
    ) -> CallToolResult {
        self.png(move |model| render::highlight(model, args)).await
    }

    #[tool(
        description = "Cut through the geometry at a grid coordinate. Show the lower or upper half with exposed material tinted amber.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn render_section(
        &self,
        Parameters(args): Parameters<render::Section>,
    ) -> CallToolResult {
        self.png(move |model| render::section(model, args)).await
    }

    #[tool(
        description = "Show whole bricks whose base layer lies within the inclusive range. Supply minLayer or maxLayer or both.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn render_layers(&self, Parameters(args): Parameters<render::Layers>) -> CallToolResult {
        self.png(move |model| render::layers(model, args)).await
    }

    #[tool(
        description = "Identify the nearest visible placement at a pixel from render_model. Pass the original camera arguments. Background gives null IDs.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn pick_brick(&self, Parameters(args): Parameters<render::Pick>) -> CallToolResult {
        self.json(move |e| {
            if args.revision.is_some_and(|r| r != e.revision) {
                return Err("Model has changed. Render again before picking".into());
            }
            render::pick(&e.model, args)
        })
        .await
    }

    #[tool(
        description = "Return labelled PNGs of one revision from several standard angles.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn render_views(&self, Parameters(args): Parameters<render::Views>) -> CallToolResult {
        self.run(move |e| {
            let mut content = Vec::new();
            for (name, png) in render::views(&e.model, args)? {
                content.push(ContentBlock::text(name));
                content.push(image(png));
            }
            let mut result = CallToolResult::success(content);
            result.structured_content = Some(json!({"revision":e.revision}));
            Ok(result)
        })
        .await
    }

    #[tool(
        description = "Check occupied grid cells, stud interference and disconnected assemblies. Sloped, round and arched body bounds are conservative. Reports instance IDs.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn validate_model(&self) -> CallToolResult {
        self.json(|e| e.validate()).await
    }

    #[tool(
        description = "List unoccupied studs by grid position and placement ID. Optionally filter by layer or instanceIds.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_available_studs(
        &self,
        Parameters(args): Parameters<connect::Available>,
    ) -> CallToolResult {
        self.json(move |e| connect::available(&e.model, args)).await
    }

    #[tool(
        description = "Rank collision-free grid origins with seated studs for a proposed brick. Input at targets a stud. Output at is the minimum corner for add_bricks.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn find_placements(&self, Parameters(args): Parameters<connect::Find>) -> CallToolResult {
        self.json(move |e| connect::find(&e.model, args)).await
    }

    #[tool(
        description = "Find direct stud connections above and below a placement and side-adjacent occupied cells.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_neighbors(
        &self,
        Parameters(args): Parameters<connect::Neighbors>,
    ) -> CallToolResult {
        self.json(move |e| connect::neighbors(&e.model, args)).await
    }

    #[tool(
        description = "Trace seated studs down to the lowest occupied layer. Flag unsupported parts and overhangs. This is a static grid check.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn analyze_support(&self) -> CallToolResult {
        self.json(|e| analysis::support(&e.model)).await
    }

    #[tool(
        description = "Suggest downward grid moves for free assemblies, keeping seated bricks together. Pass returned changes to preview_edits or update_bricks. Ignores tipping and friction.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn simulate_gravity(
        &self,
        Parameters(args): Parameters<gravity::Gravity>,
    ) -> CallToolResult {
        self.json(move |e| gravity::simulate(&e.model, args)).await
    }

    #[tool(
        description = "Measure minimum-corner grid offset, base-centre distance and axis-aligned mesh bounding-box clearance between two instance IDs.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn measure(&self, Parameters(args): Parameters<tools::Measure>) -> CallToolResult {
        self.json(move |e| e.measure(args)).await
    }

    #[tool(
        description = "Count placements by exact brickId, including colour, dimensions and orientation.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_inventory(&self) -> CallToolResult {
        self.json(|e| Ok(e.inventory())).await
    }

    #[tool(
        description = "Propose rectangular brick and tile merges. Grouped placements are protected. Supply apply=true to commit as one undoable edit.",
        annotations(open_world_hint = false)
    )]
    async fn optimize_bricks(
        &self,
        Parameters(args): Parameters<analysis::Optimize>,
    ) -> CallToolResult {
        self.json(move |e| e.optimize(args)).await
    }

    #[tool(
        description = "Save a named selection of placement IDs for this session. get_model lists group membership.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn create_group(
        &self,
        Parameters(args): Parameters<groups::CreateGroup>,
    ) -> CallToolResult {
        self.json(move |e| e.create_group(args)).await
    }

    #[tool(
        description = "Copy a group by a grid offset, optionally naming the copy.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn duplicate_group(
        &self,
        Parameters(args): Parameters<groups::Duplicate>,
    ) -> CallToolResult {
        self.json(move |e| e.duplicate(args)).await
    }

    #[tool(
        description = "Add count copies at successive multiples of step. Optionally name all copies as one group.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn repeat_group(&self, Parameters(args): Parameters<groups::Repeat>) -> CallToolResult {
        self.json(move |e| e.repeat(args)).await
    }

    #[tool(
        description = "Add a mirror copy across a vertical grid plane, reflecting footprints and slopes.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn mirror_group(&self, Parameters(args): Parameters<groups::Mirror>) -> CallToolResult {
        self.json(move |e| e.mirror(args)).await
    }

    #[tool(
        description = "Insert a blueprint at a minimum grid corner with fresh IDs and a new group name.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn insert_prefab(
        &self,
        Parameters(args): Parameters<groups::InsertPrefab>,
    ) -> CallToolResult {
        self.json(move |e| e.insert_prefab(args)).await
    }

    #[tool(
        description = "Fill a rectangular area with one course of bricks. Trim end pieces to fit and reject collisions.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn fill_region(&self, Parameters(args): Parameters<tools::Fill>) -> CallToolResult {
        self.json(move |e| e.fill(args)).await
    }

    #[tool(
        description = "Export a named group to a fresh JSON file. Return the portable blueprint with local coordinates for insert_prefab.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn save_prefab(
        &self,
        Parameters(args): Parameters<groups::SavePrefab>,
    ) -> CallToolResult {
        let dir = self.output_dir.clone();
        self.json(move |e| e.save_prefab(args, &dir)).await
    }

    #[tool(
        description = "List saved prefabs in this server's output directory, including earlier sessions.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn list_prefabs(&self) -> CallToolResult {
        let dir = self.output_dir.clone();
        self.json(move |e| e.list_prefabs(&dir)).await
    }

    #[tool(
        description = "Insert a prefab by its saved name from list_prefabs, without resending the blueprint. Assign a new group and fresh placement IDs.",
        annotations(destructive_hint = false, open_world_hint = false)
    )]
    async fn insert_saved_prefab(
        &self,
        Parameters(args): Parameters<groups::InsertSavedPrefab>,
    ) -> CallToolResult {
        let dir = self.output_dir.clone();
        self.json(move |e| e.insert_saved_prefab(args, &dir)).await
    }

    #[tool(
        description = "Find standard or inverted slope bricks nearest a target angle in degrees from horizontal, with studs and pocket counts.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn suggest_bricks(
        &self,
        Parameters(args): Parameters<architecture::Suggest>,
    ) -> CallToolResult {
        self.json(move |_| architecture::suggest(args)).await
    }

    #[tool(
        description = "Try batch removals, updates and additions on a temporary copy. Return validation, counts and a PNG for nonempty results. Leaves the model and undo history unchanged.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn preview_edits(&self, Parameters(args): Parameters<tools::Preview>) -> CallToolResult {
        self.run(move |e| {
            let (report, png) = e.preview(args)?;
            let mut result = CallToolResult::structured(report);
            if let Some(png) = png {
                result.content.push(image(png));
            }
            Ok(result)
        })
        .await
    }

    #[tool(
        description = "Save the active model and groups under a session name. List up to eight checkpoints with get_statistics.",
        annotations(open_world_hint = false)
    )]
    async fn save_checkpoint(
        &self,
        Parameters(args): Parameters<tools::SaveCheckpoint>,
    ) -> CallToolResult {
        self.json(move |e| e.save_checkpoint(args)).await
    }

    #[tool(
        description = "Restore a session checkpoint including groups as one undoable edit.",
        annotations(open_world_hint = false)
    )]
    async fn restore_checkpoint(
        &self,
        Parameters(args): Parameters<tools::Checkpoint>,
    ) -> CallToolResult {
        self.json(move |e| e.restore_checkpoint(args)).await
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
            .with_instructions("Edit one Frustum model in this session. Start with get_statistics. Use generate_assembly to compose architecture or generate individual components. Grid positions are [x,y,z] minimum corners except tower and dome centers. X and Z count studs and Y counts Quad layers (a Full brick is 4). An instanceId identifies one placement. A brickId describes its design. Validate and render after edits. Export before disconnecting to keep the result.")
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut input = None;
    let mut content_dir = None;
    let mut live_server = None;
    let mut live_token = None;
    let mut output_dir = PathBuf::from("frustum-exports");
    let mut port = Some(0_u16);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--input" => input = Some(args.next().ok_or("Missing --input JSON file")?),
            "--output-dir" => output_dir = args.next().ok_or("Missing --output-dir path")?.into(),
            "--content-dir" => content_dir = Some(args.next().ok_or("Missing --content-dir path")?),
            "--live-server" => live_server = Some(args.next().ok_or("Missing --live-server URL")?),
            "--live-token-file" => {
                live_token = Some(args.next().ok_or("Missing --live-token-file path")?)
            }
            "--no-preview" => port = None,
            "--preview-port" => port = Some(args.next().ok_or("Missing port")?.parse()?),
            "--help" | "-h" => {
                println!("frustum-mcp [--input blueprint.json] [--output-dir frustum-exports] [--content-dir DIR] [--live-server http://127.0.0.1:8080 --live-token-file ABSOLUTE_PATH] [--preview-port PORT | --no-preview]\nRun as an MCP stdio server. The read-only viewer uses an available loopback port by default.");
                return Ok(());
            }
            _ => return Err(format!("Unknown option {flag}").into()),
        }
    }
    let live = match (live_server, live_token) {
        (None, None) => None,
        (Some(server), Some(token)) => Some(Arc::new(live::Client::new(&server, token.as_ref())?)),
        _ => return Err("Supply --live-server and --live-token-file together".into()),
    };
    let model = match input {
        Some(file) => Model::from_json(&std::fs::read_to_string(file)?, None, None)?,
        None => Create::default().model()?,
    };
    let mut editor = Editor::new(model)?;
    let mut tool_router = Frustum::tool_router();
    if live.is_some() {
        tool_router.merge(Frustum::live_router());
    }
    if let Some(dir) = content_dir {
        editor.content = Some(frustum_content::Store::open(dir)?);
        tool_router.merge(Frustum::content_router());
        tool_router.merge(Frustum::world_router());
    }
    let editor = Arc::new(Mutex::new(editor));
    let preview = if let Some(port) = port {
        let url = preview::start(editor.clone(), port).await?;
        eprintln!("Frustum preview at {url}");
        Some(url)
    } else {
        None
    };
    let server = Frustum {
        editor,
        live,
        output_dir: std::env::current_dir()?.join(output_dir),
        preview,
        tool_router,
    };
    server
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}
