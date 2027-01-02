//! Exercise the wire protocol with the actual binary, pack and SQLite store.
use frustum_content::Registry;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn send(ws: &mut Socket, msg: Value) {
    ws.send(msg.to_string().into()).await.unwrap();
}

async fn until(ws: &mut Socket, accept: impl Fn(&Value) -> bool) -> Value {
    timeout(Duration::from_secs(5), async {
        while let Some(message) = ws.next().await {
            let message = message.unwrap();
            if message.is_text() {
                let v: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                if accept(&v) {
                    return v;
                }
                assert_eq!(v["type"], "snapshot", "unexpected reply: {}", v["error"]);
            }
        }
        panic!("server closed the socket");
    })
    .await
    .expect("timed out waiting for server reply")
}

async fn join(url: &str, token: Option<&Value>) -> (Socket, Value, Value) {
    let (mut ws, _) = connect_async(url).await.unwrap();
    let mut request = json!({"type":"join"});
    if let Some(token) = token {
        request["token"] = token.clone();
    }
    send(&mut ws, request).await;
    let welcome = until(&mut ws, |_| true).await;
    assert_eq!(welcome["type"], "welcome");
    assert_eq!(welcome["clientVersion"], "1700000000000-0123456789abcdef");
    assert!(!welcome["id"].is_null());
    let token = welcome["token"].as_str().unwrap();
    assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()));
    let first = until(&mut ws, |_| true).await;
    assert_eq!(first["type"], "snapshot");
    assert_eq!(first["revision"], 1);
    assert_eq!(first["changes"]["seed"], 42);
    assert!(!first["changes"]["edits"].as_array().unwrap().is_empty());
    assert!(!first.to_string().contains(token));
    (ws, welcome, first)
}

fn player<'a>(snapshot: &'a Value, id: &Value) -> Option<&'a Value> {
    snapshot["players"]
        .as_array()?
        .iter()
        .find(|p| p["id"] == *id)
}

fn server_command(dir: &Path) -> Command {
    let world = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world");
    let assets = dir.join("assets");
    fs::create_dir(&assets).unwrap();
    fs::write(
        assets.join("index.html"),
        r#"<html lang="en"><head><meta name="frustum-version" content="1700000000000-0123456789abcdef"></head><body>data-multiplayer</body></html>"#,
    )
    .unwrap();
    let pack = Registry::load(world.join("content"))
        .unwrap()
        .compile()
        .unwrap();
    fs::write(assets.join("world.frcp"), pack).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_frustum-server"));
    command
        .env_remove("FRUSTUM_MCP_TOKEN")
        .env_remove("FRUSTUM_OAUTH_SIGNING_KEY")
        .current_dir(dir)
        .args(["--db", "game.sqlite", "--token-file", "admin.token"])
        .arg("--assets")
        .arg(assets)
        .arg("--world")
        .arg(world.join("harbor.json"))
        .args(["--spawn", "4", "36"]);
    command
}

async fn startup_error(dir: &Path, content: &Path) -> String {
    let mut server = Server(
        server_command(dir)
            .env("FRUSTUM_MCP_TOKEN", "test-token")
            .args(["--bind", "127.0.0.1:0", "--mcp-content"])
            .arg(content)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    timeout(Duration::from_secs(10), async {
        while server.0.try_wait().unwrap().is_none() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("server unexpectedly kept running");
    assert!(!server.0.wait().unwrap().success());
    std::io::read_to_string(server.0.stderr.take().unwrap()).unwrap()
}

#[tokio::test]
async fn rejected_database_does_not_seed_remote_content() {
    let dir = tempfile::tempdir().unwrap();
    let world = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world");
    let db = rusqlite::Connection::open(dir.path().join("game.sqlite")).unwrap();
    db.execute_batch("PRAGMA user_version=999").unwrap();
    drop(db);
    let error = startup_error(dir.path(), &world.join("content")).await;
    assert!(error.contains("unsupported schema version"), "{error}");
    assert!(!dir.path().join("mcp/content-v13").exists());
}

#[tokio::test]
async fn rejected_remote_library_does_not_initialize_the_world() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("source/bricks")).unwrap();
    fs::write(dir.path().join("source/bricks/clay.json"), "{}").unwrap();
    let error = startup_error(dir.path(), Path::new("source")).await;
    assert!(error.contains("clay.json"), "{error}");
    assert!(!dir.path().join("game.sqlite").exists());
    assert!(!dir.path().join("mcp/content-v13").exists());
}

#[tokio::test]
async fn movement_regions_and_reconnect_are_authoritative() {
    let dir = tempfile::tempdir().unwrap();

    let (_server, url) = start_server(server_command(dir.path())).await;
    let (mut a, alice, first) = join(&url, None).await;
    let (mut b, bob, second) = join(&url, None).await;
    let id = &alice["id"];
    assert_ne!(*id, bob["id"]);
    assert!(alice["token"] != bob["token"]);
    assert_eq!(first["online"], 1);
    assert_eq!(second["online"], 2);
    let start = &player(&first, id).unwrap()["position"];
    assert_eq!(*start, json!([4., 10. / 3., 36.]));
    assert_eq!(player(&second, id).unwrap()["position"], *start);
    assert!(!second
        .to_string()
        .contains(alice["token"].as_str().unwrap()));

    // A view change filters players and edits while preserving the online count.
    for chunk in [[-5000, -9000], [0, 0]] {
        send(&mut b, json!({"type":"view","chunk":chunk,"radius":2})).await;
        let s = until(&mut b, |s| s["center"] == json!(chunk)).await;
        assert_eq!(s["online"], 2);
        assert_eq!(s["radius"], 2);
        let near = chunk == [0, 0];
        assert_eq!(player(&s, id).is_some(), near);
        assert_eq!(!s["changes"]["edits"].as_array().unwrap().is_empty(), near);
    }

    let input = json!({"type":"input","movement":[-1,0],"sprint":false,"jump":false});
    let mut spoof = input.clone();
    spoof["position"] = json!([-5000, 0, 20]);
    send(&mut a, spoof).await;
    let error = until(&mut a, |s| s["type"] == "error").await;
    assert!(error["error"].is_string());
    let unchanged = until(&mut a, |s| s["type"] == "snapshot").await;
    assert_eq!(player(&unchanged, id).unwrap()["position"], *start);

    // One finite input on a long flat street. Observe motion and input expiry
    // through the other client instead of sleeping for a fixed snapshot count.
    send(&mut a, input).await;
    let moving = until(&mut b, |s| {
        player(s, id).is_some_and(|p| p["velocity"][0].as_f64().unwrap() < -1.)
    })
    .await;
    assert!(moving.get("changes").is_none());
    let stopped = until(&mut b, |s| {
        player(s, id).is_some_and(|p| p["velocity"][0].as_f64() == Some(0.))
    })
    .await;
    let position = &player(&stopped, id).unwrap()["position"];
    let travel = start[0].as_f64().unwrap() - position[0].as_f64().unwrap();
    assert!((7.0..10.0).contains(&travel), "unexpected travel: {travel}");
    assert!(stopped["tick"].as_u64().unwrap() > moving["tick"].as_u64().unwrap());

    a.close(None).await.unwrap();
    let alone = until(&mut b, |s| s["online"] == 1).await;
    assert!(player(&alone, id).is_none());
    let (_reconnected, welcome, resumed) = join(&url, Some(&alice["token"])).await;
    assert_eq!(resumed["online"], 2);
    assert_eq!(
        player(&resumed, &welcome["id"]).unwrap()["position"],
        *position
    );
}

async fn start_server(mut command: Command) -> (Server, String) {
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut server = Server(command.arg("--bind").arg(addr.to_string()).spawn().unwrap());
    timeout(Duration::from_secs(10), async {
        while TcpStream::connect(addr).await.is_err() {
            assert!(
                server.0.try_wait().unwrap().is_none(),
                "server failed to start"
            );
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("server startup timed out");

    (server, format!("ws://{addr}/ws"))
}

#[tokio::test]
async fn mining_is_private_to_the_sender_and_published_in_both_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let mut command = server_command(dir.path());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/harbor.json");
    let mut save: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    save["buildings"] = json!([]);
    save["edits"] = json!([
        {"plot":[0,4],"elevation":19},{"plot":[1,4],"elevation":19},
        {"plot":[0,5],"elevation":19},{"plot":[-1,5],"elevation":19},
        {"plot":[0,6],"elevation":19},{"plot":[1,6],"elevation":19},
        {"plot":[2,5],"elevation":19},
        {"plot":[1,5],"column":{"top":32760,"water":[{"bottom":32760,"top":32767}]}}
    ]);
    fs::write(dir.path().join("mine.json"), save.to_string()).unwrap();
    command.args(["--world", "mine.json"]);
    let (_server, url) = start_server(command).await;
    let (mut a, welcome, _) = join(&url, None).await;
    let (mut b, _, _) = join(&url, None).await;
    assert_eq!(welcome["miningCooldownTicks"], 15);
    let request = json!({"type":"mine","x":7,"y":32766,"z":41});
    let mut spoof = request.clone();
    spoof["revision"] = 1.into();
    send(&mut a, spoof).await;
    assert_eq!(
        until(&mut a, |s| s["type"] == "error").await["error"],
        "Invalid command"
    );
    send(&mut a, request.clone()).await;
    let ack = until(&mut a, |s| s["type"] == "mineAck").await;
    assert_eq!(ack["revision"], 2);
    assert_eq!(ack["removedQuads"], 1);
    for socket in [&mut a, &mut b] {
        let snapshot = until(socket, |s| s["revision"] == 2).await;
        assert_eq!(snapshot["type"], "snapshot");
        assert_eq!(snapshot["changes"]["mined"][0]["section"], 341);
        // A slow socket might see both the cut and first water step at once.
        let flooded = |s: &Value| {
            s["flow"]
                .as_array()
                .is_some_and(|spans| spans.contains(&json!([6, 32766, 40, 32767])))
        };
        if !flooded(&snapshot) {
            let water = until(socket, flooded).await;
            assert_eq!(water["revision"], 2);
            assert!(water.get("changes").is_none());
        }
    }
    send(&mut b, request).await;
    let rejected = until(&mut b, |s| s["type"] == "error").await;
    assert_eq!(rejected["error"], "Mining target is empty");
    let snapshot = until(&mut b, |s| s["type"] == "snapshot").await;
    assert_eq!(snapshot["revision"], 2);
}

/// Local load check, timed separately from ordinary protocol tests.
/// cargo test -p frustum-server --test multiplayer concurrent_mining -- --ignored --nocapture
#[tokio::test]
#[ignore = "opens 32 simultaneous WebSocket sessions"]
async fn concurrent_mining() {
    use futures_util::future::join_all;
    const N: usize = 32;
    let dir = tempfile::tempdir().unwrap();
    let mut command = server_command(dir.path());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/world/harbor.json");
    let mut save: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    save["buildings"] = json!([]);
    save["edits"] = Value::Array(
        (0..N)
            .flat_map(|x| (3..=5).map(move |z| json!({"plot":[x,z],"elevation":19})))
            .collect(),
    );
    fs::write(dir.path().join("mine.json"), save.to_string()).unwrap();
    command.args(["--world", "mine.json"]);
    let (_server, url) = start_server(command).await;
    // TCP can accept connections before the SQLite schema is ready.
    // Wait for the application to complete a WebSocket handshake.
    let (mut probe, _) = connect_async(&url).await.unwrap();
    probe.close(None).await.unwrap();
    // Seed only the disposable database, so each player starts on a safe
    // plot with a dedicated south target and a contested north target.
    let db = rusqlite::Connection::open(dir.path().join("game.sqlite")).unwrap();
    let mut sockets = Vec::new();
    for i in 0..N {
        let token = format!("{:064x}", i + 1);
        let x = i * 8 + 4;
        db.execute(
            "INSERT INTO players(token,x,y,z,sx,sy,sz) VALUES(?1,?2,?3,36,?2,?3,36)",
            rusqlite::params![token, x, 19. / 3.],
        )
        .unwrap();
        let (ws, welcome, first) = join(&url, Some(&json!(token))).await;
        assert_eq!(
            player(&first, &welcome["id"]).unwrap()["position"][0].as_f64(),
            Some(x as f64)
        );
        sockets.push(ws);
    }
    let mut revision = 1;
    for round in 0..4 {
        let race = round == 3;
        let y = if race { 32766 } else { 32766 - round };
        let z = if race { 30 } else { 41 };
        sleep(Duration::from_millis(350)).await;
        let start = std::time::Instant::now();
        let replies = join_all(sockets.iter_mut().enumerate().map(|(i, ws)| async move {
            let x = if race { i / 2 * 16 + 6 } else { i * 8 + 4 };
            send(ws, json!({"type":"mine","x":x,"y":y,"z":z})).await;
            let response = until(ws, |s| s["type"] == "mineAck" || s["type"] == "error").await;
            (response, start.elapsed())
        }))
        .await;
        let mut times = Vec::new();
        let mut commits = Vec::new();
        for (msg, time) in replies {
            times.push(time);
            if msg["type"] == "mineAck" {
                assert_eq!(msg["removedQuads"], 1);
                commits.push(msg["revision"].as_u64().unwrap());
            } else {
                assert!(race && msg["error"] == "Mining target is empty", "{msg}");
            }
        }
        let count = if race { N / 2 } else { N };
        commits.sort_unstable();
        assert_eq!(
            commits,
            (revision + 1..=revision + count as u64).collect::<Vec<_>>()
        );
        revision += count as u64;
        join_all(
            sockets
                .iter_mut()
                .map(|ws| until(ws, |s| s["revision"] == revision)),
        )
        .await;
        times.sort_unstable();
        eprintln!(
            "round {round}, {count} commits, reply p50 {:?}, p95 {:?}, all snapshots {:?}",
            times[15],
            times[30],
            start.elapsed()
        );
    }
    assert_eq!(
        db.query_row("SELECT revision FROM world_revision", [], |row| row
            .get::<_, u64>(0))
            .unwrap(),
        revision
    );
}
