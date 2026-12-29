use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, SystemTime};

struct Server {
    child: Child,
    lines: Receiver<String>,
    id: u64,
    dir: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Server {
    fn start(preview: bool) -> Self {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("frustum-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("exports")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_frustum-mcp"));
        if !preview {
            command.arg("--no-preview");
        }
        let mut child = command
            .current_dir(&dir)
            .arg("--output-dir")
            .arg(dir.join("exports"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // A missing response must fail the test instead of hanging the suite.
        let out = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in out.lines() {
                if send.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            id: 0,
            dir,
        }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0", "id":self.id, "method":method, "params":params}));
        loop {
            let line = self.lines.recv_timeout(Duration::from_secs(10)).unwrap();
            let mut msg: Value = serde_json::from_str(&line).unwrap();
            if msg.get("id").is_none() && msg.get("method").is_some() {
                continue;
            }
            assert_eq!(msg["id"], self.id, "{line}");
            assert!(msg.get("result").is_some(), "{line}");
            return msg["result"].take();
        }
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        self.request("tools/call", json!({"name":name, "arguments":args}))
    }

    fn run(&mut self, name: &str, args: Value) -> Value {
        let mut response = self.call(name, args);
        assert_ne!(response["isError"], true, "{name}: {response}");
        response["structuredContent"].take()
    }
}

fn initialize(server: &mut Server) {
    let hello = server.request(
        "initialize",
        json!({
            "protocolVersion":"2025-11-25", "capabilities":{},
            "clientInfo":{"name":"smoke-test","version":"1"}
        }),
    );
    assert_eq!(hello["protocolVersion"], "2025-11-25");
    server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    let list = server.request("tools/list", json!({}));
    let mut names: Vec<_> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names.join(" "),
        concat!(
            "add_bricks create_model export_model get_model get_statistics ",
            "remove_bricks render_model undo update_bricks validate_model"
        )
    );
}

#[test]
fn inverted_inner_corner_seats_on_a_matching_corner_and_supports_the_lifted_cell() {
    let mut server = Server::start(false);
    initialize(&mut server);
    let stats = server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,0,0],"size":[2,2],"shape":"innerCorner","color":"#ff0000"},
            {"at":[0,4,0],"size":[2,2],"shape":"invertedInnerCorner","color":"#ff0000"},
            {"at":[0,8,0],"size":[1,1],"color":"#ff0000"}
        ]}),
    );
    assert_eq!(stats["byShape"]["invertedInnerCorner"], 1);
    let model = server.run("get_model", json!({"details":true}));
    assert_eq!(model["details"][1]["shape"], "invertedInnerCorner");
    assert_eq!(server.run("validate_model", json!({}))["valid"], true);
    check_outputs(&mut server, &model["blueprint"]["parts"]);
}

#[test]
fn edit_validate_render_and_export_over_stdio() {
    let mut server = Server::start(false);
    initialize(&mut server);
    server.run("create_model", json!({"name":"Test"}));
    server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,0,0],"size":[2,1],"color":"#ff0000"},
            {"at":[0,4,0],"size":[2,1],"color":"#ff0000"}
        ]}),
    );
    let stats = server.run("get_statistics", json!({}));
    assert_eq!(stats["name"], "Test");
    assert_eq!(stats["brickCount"], 2);
    assert_eq!(stats["uniqueDesigns"], 1);
    let original = server.run("get_model", json!({"details":true}));
    assert_eq!(original["details"][0]["size"], json!([2, 1]));
    let parts = &original["blueprint"]["parts"];
    let base = parts[0]["instanceId"].as_u64().unwrap();
    let top = parts[1]["instanceId"].as_u64().unwrap();
    assert_ne!(base, top);
    assert!(parts[0]["brickId"].is_string());
    assert_eq!(parts[0]["brickId"], parts[1]["brickId"]);
    assert_eq!(server.run("validate_model", json!({}))["valid"], true);

    // The bad second edit must leave the entire stack and undo history intact.
    let bad = server.call(
        "update_bricks",
        json!({"changes":[
            {"instanceId":base,"at":[1,0,0]}, {"instanceId":top,"size":[0,1]}
        ]}),
    );
    assert_eq!(bad["isError"], true);
    assert_eq!(server.run("get_model", json!({"details":true})), original);
    assert_eq!(server.run("get_statistics", json!({})), stats);
    server.run(
        "update_bricks",
        json!({"changes":[{"instanceId":top,"at":[5,4,0]}]}),
    );
    assert_eq!(
        server.run("validate_model", json!({}))["separated"],
        json!([top])
    );
    server.run("remove_bricks", json!({"instanceIds":[top]}));
    assert_eq!(server.run("get_statistics", json!({}))["brickCount"], 1);
    server.run("undo", json!({}));
    let moved = server.run("get_model", json!({"instanceIds":[top]}));
    assert_eq!(moved["blueprint"]["parts"][0]["at"], json!([5, 4, 0]));
    server.run("undo", json!({}));
    assert_eq!(
        server.run("get_model", json!({}))["blueprint"]["parts"],
        *parts
    );
    check_outputs(&mut server, parts);
}

fn check_outputs(server: &mut Server, parts: &Value) {
    let render = server.call(
        "render_model",
        json!({"width":160,"height":160,"yaw":25,"pitch":25}),
    );
    let image = render["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "image")
        .unwrap();
    assert_eq!(image["mimeType"], "image/png");
    let png = STANDARD.decode(image["data"].as_str().unwrap()).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    for format in ["json", "glb", "stl"] {
        let result = server.run("export_model", json!({"format":format,"name":"stack"}));
        let path = PathBuf::from(result["path"].as_str().unwrap());
        assert_eq!(
            path,
            server.dir.join("exports").join(format!("stack.{format}"))
        );
        let bytes = fs::read(path).unwrap();
        match format {
            "json" => assert_eq!(
                serde_json::from_slice::<Value>(&bytes).unwrap()["parts"],
                *parts
            ),
            "glb" => assert!(bytes.starts_with(b"glTF")),
            _ => {
                let triangles = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
                assert!(triangles > 0);
                assert_eq!(bytes.len(), 84 + 50 * triangles as usize);
            }
        }
    }
    let escaped = server.call("export_model", json!({"format":"json","name":"../escape"}));
    assert_eq!(escaped["isError"], true);
    assert!(!server.dir.join("escape.json").exists());
}

fn preview_get(url: &str, path: &str) -> (String, Vec<u8>) {
    let host = url.strip_prefix("http://").unwrap().trim_end_matches('/');
    assert!(host.starts_with("127.0.0.1:"));
    let mut socket = TcpStream::connect(host).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        socket,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    socket.read_to_end(&mut response).unwrap();
    let start = response.windows(4).position(|s| s == b"\r\n\r\n").unwrap();
    let body = response.split_off(start + 4);
    (String::from_utf8(response).unwrap().to_lowercase(), body)
}

#[test]
fn preview_and_exports_follow_the_same_revision() {
    let mut s = Server::start(true);
    initialize(&mut s);
    let initial = s.run("get_statistics", json!({}));
    let url = initial["previewUrl"].as_str().unwrap();
    assert!(preview_get(url, "/model.glb").0.contains("404"));
    s.run(
        "create_model",
        json!({"template":"maple","season":"autumn"}),
    );
    let state: Value = serde_json::from_slice(&preview_get(url, "/state.json").1).unwrap();
    assert_eq!(
        state,
        json!({"name":"Autumn maple","revision":1,"brickCount":415})
    );
    let (headers, data) = preview_get(url, "/model.glb");
    assert!(headers.contains("x-frustum-revision: 1"));
    let original = s.run("get_model", json!({}));
    let first = original["blueprint"]["parts"][0].clone();
    let page = s.run("get_model", json!({"limit":1}));
    assert_eq!(page["nextOffset"], 1);
    assert_eq!(page["blueprint"]["parts"], json!([first]));
    s.run(
        "update_bricks",
        json!({"changes":[{"instanceId":first["instanceId"],"direction":1,"color":"#0000FF"}]}),
    );
    let (headers, changed) = preview_get(url, "/model.glb");
    assert!(headers.contains("x-frustum-revision: 2"));
    assert_ne!(changed, data);
    let edited = s.run(
        "get_model",
        json!({"instanceIds":[first["instanceId"]],"details":true}),
    );
    assert_eq!(edited["details"][0]["size"], json!([1, 9]));
    assert_eq!(edited["details"][0]["color"], "#0000FF");
    s.run("create_model", json!({"blueprint":original["blueprint"]}));
    assert_eq!(preview_get(url, "/model.glb").1, data);
    let saved = s.run("export_model", json!({"format":"glb","name":"maple"}));
    assert_eq!(fs::read(saved["path"].as_str().unwrap()).unwrap(), data);
    let another = s.run("export_model", json!({"format":"glb","name":"maple"}));
    assert_ne!(saved["path"], another["path"]);
}
