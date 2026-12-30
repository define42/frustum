//! Optional control of a running Frustum server. Live revisions belong to the
//! server and are independent of the model, world and preview in this process.
use crate::Frustum;
use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request},
};
use frustum_world::WorldAction;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io::Read, net::SocketAddr, path::Path, time::Duration};
use tokio::{net::TcpStream, sync::Mutex, time::timeout};

const MAX_REQUEST: usize = 64 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Inspect {
    /// Include plots and a brick count for this signed [chunkX,chunkZ].
    #[serde(skip_serializing_if = "Option::is_none")]
    chunk: Option<[i32; 2]>,
    /// Include the server's saved world changes.
    #[serde(default)]
    include_changes: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    /// Current server revision from inspect_live_world.
    revision: u64,
    /// Ordered live world edits. Coordinates are plots, elevations are Quad layers.
    #[schemars(length(min = 1, max = 64))]
    edits: Vec<WorldAction>,
}

#[derive(Serialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Operation {
    Inspect(Inspect),
    Edit(Edit),
}

pub(crate) struct Client {
    address: SocketAddr,
    token: String,
    gate: Mutex<()>,
}

fn endpoint(url: &str) -> Result<SocketAddr, &'static str> {
    url.strip_prefix("http://")
        .map(|s| s.strip_suffix('/').unwrap_or(s))
        .and_then(|s| s.parse::<SocketAddr>().ok())
        .filter(|a| a.ip().is_loopback() && a.port() != 0)
        .ok_or("Use a numeric loopback URL with --live-server, such as http://127.0.0.1:4174")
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
        if body.len() > MAX_REQUEST {
            return Err("Live request exceeds 64 KiB".into());
        }
        timeout(DEADLINE, self.post(body))
            .await
            .map_err(|_| "Live request timed out. Inspect the live revision before retrying.")?
    }

    async fn post(&self, body: Vec<u8>) -> Result<Value, String> {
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
            let bytes = to_bytes(Body::new(response.into_body()), MAX_RESPONSE)
                .await
                .map_err(|_| "Live response incomplete or larger than 1 MiB")?;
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
            Some(client) => client.call(op).await,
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
}

#[test]
fn only_numeric_loopback_http_origins_are_allowed() {
    assert!(endpoint("http://127.0.0.1:4174").is_ok());
    assert!(endpoint("http://[::1]:4174/").is_ok());
    for bad in [
        "https://127.0.0.1:4174",
        "http://localhost:4174",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.1:4174@192.0.2.1:80",
        "http://127.0.0.1:4174/api",
        "http://127.0.0.1:4174?query=1",
        "http://0.0.0.0:4174",
        "http://[2001:db8::1]:4174",
    ] {
        assert!(endpoint(bad).is_err());
    }
}
