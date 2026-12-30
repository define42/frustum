//! Optional control of a running Frustum server. Live revisions belong to the
//! server and are independent of the model, world and preview in this process.
use crate::{editor::Editor, Frustum};
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use frustum_world::{
    live::{Edit, Inspect, Operation},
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
pub(crate) type Handler = Arc<dyn Fn(Operation) -> Reply + Send + Sync>;

impl Frustum {
    /// Use the same live tools for an embedded simulation or a loopback client.
    pub fn with_live<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Operation) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value, String>> + Send + 'static,
    {
        self.live = Some(Arc::new(move |op| Box::pin(handler(op))));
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
        if matches!(op, Operation::Inspect(_) | Operation::Edit(_)) && body.len() > MAX_REQUEST {
            return Err("Live request exceeds 64 KiB".into());
        }
        if body.len() > MAX_TRANSFER {
            return Err("Live world transfer exceeds 16 MiB".into());
        }
        let response_limit = match op {
            Operation::Inspect(args) if args.include_changes => MAX_TRANSFER,
            _ => MAX_RESPONSE,
        };
        timeout(DEADLINE, self.post(body, response_limit))
            .await
            .map_err(|_| "Live request timed out. Inspect the live revision before retrying.")?
    }

    async fn post(&self, body: Vec<u8>, response_limit: usize) -> Result<Value, String> {
        let _guard = self.gate.lock().await;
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
        let result = match &self.live {
            Some(handler) => handler(op).await,
            None => Err("Live tools are disabled".into()),
        };
        match result {
            Ok(reply) => CallToolResult::structured(reply),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(error)]),
        }
    }

    #[tool(
        description = "Read the running multiplayer server's world revision, tick, players and counts. Optionally inspect one chunk or the saved changes. This is separate from the local model and session world.",
        annotations(read_only_hint = true, open_world_hint = true)
    )]
    async fn inspect_live_world(&self, Parameters(args): Parameters<Inspect>) -> CallToolResult {
        self.live_request(Operation::Inspect(args)).await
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
