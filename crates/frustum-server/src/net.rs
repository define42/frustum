//! HTTP and WebSocket transport. The bounded mailbox serializes world access
//! on one simulation thread. A watch channel coalesces missed frames for slow
//! sockets without losing a region update or blocking another player.
mod mcp;
mod oauth;
pub use mcp::{PreparedMcp, RemoteMcp};

use crate::game::{AdminReply, Command, Game};
use axum::{
    body::{to_bytes, Bytes},
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Request, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, MethodRouter},
    Json, Router,
};
use frustum_world::live::Operation;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot, watch, Mutex},
    time::{self, timeout, Instant},
};

type Task = Box<dyn FnOnce(&mut Game) + Send>;

// Acquire before polling the capture future so excess jobs never enter the
// simulation mailbox. Time spent waiting for the snapshot uses the same budget.
async fn screenshot<T: Send + 'static>(
    next_render: &Arc<Mutex<Instant>>,
    budget: Duration,
    capture: impl std::future::Future<Output = Result<T, String>>,
    render: impl FnOnce(T, std::time::Instant) -> Result<Value, String> + Send + 'static,
) -> Result<Value, String> {
    let mut slot = next_render
        .clone()
        .try_lock_owned()
        .map_err(|_| "Live renderer busy. Try again after the current screenshot")?;
    let deadline = Instant::now() + budget;
    time::timeout_at(deadline, async {
        let snapshot = capture.await?;
        // Back-to-back requests can saturate a small host even with one
        // worker. Give gameplay as much time as the last render consumed,
        // capped at half a second. Isolated screenshots start immediately.
        if *slot > Instant::now() {
            time::sleep_until(*slot).await;
        }
        // A timeout or cancelled request cannot release the slot while a
        // blocking worker is still running. It checks the same deadline.
        tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            let result = render(snapshot, deadline.into_std());
            let end = Instant::now();
            *slot = end + (end - start).min(Duration::from_millis(500));
            result
        })
        .await
        .map_err(|_| "Live render worker stopped")?
    })
    .await
    .unwrap_or_else(|_| Err("Live render timed out".into()))
}

struct Server {
    client_version: String,
    local_token: String,
    sender: mpsc::Sender<Task>,
    frames: watch::Receiver<u64>,
    next_render: Arc<Mutex<Instant>>,
}

impl Server {
    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Game) -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = oneshot::channel();
        self.sender
            .send(Box::new(move |game| {
                let _ = tx.send(f(game));
            }))
            .await
            .ok()?;
        rx.await.ok()
    }

    async fn admin(&self, op: Operation) -> Option<Result<Value, String>> {
        // Both HTTP MCP and the authenticated loopback client share this slot.
        if matches!(op, Operation::Render(_)) {
            let capture = async {
                let reply = self
                    .run(move |game| game.admin(op))
                    .await
                    .ok_or("Server stopping")??;
                let AdminReply::Render(snapshot) = reply else {
                    return Err("Missing render snapshot".into());
                };
                Ok(snapshot)
            };
            return Some(
                screenshot(
                    &self.next_render,
                    Duration::from_secs(3),
                    capture,
                    crate::screenshots::render,
                )
                .await,
            );
        }
        // Wait on the transport task so the simulation keeps ticking and other
        // players and editors can make progress during a walk.
        Some(match self.run(move |game| game.admin(op)).await? {
            Ok(AdminReply::Ready(value)) => Ok(value),
            Ok(AdminReply::Render(_)) => unreachable!("render handled above"),
            // Build potentially larger history replies off the simulation task.
            Ok(AdminReply::Performance(data)) => {
                serde_json::to_value(data).map_err(|e| e.to_string())
            }
            Ok(AdminReply::Walking(reply)) => reply
                .await
                .map_err(|_| "Walk interrupted. The player left or the world changed".into()),
            Err(error) => Err(error),
        })
    }
}

async fn simulate(
    mut game: Game,
    mut work: mpsc::Receiver<Task>,
    frames: watch::Sender<u64>,
    mut stop: oneshot::Receiver<()>,
) -> Result<(), String> {
    let mut clock = time::interval(Duration::from_secs_f64(frustum_world::DT));
    clock.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let mut trace = crate::benchmark::TickTrace::new();
    loop {
        tokio::select! {
            _ = &mut stop => break,
            deadline = clock.tick() => {
                let tick = game.step();
                trace.record(deadline);
                if tick.is_multiple_of(3) {
                    frames.send_replace(tick);
                }
            }
            item = work.recv() => match item {
                Some(job) => job(&mut game),
                None => break,
            },
        }
    }
    game.flush()
}

async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("termination signal");
        tokio::select! { _=term.recv()=>{}, _=tokio::signal::ctrl_c()=>{} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

fn page(html: impl Into<Bytes>) -> MethodRouter {
    let html = html.into();
    get(move || {
        let body = html.clone();
        async move {
            (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                body,
            )
        }
    })
}

pub async fn serve(
    listener: TcpListener,
    html: String,
    studio: Option<Vec<u8>>,
    client_version: String,
    local_token: String,
    remote: Option<RemoteMcp>,
    game: Game,
) -> Result<(), String> {
    let (sender, work) = mpsc::channel(128);
    let (frames, receiver) = watch::channel(0);
    let (stop, stopped) = oneshot::channel();
    let mut simulation = tokio::task::spawn_blocking(move || {
        tokio::runtime::Handle::current().block_on(simulate(game, work, frames, stopped))
    });
    let server = Arc::new(Server {
        client_version,
        local_token,
        sender,
        frames: receiver,
        next_render: Arc::new(Mutex::new(Instant::now())),
    });
    let mut app = Router::new()
        .route("/health", get(|| async { Json(json!({"ok":true})) }))
        .route("/clock", get(city_clock))
        .route("/ws", get(upgrade))
        .route("/api/live", post(live))
        .with_state(server.clone())
        .route("/", page(html));
    if let Some(studio) = studio {
        let studio = page(studio);
        app = app
            .route("/studio", studio.clone())
            .route("/studio/", studio);
    }
    if let Some(mcp) = remote {
        app = app.merge(mcp.router(server));
    }
    let result = tokio::select! {
        r=axum::serve(listener,app.into_make_service_with_connect_info::<std::net::SocketAddr>())=>r.map_err(|e|e.to_string()),
        _=shutdown()=>Ok(()),
        r=&mut simulation=>return r.map_err(|e|e.to_string())?,
    };
    let _ = stop.send(());
    simulation.await.map_err(|e| e.to_string())??;
    result
}

// Solar time is shared across servers and restarts, independent of simulation ticks.
async fn city_clock() -> impl IntoResponse {
    let ms = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_millis();
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"unixMs":ms})),
    )
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error":message}))).into_response()
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let (scheme, value) = values.next()?.to_str().ok()?.split_once(' ')?;
    (values.next().is_none() && scheme.eq_ignore_ascii_case("Bearer")).then_some(value)
}

fn authorized(headers: &HeaderMap, token: &str) -> bool {
    bearer(headers).is_some_and(|value| bool::from(value.as_bytes().ct_eq(token.as_bytes())))
}

async fn live(
    State(s): State<Arc<Server>>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    request: Request,
) -> Response {
    // The local MCP client sends a bearer token. This endpoint never accepts
    // browser requests or player session tokens.
    let headers = request.headers();
    if !peer.ip().is_loopback()
        || headers.contains_key(header::ORIGIN)
        || !authorized(headers, &s.local_token)
    {
        return error(
            StatusCode::UNAUTHORIZED,
            "Live editing requires the server token",
        );
    }
    // Whole-world imports can include a compiled pack as well as a saved world.
    let Ok(body) = to_bytes(request.into_body(), 16 * 1024 * 1024).await else {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "Live request exceeds 16 MiB");
    };
    let Ok(operation) = serde_json::from_slice::<Operation>(&body) else {
        return error(StatusCode::BAD_REQUEST, "Invalid live operation");
    };
    if !operation.is_transfer() && body.len() > 64 * 1024 {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "Live request exceeds 64 KiB");
    }
    let Some(result) = s.admin(operation).await else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Server stopping");
    };
    match result {
        Ok(result) => Json(result).into_response(),
        Err(e) if e.starts_with("Stale world revision") => error(StatusCode::CONFLICT, &e),
        Err(e) => error(StatusCode::UNPROCESSABLE_ENTITY, &e),
    }
}

async fn upgrade(
    State(s): State<Arc<Server>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN) {
        let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
        let source = origin.to_str().ok().and_then(|o| {
            o.strip_prefix("https://")
                .or_else(|| o.strip_prefix("http://"))
        });
        if host.is_none() || source != host {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    ws.max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |socket| connection(s, socket))
}

async fn write(socket: &mut WebSocket, msg: Message) -> bool {
    matches!(
        timeout(Duration::from_secs(5), socket.send(msg)).await,
        Ok(Ok(()))
    )
}

fn failure(e: &str) -> Message {
    Message::Text(json!({"type":"error","error":e}).to_string().into())
}

async fn connection(s: Arc<Server>, mut socket: WebSocket) {
    let Ok(Some(Ok(Message::Text(msg)))) = timeout(Duration::from_secs(5), socket.recv()).await
    else {
        return;
    };
    let Ok(Command::Join { token, reconnect }) = serde_json::from_str(&msg) else {
        write(&mut socket, failure("Expected join")).await;
        return;
    };
    let (id, token) = match s.run(move |game| game.join(token, reconnect)).await {
        None => return,
        Some(Ok(joined)) => joined,
        Some(Err(e)) => {
            write(&mut socket, failure(&e)).await;
            return;
        }
    };
    let welcome = json!({
        "type":"welcome", "id":id, "token":token, "clientVersion":s.client_version,
        "performanceIntervalMs":crate::performance::INTERVAL_MS, "performanceDetails":true,
        "performanceGpu":true, "supportsLook":true,
        "miningReach":frustum_world::MINING_REACH, "miningCooldownTicks":crate::game::MINE_TICKS
    });
    if write(&mut socket, Message::Text(welcome.to_string().into())).await {
        connected(&s, &mut socket, id).await;
    }
    let _ = s.run(move |game| game.leave(id)).await;
}

async fn connected(s: &Server, socket: &mut WebSocket, id: u32) {
    let mut frames = s.frames.clone();
    let mut last = None;
    let mut window = Instant::now();
    let mut received = window;
    let mut count = 0;
    let mut ping = time::interval(Duration::from_secs(15));
    ping.tick().await;
    loop {
        let outgoing = tokio::select! {
            frame = frames.changed() => {
                if frame.is_err() { break; }
                let Some((msg, key)) = s.run(move |game| game.snapshot(id, last)).await else {
                    break;
                };
                last = Some(key);
                Message::Text(msg.into())
            }
            _ = ping.tick() => {
                if received.elapsed() >= Duration::from_secs(45) { break; }
                Message::Ping(Bytes::new())
            }
            msg = socket.recv() => {
                received = Instant::now();
                if window.elapsed() >= Duration::from_secs(1) {
                    window = received;
                    count = 0;
                }
                count += 1;
                if count > 180 { break; }
                match msg {
                    Some(Ok(Message::Text(data))) => match serde_json::from_str(&data) {
                        Ok(action) => match s.run(move |game| game.play(id, action)).await {
                            Some(Ok(None)) => continue,
                            Some(Ok(Some(reply))) => Message::Text(reply.to_string().into()),
                            Some(Err(e)) => failure(&e),
                            None => break,
                        },
                        Err(_) => failure("Invalid command"),
                    },
                    Some(Ok(Message::Pong(_) | Message::Ping(_))) => continue,
                    _ => break,
                }
            }
        };
        if !write(socket, outgoing).await {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn timed_out_render_owns_slot_until_worker_stops() {
        let slots = Arc::new(Mutex::new(Instant::now()));
        let (release, worker) = std::sync::mpsc::channel();
        let slow = screenshot(
            &slots,
            Duration::from_millis(30),
            async { Ok(()) },
            move |(), _| {
                let _ = worker.recv_timeout(Duration::from_secs(5));
                Ok(Value::Null)
            },
        );
        assert!(slow.await.unwrap_err().contains("timed out"));
        let retry = || {
            screenshot(&slots, Duration::from_secs(1), async { Ok(()) }, |(), _| {
                Ok(Value::Null)
            })
        };
        assert!(retry().await.unwrap_err().contains("busy"));
        release.send(()).unwrap();
        let earliest = *timeout(Duration::from_secs(2), slots.lock()).await.unwrap();
        assert_eq!(retry().await.unwrap(), Value::Null);
        assert!(Instant::now() >= earliest);
    }

    #[tokio::test]
    async fn deadline_includes_snapshot_wait() {
        let slots = Arc::new(Mutex::new(Instant::now()));
        let result = screenshot(
            &slots,
            Duration::from_millis(5),
            std::future::pending(),
            |(): (), _| unreachable!(),
        )
        .await;
        assert!(result.unwrap_err().contains("timed out"));
        assert!(slots.try_lock().is_ok());
    }
}
