//! Optional control of a running Frustum server. Live revisions belong to the
//! server and are independent of the model, world and preview in this process.
use crate::{editor::Editor, Frustum};
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use frustum_world::{
    live::{
        ControllerId, Edit, Inspect, Operation, Performance, Render, RenderPlayer, RenderRegion,
        Walk,
    },
    Changes,
};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs, future::Future, io::Read, net::SocketAddr, path::Path, pin::Pin, sync::Arc, time::Duration,
};
use tokio::{net::TcpStream, sync::Mutex, time::timeout};

const MAX_REQUEST: usize = 64 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_TRANSFER: usize = 16 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reload {
    /// Current server revision from inspect_live_world.
    revision: u64,
    /// Optional numbered release from publish_content. Migrate the live save to this pack.
    #[schemars(range(min = 1))]
    content_release: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Replace {
    /// Current server revision from inspect_live_world.
    revision: u64,
    /// Complete saved changes. Omit to use the current MCP draft and its frozen pack.
    changes: Option<Changes>,
    /// Optional release from publish_content matching the supplied save. Defaults to the live pack.
    #[schemars(range(min = 1))]
    content_release: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reset {
    /// Current server revision from inspect_live_world.
    revision: u64,
    /// Seed for pristine terrain.
    seed: u32,
    /// Optional numbered release from publish_content. Defaults to the live pack.
    #[schemars(range(min = 1))]
    content_release: Option<u64>,
}

fn encode_pack(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_TRANSFER / 4 * 3 {
        return Err("Content pack exceeds the live transfer limit".into());
    }
    Ok(STANDARD.encode(bytes))
}

type Reply = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;
pub(crate) struct Handler {
    call: Box<dyn Fn(Operation) -> Reply + Send + Sync>,
    controller: Option<ControllerId>,
    walking: Mutex<()>,
}

impl Frustum {
    /// Use the same live tools for an embedded simulation or a loopback client.
    pub fn with_live<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Operation) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value, String>> + Send + 'static,
    {
        // All clones of this editor steer the same guest. Never take its controller
        // from tool arguments, or substitute a predictable ID if randomness fails.
        let mut id = ControllerId::default();
        self.live = Some(Arc::new(Handler {
            call: Box::new(move |op| Box::pin(handler(op))),
            controller: getrandom::fill(&mut id).ok().map(|_| id),
            walking: Mutex::new(()),
        }));
        self.tool_router.merge(Self::live_router());
        self
    }

    pub fn with_live_server(self, url: &str, path: &Path) -> Result<Self, &'static str> {
        let client = Arc::new(Client::new(url, path)?);
        Ok(self.with_live(move |op| {
            let client = client.clone();
            async move { client.call(op).await }
        }))
    }

    async fn control_player(
        &self,
        build: impl FnOnce(ControllerId) -> Operation,
    ) -> CallToolResult {
        let Some(handler) = &self.live else {
            return CallToolResult::error(vec![ContentBlock::text("Live tools are disabled")]);
        };
        let Some(controller) = handler.controller else {
            return CallToolResult::error(vec![ContentBlock::text(
                "Cannot create live controller",
            )]);
        };
        let op = build(controller);
        // Keep only one walk in flight per editor, including across cloned handlers.
        let _walk = if matches!(op, Operation::Walk { .. }) {
            let Ok(guard) = handler.walking.try_lock() else {
                return CallToolResult::error(vec![ContentBlock::text("Walk already in progress")]);
            };
            Some(guard)
        } else {
            None
        };
        self.live_request(op).await
    }

    // Capture the requested draft or release in the editor's blocking worker.
    // Release the editor lock before waiting for the game or loopback connection.
    async fn live_from_editor(
        &self,
        prepare: impl FnOnce(&Editor) -> Result<Operation, String> + Send + 'static,
    ) -> CallToolResult {
        let editor = self.editor.clone();
        match tokio::task::spawn_blocking(move || prepare(&editor.blocking_lock())).await {
            Ok(Ok(op)) => self.live_request(op).await,
            Ok(Err(message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
            Err(_) => CallToolResult::error(vec![ContentBlock::text("Cannot prepare live world")]),
        }
    }

    async fn with_release(
        &self,
        release: Option<u64>,
        build: impl FnOnce(Option<String>) -> Operation + Send + 'static,
    ) -> CallToolResult {
        let Some(release) = release else {
            return self.live_request(build(None)).await;
        };
        self.live_from_editor(move |editor| {
            let store = editor.content.as_ref().ok_or("Missing content library")?;
            let bytes = store
                .release_bytes(release)
                .map_err(|_| format!("Missing or invalid content release {release}"))?;
            Ok(build(Some(encode_pack(&bytes)?)))
        })
        .await
    }
}

struct Client {
    address: SocketAddr,
    token: String,
    gate: Mutex<()>,
}

fn endpoint(url: &str) -> Result<SocketAddr, &'static str> {
    url.strip_prefix("http://")
        .map(|s| s.strip_suffix('/').unwrap_or(s))
        .and_then(|s| s.parse::<SocketAddr>().ok())
        .filter(|a| a.ip().is_loopback() && a.port() != 0)
        .ok_or("Use a numeric loopback URL with --live-server, such as http://127.0.0.1:8080")
}

impl Client {
    pub fn new(url: &str, path: &Path) -> Result<Self, &'static str> {
        let address = endpoint(url)?;
        if !path.is_absolute() || !path.is_file() {
            return Err("--live-token-file must be an absolute path to a regular file");
        }
        let mut raw = String::new();
        fs::File::open(path)
            .and_then(|f| f.take(67).read_to_string(&mut raw))
            .map_err(|_| "Cannot read --live-token-file")?;
        let token = raw
            .strip_suffix("\r\n")
            .or_else(|| raw.strip_suffix('\n'))
            .unwrap_or(&raw);
        if token.len() != 64
            || !token
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(
                "Expected the server's 64-character lowercase hex token in --live-token-file",
            );
        }
        Ok(Self {
            address,
            token: token.to_owned(),
            gate: Mutex::new(()),
        })
    }

    async fn call(&self, op: Operation) -> Result<Value, String> {
        if let Operation::Edit(args) = &op {
            if !(1..=64).contains(&args.edits.len()) {
                return Err("Supply 1–64 live edits".into());
            }
        }
        let body = serde_json::to_vec(&op).map_err(|_| "Cannot encode live request")?;
        if !op.is_transfer() && body.len() > MAX_REQUEST {
            return Err("Live request exceeds 64 KiB".into());
        }
        if body.len() > MAX_TRANSFER {
            return Err("Live world transfer exceeds 16 MiB".into());
        }
        let independent = matches!(op, Operation::Walk { .. } | Operation::Render(_));
        let response_limit = match op {
            Operation::Inspect(args) if args.include_changes => MAX_TRANSFER,
            Operation::Render(_) | Operation::Performance(_) => 4 * MAX_RESPONSE,
            _ => MAX_RESPONSE,
        };
        timeout(DEADLINE, async {
            // Walking and rendering have separate guards. Neither should
            // block inspections, nor queue screenshots behind each other.
            let _guard = if independent {
                None
            } else {
                Some(self.gate.lock().await)
            };
            self.post(body, response_limit).await
        })
        .await
        .map_err(|_| "Live request timed out. Inspect the live revision before retrying.")?
    }

    async fn post(&self, body: Vec<u8>, response_limit: usize) -> Result<Value, String> {
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", self.token))
            .map_err(|_| "Invalid live authorization")?;
        auth.set_sensitive(true);
        let request = Request::post("/api/live")
            .header(header::HOST, self.address.to_string())
            .header(header::AUTHORIZATION, auth)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONNECTION, "close")
            .body(Body::from(body))
            .map_err(|_| "Cannot build live request")?;

        // Direct socket and one HTTP/1 exchange. No DNS, proxies, redirects,
        // retries or detached connection task surviving a timeout.
        let socket = TcpStream::connect(self.address)
            .await
            .map_err(|_| "Cannot connect to live server")?;
        let (mut sender, connection) = http1::handshake(TokioIo::new(socket))
            .await
            .map_err(|_| "Cannot start live server connection")?;
        let exchange = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| "Live request failed. Inspect the live revision before retrying.")?;
            let status = response.status();
            if status.is_redirection() {
                return Err("Live server redirects are disabled".into());
            }
            let bytes = to_bytes(Body::new(response.into_body()), response_limit)
                .await
                .map_err(|_| {
                    format!(
                        "Live response incomplete or larger than {} MiB",
                        response_limit / (1024 * 1024)
                    )
                })?;
            let reply: Value = serde_json::from_slice(&bytes)
                .map_err(|_| format!("Invalid live server JSON (HTTP {status})"))?;
            // Never copy a reflected bearer token into an MCP result.
            if reply.to_string().contains(&self.token) {
                return Err("Live server returned sensitive data".into());
            }
            if !status.is_success() {
                let reason = reply["error"].as_str().unwrap_or("Request rejected");
                return Err(format!("Live server HTTP {status}. {reason}"));
            }
            if !reply["revision"].is_u64() {
                return Err("Live server reply is missing its revision".into());
            }
            Ok(reply)
        };
        tokio::pin!(exchange);
        tokio::select! {
            result = &mut exchange => result,
            _ = connection => exchange.await,
        }
    }
}

#[tool_router(router = live_router, vis = "pub(crate)")]
impl Frustum {
    async fn live_request(&self, op: Operation) -> CallToolResult {
        let image = if let Operation::Render(request) = &op {
            if let Err(message) = request.dimensions() {
                return CallToolResult::error(vec![ContentBlock::text(message)]);
            }
            true
        } else {
            false
        };
        let result = match &self.live {
            Some(handler) => (handler.call)(op).await,
            None => Err("Live tools are disabled".into()),
        };
        match result {
            Ok(mut reply) if image => {
                let Some(Value::String(png)) = reply.as_object_mut().and_then(|v| v.remove("png"))
                else {
                    return CallToolResult::error(vec![ContentBlock::text("Missing live PNG")]);
                };
                let mut result = CallToolResult::structured(reply);
                result.content.push(ContentBlock::image(png, "image/png"));
                result
            }
            Ok(reply) => CallToolResult::structured(reply),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(error)]),
        }
    }

    #[tool(
        description = "Render an isometric PNG of one live 64-stud chunk or its 3×3 neighborhood, including current terrain, structures, edits and players. Defaults to chunk [0,0] and 640×480. Returns revision, tick, camera in studs, triangle count and render time. Only one live render can run at once.",
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn render_live_region(
        &self,
        Parameters(args): Parameters<RenderRegion>,
    ) -> CallToolResult {
        self.live_request(Operation::Render(Render::Region(args)))
            .await
    }

    #[tool(
        description = "Render a first-person perspective PNG from a connected player's eyes using their latest viewing direction. Use inspect_live_world for playerId. Guests without camera updates face their last movement direction. Defaults to 640×480. Returns revision, tick, camera in studs, triangle count and render time.",
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn render_player_view(
        &self,
        Parameters(args): Parameters<RenderPlayer>,
    ) -> CallToolResult {
        self.live_request(Operation::Render(Render::Player(args)))
            .await
    }

    #[tool(
        description = "Read the running multiplayer server's world revision, tick, players and counts. Optionally inspect a chunk, its vertical section or the saved changes. This is separate from the local model and session world.",
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn inspect_live_world(&self, Parameters(args): Parameters<Inspect>) -> CallToolResult {
        self.live_request(Operation::Inspect(args)).await
    }

    #[tool(
        description = "Read browser FPS, frame gaps, CPU time, triangle counts, graphics backend and server tick rate. Gameplay trianglesPerSecond and peakTriangles include camera and shadow draws. Check diagnosticFrames and diagnosticTriangles for overlay overhead. Timings include overlays. cachedTriangles counts reused scenery. stats.diagnostics includes stage averages, slow counts and up to three slow frames with triangle breakdowns. Optional stats.gpu reports WebGPU queue stalls and completion latency separately from sampled GPU frame and pass timings where supported. Omit playerId to discover players. Use samples for spikes and check ageMs. Idle views can have very low FPS.",
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn inspect_live_performance(
        &self,
        Parameters(args): Parameters<Performance>,
    ) -> CallToolResult {
        if let Err(message) = args.validate() {
            return CallToolResult::error(vec![ContentBlock::text(message)]);
        }
        self.live_request(Operation::Performance(args)).await
    }

    #[tool(
        description = "Join the live multiplayer world as this editor's guest, or return the existing guest. The guest leaves after five minutes idle. Returns playerId, player, tick and revision.",
        annotations(destructive_hint = false, open_world_hint = true)
    )]
    async fn join_live_world(&self, Parameters(_args): Parameters<NoArgs>) -> CallToolResult {
        self.control_player(|controller| Operation::Join { controller })
            .await
    }

    #[tool(
        description = "After join_live_world, move this editor's guest in world [x,z] for 1–180 real-time simulation steps at 60 Hz (default 60). In deep water use sprint to dive and jump to rise. Wait for the result before walking again. Returns playerId, player, tick and revision.",
        annotations(destructive_hint = false, open_world_hint = true)
    )]
    async fn walk_live_player(&self, Parameters(input): Parameters<Walk>) -> CallToolResult {
        self.control_player(|controller| Operation::Walk { controller, input })
            .await
    }

    #[tool(
        description = "Remove this editor's guest from the live multiplayer world.",
        annotations(open_world_hint = true)
    )]
    async fn leave_live_world(&self, Parameters(_args): Parameters<NoArgs>) -> CallToolResult {
        self.control_player(|controller| Operation::Leave { controller })
            .await
    }

    #[tool(
        description = "Apply 1–64 ordered changes to the running multiplayer world for all players. Use the revision from inspect_live_world. Inspect again after a conflict or connection error.",
        annotations(open_world_hint = true)
    )]
    async fn edit_live_world(&self, Parameters(args): Parameters<Edit>) -> CallToolResult {
        self.live_request(Operation::Edit(args)).await
    }

    #[tool(
        description = "Reload the saved multiplayer world for all players. Optionally apply a published content release, including updated biomes, while preserving the seed and saved edits. Inspect the live revision first.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn reload_live_world(&self, Parameters(args): Parameters<Reload>) -> CallToolResult {
        self.with_release(args.content_release, move |pack| Operation::Reload {
            revision: args.revision,
            pack,
        })
        .await
    }

    #[tool(
        description = "Overwrite the live multiplayer world with a complete save or the current create_world draft. Omit changes and contentRelease to promote the draft with its original pack. Inspect the live revision first.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn replace_live_world(&self, Parameters(args): Parameters<Replace>) -> CallToolResult {
        let Replace {
            revision,
            changes,
            content_release,
        } = args;
        if let Some(changes) = changes {
            return self
                .with_release(content_release, move |pack| Operation::Replace {
                    revision,
                    changes,
                    pack,
                })
                .await;
        }
        self.live_from_editor(move |editor| {
            if content_release.is_some() {
                return Err(
                    "Supply changes with contentRelease. A draft uses its original pack.".into(),
                );
            }
            let draft = editor
                .world
                .as_ref()
                .ok_or("Supply changes or call create_world first")?;
            let (changes, bytes) = draft.snapshot();
            Ok(Operation::Replace {
                revision,
                changes: changes.clone(),
                pack: Some(encode_pack(bytes)?),
            })
        })
        .await
    }

    #[tool(
        description = "Discard all live world edits and buildings and generate pristine multiplayer terrain from a seed. Optionally select a published content release. Inspect the live revision first.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn reset_live_world(&self, Parameters(args): Parameters<Reset>) -> CallToolResult {
        self.with_release(args.content_release, move |pack| Operation::Reset {
            revision: args.revision,
            seed: args.seed,
            pack,
        })
        .await
    }
}

#[tokio::test]
async fn live_controls_share_a_guest_only_with_clones_of_the_same_editor() {
    let (sent, received) = std::sync::mpsc::channel();
    let editor = || {
        let sent = sent.clone();
        Frustum::new(None, Default::default(), None)
            .unwrap()
            .with_live(move |op| {
                let controller = match op {
                    Operation::Join { controller }
                    | Operation::Walk { controller, .. }
                    | Operation::Leave { controller } => controller,
                    _ => panic!("Unexpected live operation"),
                };
                sent.send(controller).unwrap();
                async { Ok(Value::Null) }
            })
    };
    let first = editor();
    first.join_live_world(Parameters(NoArgs {})).await;
    let id = received.try_recv().unwrap();
    let clone = first.clone();
    let walk: Walk = serde_json::from_str("{}").unwrap();
    clone.walk_live_player(Parameters(walk)).await;
    assert_eq!(received.try_recv().unwrap(), id);
    clone.leave_live_world(Parameters(NoArgs {})).await;
    assert_eq!(received.try_recv().unwrap(), id);
    editor().join_live_world(Parameters(NoArgs {})).await;
    assert_ne!(received.try_recv().unwrap(), id);
}

#[tokio::test]
async fn live_performance_accepts_large_histories_up_to_four_mib() {
    // Thirty-two players with 15 detailed reports each can exceed 1 MiB.
    // Pad valid JSON to exercise both sides of the actual HTTP body limit.
    for size in [4 * MAX_RESPONSE, 4 * MAX_RESPONSE + 1] {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client {
            address: socket.local_addr().unwrap(),
            token: "a".repeat(64),
            gate: Mutex::new(()),
        };
        let app = axum::Router::new().route(
            "/api/live",
            axum::routing::post(move || async move {
                let mut body = br#"{"revision":7,"players":[]}"#.to_vec();
                body.resize(size, b' ');
                body
            }),
        );
        let server = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
        let result = client
            .call(Operation::Performance(Performance {
                player_id: None,
                samples: Performance::MAX_SAMPLES,
            }))
            .await;
        server.abort();
        if size == 4 * MAX_RESPONSE {
            assert_eq!(result.unwrap()["revision"], 7);
        } else {
            assert!(result.unwrap_err().contains("larger than 4 MiB"));
        }
    }
}

#[test]
fn only_numeric_loopback_http_origins_are_allowed() {
    assert!(endpoint("http://127.0.0.1:8080").is_ok());
    assert!(endpoint("http://[::1]:8080/").is_ok());
    for bad in [
        "https://127.0.0.1:8080",
        "http://localhost:8080",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.1:8080@192.0.2.1:80",
        "http://127.0.0.1:8080/api",
        "http://127.0.0.1:8080?query=1",
        "http://0.0.0.0:8080",
        "http://[2001:db8::1]:8080",
    ] {
        assert!(endpoint(bad).is_err());
    }
}
