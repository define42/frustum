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
        Self::configured(preview, false)
    }

    fn configured(preview: bool, content: bool) -> Self {
        Self::launch(preview, content, |_, _| {})
    }

    fn launch(
        preview: bool,
        content: bool,
        configure: impl FnOnce(&mut Command, &std::path::Path),
    ) -> Self {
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
        if content {
            command.arg("--content-dir").arg(dir.join("content"));
        }
        configure(&mut command, &dir);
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

fn handshake(server: &mut Server) -> Value {
    let hello = server.request(
        "initialize",
        json!({
            "protocolVersion":"2025-11-25", "capabilities":{},
            "clientInfo":{"name":"smoke-test","version":"1"}
        }),
    );
    assert_eq!(hello["protocolVersion"], "2025-11-25");
    server.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    server.request("tools/list", json!({}))
}

fn initialize(server: &mut Server) {
    let list = handshake(server);
    let mut names: Vec<_> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names.join(" "),
        [
            "add_bricks",
            "add_minifigure",
            "analyze_support",
            "create_group",
            "create_model",
            "duplicate_group",
            "export_model",
            "fill_region",
            "find_placements",
            "generate_arch",
            "generate_assembly",
            "generate_dome",
            "generate_stairs",
            "generate_tower",
            "generate_wall",
            "get_available_studs",
            "get_inventory",
            "get_minifigure",
            "get_model",
            "get_neighbors",
            "get_statistics",
            "highlight_bricks",
            "insert_prefab",
            "insert_saved_prefab",
            "list_poses",
            "list_prefabs",
            "measure",
            "mirror_group",
            "optimize_bricks",
            "pick_brick",
            "pose_minifigure",
            "preview_edits",
            "remove_bricks",
            "render_layers",
            "render_model",
            "render_section",
            "render_views",
            "repeat_group",
            "restore_checkpoint",
            "save_checkpoint",
            "save_prefab",
            "simulate_gravity",
            "suggest_bricks",
            "undo",
            "update_bricks",
            "validate_model",
            "validate_route",
        ]
        .join(" ")
    );
}

#[test]
fn omitted_material_codes_and_figures_do_not_advertise_null_defaults() {
    let list = handshake(&mut Server::start(false));
    let tools = list["tools"].as_array().unwrap();
    let schema = |name: &str| &tools.iter().find(|t| t["name"] == name).unwrap()["inputSchema"];
    // Schema-driven clients may send defaults verbatim. Omitted patch
    // fields keep the current value, while explicit nulls are rejected.
    for (name, path) in [
        ("add_bricks", "/$defs/NewBrick"),
        ("update_bricks", "/$defs/Change"),
        ("find_placements", ""),
        ("validate_route", ""),
    ] {
        let figure = &schema(name).pointer(path).unwrap()["properties"]["figure"];
        assert!(
            figure.is_object() && figure.get("default").is_none(),
            "{name}: {figure}"
        );
    }
    let material = &schema("update_bricks")["$defs"]["Material"];
    assert!(material.get("required").is_none());
    for key in [
        "roughness",
        "iorCode",
        "metalness",
        "transmission",
        "opacity",
        "emission",
    ] {
        let field = &material["properties"][key];
        assert_eq!(field["type"], "integer");
        assert!(field.get("default").is_none(), "{key}: {field}");
    }
}

#[test]
fn saved_wall_prefab_can_be_reused_in_a_new_session() {
    let mut first = Server::start(false);
    initialize(&mut first);
    let wall = first.run(
        "generate_wall",
        json!({"name":"wall","at":[3,0,2],"width":6,"height":8,"brickLength":4}),
    );
    let saved = first.run("save_prefab", json!({"group":"wall","name":"parapet"}));
    assert_eq!(saved["prefab"], "parapet");
    first.run("export_model", json!({"format":"json","name":"scene"}));

    // Each test server owns a fresh directory. Transfer only its on-disk exports.
    let mut second = Server::start(false);
    for file in fs::read_dir(first.dir.join("exports")).unwrap() {
        let file = file.unwrap();
        let destination = second.dir.join("exports").join(file.file_name());
        fs::copy(file.path(), destination).unwrap();
    }
    drop(first);
    initialize(&mut second);
    let library = second.run("list_prefabs", json!({}));
    assert_eq!(library["prefabs"], json!(["parapet"]));
    let inserted = second.run(
        "insert_saved_prefab",
        json!({"prefab":library["prefabs"][0],"name":"west","at":[-8,0,4]}),
    );
    assert_eq!(inserted["group"], "west");
    assert_eq!(inserted["brickCount"], wall["brickCount"]);
    let model = second.run("get_model", json!({}));
    assert_eq!(model["blueprint"]["parts"][0]["at"], json!([-8, 0, 4]));
    assert_eq!(second.run("validate_model", json!({}))["valid"], true);
}

#[test]
fn inverted_inner_corner_seats_on_a_matching_corner_and_supports_the_lifted_cell() {
    let mut server = Server::start(false);
    initialize(&mut server);
    server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,0,0],"size":[2,2],"shape":"innerCorner","color":"#ff0000"},
            {"at":[0,8,0],"size":[1,1],"color":"#ff0000"}
        ]}),
    );
    let matches = server.run(
        "find_placements",
        json!({"size":[2,2],"shape":"invertedInnerCorner","layer":4,"limit":1}),
    );
    assert_eq!(
        matches["placements"],
        json!([{"at":[0,4,0],"supportCount":3,"aboveCount":1}])
    );
    let stats = server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,4,0],"size":[2,2],"shape":"invertedInnerCorner","color":"#ff0000"}
        ]}),
    );
    assert_eq!(stats["byShape"]["invertedInnerCorner"], 1);
    let links = server.run(
        "get_neighbors",
        json!({"instanceId":stats["instanceIds"][0]}),
    );
    assert_eq!(links["below"][0]["studCount"], 3);
    assert_eq!(links["above"][0]["studCount"], 1);
    let free = server.run("get_available_studs", json!({"layer":8}));
    assert_eq!(free["total"], 3);
    assert_eq!(
        server.run("analyze_support", json!({}))["supportedCount"],
        3
    );
    let model = server.run("get_model", json!({"details":true}));
    assert_eq!(model["details"][1]["shape"], "invertedInnerCorner");
    assert_eq!(server.run("validate_model", json!({}))["valid"], true);
    check_outputs(&mut server, &model["blueprint"]["parts"]);
}

#[test]
fn adjacent_ridge_tiles_seat_on_every_cell_and_keep_their_separate_peaks() {
    let mut server = Server::start(false);
    initialize(&mut server);
    let stats = server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,0,0],"size":[5,3],"color":"#ff0000"},
            {"at":[0,4,0],"size":[2,3],"shape":"ridgeTile","direction":1,"color":"#ff0000"},
            {"at":[2,4,0],"size":[2,3],"shape":"ridgeTile","direction":1,"color":"#ff0000"},
            {"at":[4,4,0],"size":[1,3],"shape":"tile","color":"#ff0000"}
        ]}),
    );
    assert_eq!(stats["byShape"]["ridgeTile"], 2);
    for i in [1, 2] {
        let links = server.run(
            "get_neighbors",
            json!({"instanceId":stats["instanceIds"][i]}),
        );
        assert_eq!(links["below"][0]["studCount"], 6);
    }
    assert_eq!(server.run("get_available_studs", json!({}))["total"], 0);
    assert_eq!(server.run("validate_model", json!({}))["valid"], true);
    let plan = server.run("optimize_bricks", json!({"apply":true}));
    assert_eq!(plan["savedCount"], 0);
    let model = server.run("get_model", json!({"details":true}));
    assert_eq!(model["details"][1]["shape"], "ridgeTile");
    check_outputs(&mut server, &model["blueprint"]["parts"]);
}

#[test]
fn round_column_connects_on_five_studs_and_exports() {
    let mut server = Server::start(false);
    initialize(&mut server);
    let column = json!({"at":[0,0,0],"size":[3,3],"shape":"roundBrick","color":"#ff0000"});
    let stats = server.run("add_bricks", json!({"bricks":[column]}));
    assert_eq!(stats["byShape"]["roundBrick"], 1);
    let free = server.run("get_available_studs", json!({}));
    let positions: Vec<_> = free["studs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["at"])
        .collect();
    assert_eq!(
        json!(positions),
        json!([[0, 4, 1], [1, 4, 0], [1, 4, 1], [1, 4, 2], [2, 4, 1]])
    );
    let matches = server.run(
        "find_placements",
        json!({"size":[3,3],"shape":"roundBrick","height":"quad","limit":1}),
    );
    assert_eq!(
        matches["placements"],
        json!([{"at":[0,4,0],"supportCount":5,"aboveCount":0}])
    );
    let stats = server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,4,0],"size":[3,3],"shape":"roundBrick","height":"quad","color":"#ff0000"}
        ]}),
    );
    let links = server.run(
        "get_neighbors",
        json!({"instanceId":stats["instanceIds"][0]}),
    );
    assert_eq!(links["below"][0]["studCount"], 5);
    assert_eq!(server.run("validate_model", json!({}))["valid"], true);
    let model = server.run("get_model", json!({"details":true}));
    assert_eq!(model["details"][1]["shape"], "roundBrick");
    check_outputs(&mut server, &model["blueprint"]["parts"]);
}

#[test]
fn round_brick_settles_on_a_fully_studded_plate_without_gripping_at_the_rim() {
    let mut server = Server::start(false);
    initialize(&mut server);
    server.run(
        "add_bricks",
        json!({"bricks":[{"at":[0,0,0],"size":[9,9],"height":"quad","color":"#555555"}]}),
    );
    let result = server.run(
        "find_placements",
        json!({"size":[3,3],"shape":"roundBrick","at":[4,1,4]}),
    );
    assert!(result["placements"]
        .as_array()
        .unwrap()
        .contains(&json!({"at":[3,1,3],"supportCount":5,"aboveCount":0})));
    let added = server.run(
        "add_bricks",
        json!({"bricks":[{"at":[3,6,3],"size":[3,3],"shape":"roundBrick","color":"#ff0000"}]}),
    );
    let id = &added["instanceIds"][0];
    let settled = server.run("simulate_gravity", json!({}));
    assert_eq!(settled["changes"], json!([{"instanceId":id,"at":[3,1,3]}]));
    server.run("update_bricks", json!({"changes":settled["changes"]}));
    assert_eq!(server.run("validate_model", json!({}))["valid"], true);
    let links = server.run("get_neighbors", json!({"instanceId":id}));
    assert_eq!(links["below"][0]["studCount"], 5);
    assert_eq!(
        server.run("analyze_support", json!({}))["supportedCount"],
        2
    );

    // At 2 × 2 all four cutouts are open. Nothing joins the two pieces.
    server.run(
        "update_bricks",
        json!({"changes":[{"instanceId":id,"size":[2,2]}]}),
    );
    let report = server.run("validate_model", json!({}));
    assert_eq!(report["collisions"], json!([]));
    assert_eq!(report["connectedComponents"], 2);
    let support = server.run("analyze_support", json!({}));
    assert_eq!(support["unsupportedInstanceIds"], json!([id]));
    assert_eq!(server.run("simulate_gravity", json!({}))["moveCount"], 0);
}

#[test]
fn full_arch_bridges_a_studded_base_while_the_quad_needs_clearance() {
    let mut server = Server::start(false);
    initialize(&mut server);
    server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[-1,0,0],"size":[5,2],"color":"#ff0000"}
        ]}),
    );
    let mut query = json!({"size":[4,1],"shape":"archBrick","at":[0,4,0],"limit":1});
    let full = server.run("find_placements", query.clone());
    assert_eq!(
        full["placements"],
        json!([{"at":[0,4,0],"supportCount":2,"aboveCount":0}])
    );
    query["height"] = json!("quad");
    assert_eq!(
        server.run("find_placements", query)["placements"],
        json!([])
    );
    let stats = server.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,4,0],"size":[4,1],"shape":"archBrick","color":"#E5AD52"},
            {"at":[0,4,1],"size":[4,1],"shape":"archBrick","color":"#E5AD52"}
        ]}),
    );
    assert_eq!(stats["byShape"]["archBrick"], 2);
    let links = server.run(
        "get_neighbors",
        json!({"instanceId":stats["instanceIds"][0]}),
    );
    assert_eq!(links["below"][0]["studCount"], 2);
    assert_eq!(
        server.run("get_available_studs", json!({"layer":8}))["total"],
        8
    );
    assert_eq!(server.run("validate_model", json!({}))["valid"], true);
    assert_eq!(
        server.run("optimize_bricks", json!({"apply":true}))["savedCount"],
        0
    );
    let model = server.run("get_model", json!({"details":true}));
    assert_eq!(model["details"][1]["shape"], "archBrick");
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

#[test]
fn packed_designs_and_material_edits_round_trip_through_json_and_glb() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let glass = "0x17600703FFFF2061";
    let gold = "0x17301003FD407061";
    let finish =
        json!({"roughness":15,"metalness":0,"iorCode":7,"transmission":5,"opacity":4,"emission":7});
    let added = s.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[0,0,0],"brickId":glass},
            {"at":[2,0,0],"brickId":gold},
            {"at":[4,0,0],"size":[2,4],"color":"#FFFFFF","material":finish}
        ]}),
    );
    assert_eq!(added["uniqueDesigns"], 3);
    let get = |s: &mut Server| s.run("get_model", json!({"details":true}));
    let original = get(&mut s);
    let details = &original["details"];
    assert_eq!(
        details[0]["material"],
        json!({
            "roughness":2,"metalness":0,"iorCode":6,"transmission":7,"opacity":7,"emission":0
        })
    );
    assert_eq!(details[1]["brickId"], gold);
    assert_eq!(details[2]["material"], finish);
    assert_eq!(details[2]["brickId"], "0x14770503FFFFF061");
    let placements = s.run("find_placements", json!({"brickId":glass,"at":[0,4,0]}));
    assert_eq!(placements["placements"][0]["supportCount"], 8);
    let changes = json!({"changes":[
        {"instanceId":1,"material":{"roughness":12},"direction":1},
        {"instanceId":2,"brickId":glass}
    ]});
    s.run(
        "preview_edits",
        json!({"update":changes,"camera":{"width":96,"height":64}}),
    );
    assert_eq!(get(&mut s), original);
    s.run("update_bricks", changes);
    let modified = get(&mut s);
    assert_eq!(modified["details"][0]["brickId"], "0x17602703FFFFC061");
    assert_eq!(modified["details"][1]["brickId"], glass);
    s.run("undo", json!({}));
    assert_eq!(get(&mut s)["blueprint"], original["blueprint"]);

    let export = |s: &mut Server, format: &str| {
        let saved = s.run("export_model", json!({"format":format}));
        fs::read(saved["path"].as_str().unwrap()).unwrap()
    };
    let blueprint: Value = serde_json::from_slice(&export(&mut s, "json")).unwrap();
    assert_eq!(blueprint, original["blueprint"]);
    let bytes = export(&mut s, "glb");
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let gltf: Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
    for (i, node) in gltf["nodes"].as_array().unwrap().iter().enumerate() {
        assert_eq!(node["extras"]["brickId"], details[i]["brickId"]);
        assert_eq!(node["extras"]["instanceId"], details[i]["instanceId"]);
    }
    let surface = |i: usize| {
        let mesh = gltf["nodes"][i]["mesh"].as_u64().unwrap() as usize;
        let material = gltf["meshes"][mesh]["primitives"][0]["material"]
            .as_u64()
            .unwrap() as usize;
        &gltf["materials"][material]
    };
    assert_eq!(
        surface(0)["extensions"]["KHR_materials_transmission"]["transmissionFactor"],
        1.0
    );
    assert_eq!(surface(1)["pbrMetallicRoughness"]["metallicFactor"], 1);
    assert_eq!(surface(2)["alphaMode"], "BLEND");
    assert_eq!(
        surface(2)["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"],
        2.0
    );
    s.run("create_model", json!({"blueprint":blueprint}));
    assert_eq!(get(&mut s)["details"], *details);
    assert_eq!(export(&mut s, "glb"), bytes);

    // Resolved IDs provide their own palette, even when a named swatch
    // elsewhere in the blueprint happens to look like a different RGB.
    let mut minimal = blueprint;
    minimal.as_object_mut().unwrap().remove("palette");
    s.run("create_model", json!({"blueprint":minimal}));
    assert_eq!(export(&mut s, "glb"), bytes);
    minimal["palette"] = json!([{"name":"#FFFFFF","rgb":"#000000"}]);
    s.run("create_model", json!({"blueprint":minimal}));
    assert_eq!(get(&mut s)["details"], *details);
    let restored = get(&mut s)["blueprint"].clone();
    s.run("create_model", json!({"blueprint":restored}));
    assert_eq!(get(&mut s)["details"], *details);
    // Reusing the decoded fields must also retain the exact ID even if the
    // imported palette has a black swatch named "#FFFFFF".
    let mut copy = details[0].clone();
    copy.as_object_mut().unwrap().remove("brickId");
    copy.as_object_mut().unwrap().remove("instanceId");
    copy["at"] = json!([6, 0, 0]);
    s.run("add_bricks", json!({"bricks":[copy]}));
    assert_eq!(get(&mut s)["details"][3]["brickId"], glass);
}

#[test]
fn invalid_designs_and_materials_leave_the_batch_unchanged() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let glass = "0x17600703FFFF2061";
    s.run(
        "add_bricks",
        json!({"bricks":[{"at":[0,0,0],"brickId":glass}]}),
    );
    let before = s.run("get_model", json!({}));
    for bad in [
        json!({"brickId":"0x1234"}),
        json!({"brickId":"0x27600703FFFF2061"}),
        json!({"brickId":"0x17600703FFFF2861"}),
        json!({"brickId":"0x17600733FFFF2061"}), // Unassigned shape 12.
        json!({"brickId":"0x1760072FFFFF2065"}), // Unassigned door design 5.
        json!({"brickId":"0x173000AB6249801F"}),
        json!({"brickId":"0x173000AB62498001","figure":{"pose":"sitting"}}),
        json!({"brickId":glass,"color":"#FFFF00"}),
        json!({"brickId":glass,"material":{"opacity":1}}),
        json!({"material":{"roughness":16}}),
        json!({"material":{"metalness":2}}),
        json!({"material":{"transmission":8}}),
        json!({"material":{"opacity":8}}),
        json!({"material":{"iorCode":8}}),
        json!({"material":{"emission":8}}),
        json!({"material":{"opacity":null}}),
        json!({"material":{"ior":1.5}}),
        json!({"material":[0,0,0,0,0,0]}),
    ] {
        let mut bad = bad;
        bad["at"] = json!([6, 0, 0]);
        if bad.get("brickId").is_none() {
            bad["size"] = json!([2, 4]);
            bad["color"] = json!("#FFFFFF");
        }
        let reply = s.call(
            "add_bricks",
            json!({"bricks":[{"at":[2,0,0],"brickId":glass},bad]}),
        );
        assert_eq!(reply["isError"], true, "{bad} yielded {reply}");
    }
    assert_eq!(s.run("get_model", json!({})), before);
    assert_eq!(
        s.run(
            "add_bricks",
            json!({"bricks":[{"at":[2,0,0],"brickId":glass}]})
        )["instanceIds"],
        json!([2])
    );
}

#[test]
fn same_colour_different_materials_remain_separate_across_edits_and_merges() {
    let mut s = Server::start(false);
    initialize(&mut s);
    s.run(
        "fill_region",
        json!({"at":[0,0,0],"size":[3,1],"brickSize":[1,1],
        "color":"#FFFFFF","material":{"roughness":2,"transmission":7,"iorCode":6}}),
    );
    s.run(
        "update_bricks",
        json!({"changes":[{"instanceId":3,"material":{"transmission":0}}]}),
    );
    let plan = s.run("optimize_bricks", json!({"apply":true}));
    assert_eq!(plan["savedCount"], 1);
    assert_eq!(
        s.run("get_inventory", json!({}))["byBrickId"],
        json!({
            "0x17600703FFFF2001":1, "0x17600003FFFF2000":1
        })
    );
    s.run(
        "generate_arch",
        json!({"at":[0,0,3],"span":4,"name":"gate",
        "material":{"roughness":9},"accentMaterial":{"metalness":1}}),
    );
    let arch = s.run("get_model", json!({"group":"gate","details":true}));
    let parts = arch["details"].as_array().unwrap();
    assert!(parts.iter().all(|p| p["material"]["roughness"] == 9));
    for metal in [0, 1] {
        assert!(parts.iter().any(|p| p["material"]["metalness"] == metal));
    }
}

#[test]
fn a_partial_pose_can_clear_the_sitting_bit_without_resetting_the_other_leg() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let seated = "0x156315AB62498462";
    let moving = "0x156315AB62498062";
    s.run(
        "add_bricks",
        json!({"bricks":[{"at":[0,0,0],"brickId":seated}]}),
    );
    for (changed, kept) in [("leftLeg", "rightLeg"), ("rightLeg", "leftLeg")] {
        s.run(
            "update_bricks",
            json!({"changes":[{"instanceId":1,"brickId":moving,
            "figure":{"pose":{(changed):30}}}]}),
        );
        let figure = s.run("get_minifigure", json!({"instanceId":1}));
        assert_eq!(figure["brickId"], moving);
        assert_eq!(figure["angles"][changed], 30);
        assert_eq!(figure["angles"][kept], 90);
        s.run("undo", json!({}));
    }

    // With no explicit leg change, the new ID supplies the new posture.
    s.run(
        "update_bricks",
        json!({"changes":[{"instanceId":1,"brickId":moving}]}),
    );
    let figure = s.run("get_minifigure", json!({"instanceId":1}));
    assert_eq!(figure["angles"]["leftLeg"], 0);
    assert_eq!(figure["angles"]["rightLeg"], 0);
}

#[test]
fn replacing_a_figure_id_keeps_independent_joint_angles_and_colours() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let added = s.run(
        "add_minifigure",
        json!({"at":[0,0,0],"color":"#D92323",
        "material":{"emission":5},"pose":{"head":36},"handColor":"#AB9876"}),
    );
    assert_eq!(added["material"]["emission"], 5);
    let seated = "0x156315AB62498462";
    s.run(
        "update_bricks",
        json!({"changes":[{"instanceId":1,"brickId":seated}]}),
    );
    let figure = s.run("get_minifigure", json!({"instanceId":1}));
    assert_eq!(figure["brickId"], seated);
    assert_eq!(figure["figure"]["hairStyle"], "swept");
    assert_eq!(figure["figure"]["handColor"], "#AB9876");
    assert_eq!(figure["angles"]["head"], 36);
    assert_eq!(figure["angles"]["leftLeg"], 90);
    let blueprint = s.run("get_model", json!({}))["blueprint"].clone();
    s.run("create_model", json!({"blueprint":blueprint}));
    assert_eq!(
        s.run("get_minifigure", json!({"instanceId":1}))["figure"],
        figure["figure"]
    );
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

#[test]
fn build_from_a_pixel_and_reuse_a_prefab() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let base = s.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[-4,0,-1],"size":[8,2],"color":"#0077CC"}
        ]}),
    );
    let image = s.call(
        "render_model",
        json!({"width":128,"height":96,"pitch":90,"yaw":0}),
    );
    let pick = json!({"width":128,"height":96,"pitch":90,"yaw":0,"x":64,"y":48,
        "revision":image["structuredContent"]["revision"]});
    let picked = s.run("pick_brick", pick.clone());
    assert_eq!(picked["instanceId"], base["instanceIds"][0]);
    let available = s.run(
        "get_available_studs",
        json!({"instanceIds":[picked["instanceId"]]}),
    );
    assert_eq!(available["total"], 16);
    let options = s.run(
        "find_placements",
        json!({"at":available["studs"][0]["at"],"size":[2,2]}),
    );
    let best = &options["placements"][0];
    assert_eq!(best["supportCount"], 4);
    let add = json!({"bricks":[{"at":best["at"],"size":[2,2],"color":"#cc0011","shape":"slope","direction":1}]});
    let preview = s.call(
        "preview_edits",
        json!({"add":add,"camera":{"width":128,"height":96}}),
    );
    assert_eq!(preview["content"][1]["type"], "image");
    assert_eq!(preview["structuredContent"]["validation"]["valid"], true);
    assert_eq!(
        s.run("get_statistics", json!({}))["revision"],
        base["revision"]
    );
    let ids = s.run("add_bricks", add)["instanceIds"].take();
    assert_eq!(preview["structuredContent"]["addedInstanceIds"], ids);
    assert_eq!(s.call("pick_brick", pick)["isError"], true);
    let near = s.run("get_neighbors", json!({"instanceId":ids[0]}));
    assert_eq!(near["below"][0]["studCount"], 4);
    s.run("create_group", json!({"name":"left","instanceIds":ids}));
    let right = s.run(
        "mirror_group",
        json!({"group":"left","name":"right","axis":"x","plane":0}),
    );
    let right_id = &right["instanceIds"][0];
    let mirrored = s.run("get_model", json!({"group":"right","details":true}));
    assert_eq!(mirrored["details"][0]["direction"], 3);
    assert_eq!(mirrored["details"][0]["at"], json!([2, 4, -1]));
    let distance = s.run("measure", json!({"from":ids[0],"to":right_id}));
    assert_eq!(distance["baseCenterDistanceMm"], 60.);
    let shot = s.call(
        "highlight_bricks",
        json!({"width":128,"height":96,"instanceIds":[right_id]}),
    );
    assert_eq!(shot["content"][0]["type"], "image");
    let views = s.call(
        "render_views",
        json!({"width":96,"height":96,"views":["top","front"]}),
    );
    assert_eq!(views["content"][0]["text"], "top");
    assert_eq!(views["content"][3]["type"], "image");
    for (name, args) in [
        (
            "render_section",
            json!({"axis":"z","at":0,"width":128,"height":96}),
        ),
        (
            "render_layers",
            json!({"minLayer":4,"width":128,"height":96}),
        ),
    ] {
        assert_eq!(s.call(name, args)["content"][0]["type"], "image");
    }
    assert_eq!(s.run("analyze_support", json!({}))["unsupportedCount"], 0);
    assert_eq!(s.run("validate_model", json!({}))["valid"], true);
    let prefab = s.run("save_prefab", json!({"name":"part","group":"right"}));
    let file: Value =
        serde_json::from_slice(&fs::read(prefab["path"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(prefab["blueprint"], file);
    assert!(file["parts"][0].get("instanceId").is_none());
    assert_eq!(file["parts"][0]["at"], json!([0, 0, 0]));
    assert_eq!(file["palette"].as_array().unwrap().len(), 1);
    s.run("save_checkpoint", json!({"name":"arch"}));
    s.run("create_model", json!({}));
    let inserted = s.run(
        "insert_prefab",
        json!({"blueprint":file,"name":"start","at":[5,0,-8]}),
    );
    assert_ne!(&inserted["instanceIds"][0], right_id);
    s.run(
        "duplicate_group",
        json!({"group":"start","offset":[2,0,0],"name":"second"}),
    );
    s.run(
        "repeat_group",
        json!({"group":"second","step":[2,0,0],"count":3,"name":"row"}),
    );
    assert_eq!(s.run("get_inventory", json!({}))["brickCount"], 5);
    s.run("restore_checkpoint", json!({"name":"arch"}));
    let restored = s.run("get_model", json!({}));
    assert_eq!(restored["groups"], mirrored["groups"]);
    assert_eq!(restored["brickCount"], 3);
    s.run("undo", json!({}));
    assert_eq!(
        s.run("get_model", json!({"group":"row"}))["groups"]["row"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn fill_and_optimize_are_atomic_and_undoable() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let fill =
        json!({"at":[-1,0,1],"size":[5,3],"brickSize":[2,2],"color":"#FFFF00","height":"quad"});
    let filled = s.run("fill_region", fill.clone());
    assert_eq!(filled["brickCount"], 6);
    let original = s.run("get_model", json!({}));
    assert_eq!(s.call("fill_region", fill)["isError"], true);
    let plan = s.run("optimize_bricks", json!({}));
    assert_eq!(plan["savedCount"], 5);
    assert_eq!(plan["applied"], false);
    assert_eq!(s.run("get_model", json!({})), original);
    let applied = s.run("optimize_bricks", json!({"apply":true}));
    assert_eq!(applied["replacements"], plan["replacements"]);
    assert_eq!(s.run("get_statistics", json!({}))["brickCount"], 1);
    s.run("undo", json!({}));
    assert_eq!(
        s.run("get_model", json!({}))["blueprint"],
        original["blueprint"]
    );
    s.run(
        "create_group",
        json!({"name":"protected","instanceIds":filled["instanceIds"]}),
    );
    let protected = s.run("optimize_bricks", json!({"apply":true}));
    assert_eq!(protected["skippedGroupedCount"], 6);
    assert_eq!(protected["applied"], false);
}

#[test]
fn settling_a_floating_stack_is_read_only_until_applied() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let initial = s.run(
        "add_bricks",
        json!({"bricks":[
            {"at":[32800,-32800,1],"size":[2,1],"color":"#0077CC"},
            {"at":[32800,5,1],"size":[2,1],"color":"#0077CC"},
            {"at":[32800,9,1],"size":[2,1],"color":"#0077CC"}
        ]}),
    );
    assert_eq!(s.run("analyze_support", json!({}))["unsupportedCount"], 2);
    let proposed = s.run("simulate_gravity", json!({}));
    assert_eq!(initial["revision"], proposed["revision"]);
    assert_eq!(proposed["moveCount"], 2);
    assert_eq!(s.run("validate_model", json!({}))["connectedComponents"], 2);
    s.run("update_bricks", json!({"changes":proposed["changes"]}));
    assert_eq!(s.run("validate_model", json!({}))["valid"], true);
    assert_eq!(s.run("simulate_gravity", json!({}))["moveCount"], 0);
    assert_eq!(
        s.call(
            "update_bricks",
            json!({"changes":[{"instanceId":1,"at":[32801,0,0]}]})
        )["isError"],
        true
    );
}

#[test]
fn minifigure_mounts_on_two_studs_and_keeps_its_design_when_waving() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let list = s.run("list_poses", json!({}));
    let poses = list["poses"].as_array().unwrap();
    assert_eq!(poses.len(), 5);
    for (pose, feet) in poses.iter().zip([2, 2, 1, 0, 2]) {
        assert_eq!(pose["attachableFeet"], feet);
    }
    s.run(
        "add_bricks",
        json!({"bricks":[{"at":[0,0,0],"size":[2,1],"color":"#CCCCCC"}]}),
    );
    let choices = s.run(
        "find_placements",
        json!({"at":[0,4,0],"shape":"minifigure"}),
    );
    assert_eq!(choices["placements"][0]["supportCount"], 2);
    let placed = s.run(
        "add_minifigure",
        json!({
            "at":choices["placements"][0]["at"], "color":"#D92323", "headColor":"#FED278",
            "armColor":"#FAF3DF", "legColor":"#324973", "handColor":"#BA7652"
        }),
    );
    assert_eq!(placed["size"], json!([2, 1]));
    assert_eq!(placed["figure"]["pose"], "standing");
    assert_eq!(placed["brickId"], "0x173000AB62498001");
    let id = &placed["instanceId"];
    let stats = s.run("get_statistics", json!({}));
    assert_eq!(stats["byShape"]["minifigure"], 1);
    // Four body heights above a Full brick, with both studs recessed.
    assert_eq!(stats["dimensionsMm"][1], 66.667);
    assert_eq!(
        s.run("get_neighbors", json!({"instanceId":id}))["below"][0]["studCount"],
        2
    );
    assert_eq!(s.run("get_available_studs", json!({}))["total"], 0);
    assert_eq!(s.run("validate_model", json!({}))["valid"], true);
    assert_eq!(s.run("analyze_support", json!({}))["supportedCount"], 2);
    assert_eq!(s.run("simulate_gravity", json!({}))["moveCount"], 0);

    let waving = s.run("pose_minifigure", json!({"instanceId":id,"pose":"waving"}));
    let custom = s.run(
        "pose_minifigure",
        json!({"instanceId":id,"pose":{"head":-22,"leftArm":55}}),
    );
    assert_eq!(custom["angles"]["head"], -22);
    assert_eq!(custom["angles"]["leftArm"], 55);
    assert_eq!(custom["angles"]["rightArm"], waving["angles"]["rightArm"]);
    assert_eq!(custom["brickId"], placed["brickId"]);
    assert_eq!(custom["figure"]["handColor"], "#BA7652");
    assert_eq!(s.run("get_minifigure", json!({"instanceId":id})), custom);
    let original = s.run("get_model", json!({"details":true}));
    let parts = &original["blueprint"]["parts"];
    assert_eq!(parts[1]["figure"], custom["figure"]);
    assert_eq!(original["details"][1]["figure"], custom["figure"]);
    assert!(parts[0].get("figure").is_none());
    check_outputs(&mut s, parts);
    let save = |s: &mut Server| {
        let saved = s.run("export_model", json!({"format":"glb","name":"wave"}));
        fs::read(saved["path"].as_str().unwrap()).unwrap()
    };
    let glb = save(&mut s);
    s.run("create_model", json!({"blueprint":original["blueprint"]}));
    assert_eq!(save(&mut s), glb);
    assert_eq!(
        s.run("get_minifigure", json!({"instanceId":id}))["figure"],
        custom["figure"]
    );
}

#[test]
fn figure_batch_edits_mirror_limbs_and_reject_invalid_settings_atomically() {
    let mut s = Server::start(false);
    initialize(&mut s);
    s.run("add_bricks", json!({"bricks":[
        {"shape":"minifigure","direction":1,"at":[-5,0,0],"color":"#185BC9","figure":{"pose":"walking"}},
        {"at":[-8,0,0],"size":[1,1],"color":"#999999"}
    ]}));
    let figure = s.run("get_minifigure", json!({"instanceId":1}));
    assert_eq!(figure["size"], json!([1, 2]));
    let before = s.run("get_model", json!({}));
    for pose in [
        json!("unknown"),
        json!({"head":91}),
        json!({"rightArm":181}),
        json!({"leftLeg":-61}),
    ] {
        assert_eq!(
            s.call("pose_minifigure", json!({"instanceId":1,"pose":pose}))["isError"],
            true
        );
    }
    for change in [
        json!({"instanceId":1,"size":[2,1]}),
        json!({"instanceId":1,"height":"quad"}),
        json!({"instanceId":1,"figure":{"headColor":"#XYZ"}}),
        json!({"instanceId":1,"figure":{"hairStyle":"unknown"}}),
        json!({"instanceId":2,"figure":{"pose":"sitting"}}),
    ] {
        assert_eq!(
            s.call("update_bricks", json!({"changes":[change]}))["isError"],
            true
        );
    }
    assert_eq!(s.run("get_model", json!({})), before);
    s.run("create_group", json!({"name":"first","instanceIds":[1]}));
    let reflected = s.run(
        "mirror_group",
        json!({"name":"second","group":"first","axis":"x","plane":0}),
    );
    let mirror = s.run(
        "get_minifigure",
        json!({"instanceId":reflected["instanceIds"][0]}),
    );
    assert_eq!(mirror["direction"], 3);
    assert_eq!(mirror["angles"]["head"], 8);
    assert_eq!(mirror["angles"]["leftArm"], figure["angles"]["rightArm"]);
    assert_eq!(mirror["angles"]["rightLeg"], figure["angles"]["leftLeg"]);
    s.run(
        "update_bricks",
        json!({"changes":[
            {"instanceId":1,"figure":{"armColor":"#E04915"}},
            {"instanceId":2,"shape":"minifigure","figure":{"pose":"cheering"}}
        ]}),
    );
    let recolored = s.run("get_minifigure", json!({"instanceId":1}));
    assert_eq!(recolored["brickId"], figure["brickId"]);
    assert_eq!(recolored["figure"]["armColor"], "#E04915");
    assert_eq!(recolored["figure"]["pose"], "walking");
    assert_eq!(
        s.run("get_minifigure", json!({"instanceId":2}))["figure"]["pose"],
        "cheering"
    );
    s.run("undo", json!({}));
    assert_eq!(
        s.run("get_minifigure", json!({"instanceId":1}))["figure"],
        figure["figure"]
    );
    assert_eq!(
        s.call("get_minifigure", json!({"instanceId":2}))["isError"],
        true
    );
}

#[test]
fn figure_hair_and_posture_round_trip_in_the_id_alone() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let list = s.run("list_poses", json!({}));
    assert_eq!(list["hairStyles"][2], "swept");
    assert_eq!(list["hairColors"].as_array().unwrap().len(), 32);
    let standing = s.run(
        "add_minifigure",
        json!({
            "at":[0,0,0], "color":"#D92323", "hairStyle":"swept", "hairColor":"#663D29"
        }),
    );
    assert_eq!(standing["figure"]["hairColor"], "#663D2A");
    assert_eq!(standing["brickId"], "0x173000AB62498062");
    let seated = s.run("pose_minifigure", json!({"instanceId":1,"pose":"sitting"}));
    assert_eq!(seated["brickId"], "0x173000AB62498462");
    let mut bp = s.run("get_model", json!({}))["blueprint"].clone();
    bp["parts"][0].as_object_mut().unwrap().remove("figure");
    s.run("create_model", json!({"blueprint":bp}));
    let restored = s.run("get_minifigure", json!({"instanceId":1}));
    assert_eq!(restored["figure"], seated["figure"]);
    assert_eq!(restored["size"], json!([2, 1]));
    let moved = s.run(
        "pose_minifigure",
        json!({"instanceId":1,"pose":{"leftLeg":89}}),
    );
    assert_eq!(moved["brickId"], standing["brickId"]);
    assert_eq!(moved["angles"]["rightLeg"], 90);
}

#[test]
fn generated_courses_respect_glass_trim_requested_sizes_and_group_ids() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let built = s.run(
        "generate_assembly",
        json!({"requireConnected":true,"components":[
            {"kind":"wall","at":[60,0,-4],"width":8,"depth":8,"height":8,"brickLength":4},
            {"kind":"tower","center":[64,8,0],"height":8,"radius":4,
             "material":{"emission":2},"accentMaterial":{"transmission":3}}
        ]}),
    );
    // Two staggered wall courses, six opaque tower bricks and twelve
    // original glass strips. All returned IDs belong to the final pieces.
    assert_eq!(built["components"][0]["brickCount"], 5);
    assert_eq!(built["components"][1]["brickCount"], 18);
    assert_eq!(built["components"][1]["firstInstanceId"], 6);
    assert_eq!(built["instanceIds"], json!((1..=23).collect::<Vec<_>>()));
    let tower = s.run("get_model", json!({"group":"tower","details":true}));
    assert_eq!(
        tower["groups"]["tower"],
        json!((6..=23).collect::<Vec<_>>())
    );
    let parts = tower["details"].as_array().unwrap();
    assert_eq!(parts.len(), 18);
    assert!(parts
        .iter()
        .any(|p| p["at"] == json!([60, 8, -2]) && p["size"] == json!([2, 4])));
    for p in parts {
        assert_eq!(p["material"]["emission"], 2);
        assert_eq!(
            p["material"]["transmission"],
            if p["at"][1] == 8 { 0 } else { 3 }
        );
    }
    assert_eq!(s.run("undo", json!({}))["brickCount"], 0);
}

#[test]
fn build_pavilion_and_check_the_visitors_route_without_moving_them() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let recipe: Value =
        serde_json::from_str(include_str!("../../examples/architecture/pavilion.json")).unwrap();
    let groups = recipe["components"].as_array().unwrap().len();
    let built = s.run("generate_assembly", recipe);
    assert_eq!(built["revision"], 1);
    assert_eq!(built["undoDepth"], 1);
    assert_eq!(built["groupCount"], groups);
    assert_eq!(built["connectedComponents"], 1);
    assert_eq!(built["addedCount"], built["brickCount"]);
    assert_eq!(built["addedCount"], 1690);
    assert_eq!(built["components"].as_array().unwrap().len(), groups);
    assert_eq!(s.run("validate_model", json!({}))["valid"], true);
    assert_eq!(s.run("analyze_support", json!({}))["unsupportedCount"], 0);

    let figure = s.run(
        "add_minifigure",
        json!({
            "at":[-1,10,13], "pose":"waving", "hairStyle":"bun", "color":"#DB3923"
        }),
    );
    let mut route: Value =
        serde_json::from_str(include_str!("../../examples/architecture/route.json")).unwrap();
    route["instanceId"] = figure["instanceId"].clone();
    let report = s.run("validate_route", route.clone());
    assert_eq!(report["valid"], true, "{report}");
    assert_eq!(report["twoStudStops"], 10);
    assert_eq!(report["clearanceChecks"], 48);
    route["liftLayers"] = json!(8);
    let blocked = s.run("validate_route", route);
    assert_eq!(blocked["valid"], false);
    assert!(blocked["clearanceFailures"].as_u64().unwrap() > 0);
    assert_eq!(blocked["revision"], figure["revision"]);
    let visitor = s.run("get_minifigure", json!({"instanceId":figure["instanceId"]}));
    assert_eq!(visitor["at"], json!([-1, 10, 13]));
    assert_eq!(s.run("undo", json!({}))["brickCount"], built["brickCount"]);
    assert_eq!(s.run("undo", json!({}))["groupCount"], 0);
}

#[test]
fn architecture_errors_roll_back_the_whole_draft_and_preserve_ids_and_validation() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let first = s.run("generate_wall", json!({"at":[0,0,0],"width":8,"height":4}));
    assert_eq!(first["group"], "wall");
    assert_eq!(first["instanceIds"], json!([1]));
    let before = s.run("validate_model", json!({}));
    let collision = s.call(
        "generate_assembly",
        json!({
            "components":[
                {"kind":"wall","at":[0,4,0],"width":8,"height":4},
                {"kind":"arch","at":[0,0,0],"span":4,"name":"Entrance"}
            ]
        }),
    );
    assert_eq!(collision["isError"], true);
    let error = collision["content"][0]["text"].as_str().unwrap();
    assert!(
        error.contains("Entrance") && error.contains("wall"),
        "{error}"
    );
    for recipe in [
        json!({"components":[]}),
        json!({"components":vec![json!({"kind":"wall","at":[0,4,0],"width":1,"height":4});129]}),
        json!({"components":[{"kind":"wall","at":[0,4,0],"width":8,"height":4,"color":"missing"}]}),
        json!({"components":[{"kind":"wall","at":[32800,4,0],"width":16,"height":4}]}),
        json!({"components":[{"kind":"tower","center":[40,0,0],"radius":4,"height":8}],"requireConnected":true}),
        json!({"components":[{"kind":"stairs","at":[0,4,0],"steps":2,"width":2,"name":"wall"}]}),
        json!({"components":[{"kind":"wall","at":[0,4,0],"width":65535,"height":8}]}),
        json!({"components":[{"kind":"wall","at":[0,4,0],"width":8,"height":4,"symmetry":{"center":[0,0],"copies":3}}]}),
    ] {
        assert_eq!(s.call("generate_assembly", recipe)["isError"], true);
        assert_eq!(s.run("validate_model", json!({})), before);
    }
    let second = s.run("generate_wall", json!({"at":[0,4,0],"width":8,"height":4}));
    assert_eq!(second["group"], "wall-2");
    assert_eq!(second["instanceIds"], json!([2]));
    assert_eq!(second["connectedComponents"], 1);
    assert_eq!(second["revision"], 2);
    s.run("undo", json!({}));
    assert_eq!(s.run("validate_model", json!({}))["valid"], true);
    let copies = s.run(
        "generate_stairs",
        json!({
            "at":[10,0,5],"direction":1,"width":3,"steps":2,
            "symmetry":{"center":[0,0],"copies":2}
        }),
    );
    assert_eq!(copies["components"][0]["at"], json!([-14, 0, -8]));
    assert_eq!(copies["components"][0]["endExclusive"], json!([14, 4, 8]));
    assert_eq!(copies["connectedComponents"], 3);
    assert_eq!(s.run("validate_model", json!({}))["valid"], false);
    s.run("undo", json!({}));
    assert_eq!(s.run("validate_model", json!({}))["valid"], true);
}

#[test]
fn individual_generators_and_angle_search_work_over_stdio() {
    let mut s = Server::start(false);
    initialize(&mut s);
    let choices = s.run("suggest_bricks", json!({"angleDegrees":25,"limit":2}));
    assert_eq!(choices["suggestions"].as_array().unwrap().len(), 2);
    assert_eq!(choices["suggestions"][0]["size"], json!([1, 3]));
    let inverted = s.run(
        "suggest_bricks",
        json!({
            "angleDegrees":18,"maxLength":2,"width":4,"inverted":true,"height":"quad"
        }),
    );
    assert_eq!(inverted["suggestions"].as_array().unwrap().len(), 2);
    assert_eq!(inverted["suggestions"][0]["shape"], "invertedSlope");
    assert_eq!(inverted["suggestions"][0]["height"], "quad");
    assert_eq!(
        s.call("suggest_bricks", json!({"angleDegrees":91}))["isError"],
        true
    );
    assert_eq!(s.run("get_statistics", json!({}))["revision"], 0);
    for (tool, args) in [
        ("generate_arch", json!({"at":[-4,0,-1],"span":4})),
        (
            "generate_tower",
            json!({"center":[0,0,0],"height":12,"radius":4}),
        ),
        (
            "generate_dome",
            json!({"center":[0,74,0],"radius":12,"height":56,
            "profile":"onion","smoothness":"high","hollow":true,"color":"#FFF7E4"}),
        ),
    ] {
        let v = s.run(tool, args);
        assert_eq!(v["connectedComponents"], 1);
        assert_eq!(v["group"], tool.trim_start_matches("generate_"));
        assert_eq!(v["addedCount"], v["instanceIds"].as_array().unwrap().len());
        assert_eq!(s.run("undo", json!({}))["brickCount"], 0);
    }
}

fn content_server() -> Server {
    let mut server = Server::configured(false, true);
    let list = handshake(&mut server);
    for name in [
        "list_content",
        "get_content",
        "get_content_schema",
        "validate_content",
        "create_content",
        "update_content",
        "reload_content",
        "publish_content",
        "rollback_content",
        "preview_template",
        "preview_biome",
        "preview_region",
        "insert_content",
        "create_world",
        "preview_world",
        "inspect_chunk",
        "find_location",
        "place_structure",
        "place_building",
        "remove_building",
        "set_door",
        "pave_street",
        "check_route",
        "vehicle_route",
        "edit_terrain",
        "edit_section",
        "regenerate_chunk",
        "validate_world",
        "spawn_player",
        "step_player",
        "get_player",
    ] {
        assert!(
            list["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == name),
            "{name}"
        );
    }
    server
}

#[test]
fn content_versions_reload_and_publication_are_separate_from_model_edits() {
    let mut s = content_server();
    let schema = s.run("get_content_schema", json!({}));
    assert_eq!(
        schema["schema"],
        serde_json::to_value(frustum_content::schema()).unwrap()
    );
    let initial = s.run("get_statistics", json!({}));
    let mut asset = json!({"kind":"template","id":"clay","version":1,"parts":[
        {"key":"base","brickId":"0x17300003678CB001","at":[0,0,0],"direction":1}
    ]});
    assert_eq!(
        s.run("validate_content", json!({"asset":asset}))["valid"],
        true
    );
    assert_eq!(s.run("list_content", json!({}))["count"], 0);
    s.run("create_content", json!({"asset":asset}));
    assert_eq!(
        s.call("create_content", json!({"asset":asset}))["isError"],
        true
    );
    let first = s.run("publish_content", json!({}))["release"]
        .as_u64()
        .unwrap();
    asset["version"] = json!(2);
    asset["parts"][0]["brickId"] = json!("0x17300002A6588001");
    s.run("update_content", json!({"asset":asset,"expectedVersion":1}));
    let second = s.run("publish_content", json!({}))["release"]
        .as_u64()
        .unwrap();
    assert!(second > first);
    s.run("rollback_content", json!({"release":first}));
    let list = s.run("list_content", json!({}));
    assert_eq!(list["published"], first);
    assert_eq!(list["assets"][0]["version"], 2);

    asset["version"] = json!(3);
    assert_eq!(
        s.call("update_content", json!({"asset":asset,"expectedVersion":1}))["isError"],
        true
    );
    let file = s.dir.join("content/templates/clay.json");
    fs::write(&file, b"{").unwrap();
    for tool in ["validate_content", "reload_content"] {
        assert_eq!(s.call(tool, json!({}))["isError"], true);
    }
    let query = json!({"id":"clay"});
    assert_eq!(s.run("get_content", query.clone())["asset"]["version"], 2);
    fs::write(&file, asset.to_string()).unwrap();
    assert_eq!(s.run("validate_content", json!({}))["count"], 1);
    assert_eq!(s.run("get_content", query.clone())["asset"]["version"], 2);
    s.run("reload_content", json!({}));
    assert_eq!(s.run("get_content", query)["asset"], asset);
    assert_eq!(s.run("get_statistics", json!({})), initial);
}

#[test]
fn content_previews_are_isolated_and_insertion_is_one_prefab_edit() {
    let mut s = content_server();
    s.run(
        "add_bricks",
        json!({"bricks":[{"at":[23,0,7],"size":[2,1],"color":"#257ACC"}]}),
    );
    let before = s.run("get_statistics", json!({}));
    let post = json!({"kind":"template","id":"post","version":1,"parts":[
        {"key":"bottom","brickId":"0x16341502A6585001","at":[-4,0,2],"direction":1},
        {"key":"top","brickId":"0x16341502A6585001","at":[-4,4,2],"direction":1}
    ]});
    let meadow = json!({"kind":"biome","id":"meadow","version":1,"ground":"0x173000015891B4E7",
        "temperature":[0,30],"moisture":[0,100],"density":100,
        "vegetation":[{"template":"post","weight":1}]});
    // An inline brick needs no separate definition. A named template still must exist.
    let mut invalid = post.clone();
    invalid["parts"][0]["brickId"] = json!("0x27303003FD407461");
    for candidate in [&invalid, &meadow] {
        assert_eq!(
            s.call("validate_content", json!({"asset":candidate}))["isError"],
            true
        );
    }
    s.run("create_content", json!({"asset":post}));
    let mut bad_ground = meadow.clone();
    bad_ground["ground"] = post["parts"][0]["brickId"].clone();
    assert_eq!(
        s.call("validate_content", json!({"asset":bad_ground}))["isError"],
        true
    );
    s.run("create_content", json!({"asset":meadow}));
    assert_eq!(
        s.run("get_content", json!({"id":"meadow"}))["asset"]["ground"],
        meadow["ground"]
    );
    let camera = json!({"width":96,"height":64});
    let mut biome_image = Value::Null;
    for (tool, mut args, count, components) in [
        ("preview_template", json!({"id":"post"}), 2, 1),
        (
            "preview_biome",
            json!({"id":"meadow","seed":7,"origin":[-5,6],"size":[2,1]}),
            6,
            2,
        ),
        (
            "preview_region",
            json!({"seed":7,"origin":[-5,6],"size":[2,1]}),
            6,
            2,
        ),
    ] {
        args["camera"] = camera.clone();
        let reply = s.call(tool, args);
        assert_ne!(reply["isError"], true, "{tool}: {reply}");
        let report = &reply["structuredContent"];
        assert_eq!(report["brickCount"], count);
        assert!(report["triangleCount"].as_u64().unwrap() > 0);
        assert_eq!(report["validation"]["collisions"], json!([]));
        assert_eq!(report["validation"]["connectedComponents"], components);
        let keys = &report["validation"]["placementKeys"];
        if components == 2 {
            assert_eq!(
                keys,
                &json!({
                    "4":"tile/-4/6/ground","5":"tile/-4/6/post/bottom","6":"tile/-4/6/post/top"
                })
            );
        } else {
            assert_eq!(keys, &json!({}));
        }
        assert_eq!(report["revision"], before["revision"]);
        let image = &reply["content"][1];
        assert_eq!(image["mimeType"], "image/png");
        let bytes = STANDARD.decode(image["data"].as_str().unwrap()).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&bytes[16..24], &[0, 0, 0, 96, 0, 0, 0, 64]);
        if tool == "preview_biome" {
            biome_image = image.clone();
        }
        if tool == "preview_region" {
            assert_eq!(image, &biome_image);
        }
    }
    assert_eq!(
        s.call("preview_region", json!({"size":[0,1]}))["isError"],
        true
    );
    assert_eq!(s.run("get_statistics", json!({})), before);

    let entry = json!({"id":"post","at":[7,2,-9],"name":"lamp"});
    let inserted = s.run("insert_content", entry.clone());
    assert_eq!(inserted["instanceIds"], json!([2, 3]));
    assert_eq!(
        s.run("get_inventory", json!({}))["byBrickId"]["0x16343502A6585001"],
        2
    );
    let post = s.run("get_model", json!({"group":"lamp","details":true}));
    assert_eq!(post["details"][0]["at"], json!([7, 2, -9]));
    assert_eq!(post["details"][1]["at"], json!([7, 6, -9]));
    assert_eq!(post["details"][1]["direction"], 1);
    assert_eq!(s.call("insert_content", entry)["isError"], true);
    s.run("undo", json!({}));
    let after = s.run("get_statistics", json!({}));
    assert_eq!(after["brickCount"], 1);
    assert_eq!(after["groupCount"], 0);
    assert_eq!(after["undoDepth"], before["undoDepth"]);
    assert_eq!(s.run("list_content", json!({}))["count"], 2);

    s.run(
        "create_content",
        json!({"asset":{"kind":"template","id":"overlap","version":1,"parts":[
            {"key":"pillar","asset":"post","at":[4,0,-2]},
            {"key":"extra","brickId":"0x16341502A6585001","at":[0,0,0],"direction":1}
        ]}}),
    );
    let bad = s.run("preview_template", json!({"id":"overlap","camera":camera}));
    assert_eq!(
        bad["validation"]["placementKeys"],
        json!({"1":"extra","2":"pillar/bottom"})
    );
}

fn world_server() -> Server {
    let mut s = content_server();
    assert_eq!(s.call("create_world", json!({}))["isError"], true);
    for asset in [
        json!({"kind":"template","id":"post","version":1,"parts":[
            {"key":"bottom","brickId":"0x17300003678CB001","at":[0,0,0]}
        ]}),
        json!({"kind":"template","id":"overlap","version":1,"parts":[
            {"key":"a","brickId":"0x17300003678CB001","at":[0,0,0]},
            {"key":"b","brickId":"0x17300003678CB001","at":[1,0,0]},
            {"key":"floating","brickId":"0x17300003678CB001","at":[0,8,0]}
        ]}),
    ] {
        s.run("create_content", json!({"asset":asset}));
    }
    for id in ["forest", "grassland", "desert", "alpine", "ocean"] {
        s.run(
            "create_content",
            json!({"asset":{
                "kind":"biome","id":id,"version":1,"ground":"0x173000015891B4E7",
                "temperature":[0,30],"moisture":[0,100],"density":0,
                "world":if id == "ocean" {
                    json!({"water":{"beachBiome":"desert","reclaimedLand":"grassland"}})
                } else { json!({}) }
            }}),
        );
    }
    assert_eq!(s.call("preview_world", json!({}))["isError"], true);
    let status = s.run("create_world", json!({"seed":23}));
    assert_eq!(status["seed"], 23);
    assert_eq!(status["generatorVersion"], 2);
    assert_eq!(status["studsPerChunkSide"], 64);
    s
}

#[test]
fn generated_roads_follow_the_fresh_profile_or_explicit_world_settings() {
    let mut s = world_server();
    let query = json!({"chunk":[0,0],"includeChanges":true});
    let profile = s.run("inspect_chunk", query.clone())["changes"].take();
    assert_eq!(profile["roads"]["enabled"], true);
    let create = json!({"roads":{"enabled":true, "pathWidth":6, "maxStepHeight":2}});
    let custom = s.run("create_world", create);
    assert_eq!(custom["roads"]["pathWidth"], 6);
    assert_eq!(custom["roads"]["maxStepHeight"], 2);
    let save = s.run("inspect_chunk", query)["changes"].take();
    assert_eq!(custom["roads"], save["roads"]);
    assert_eq!(
        s.run("create_world", json!({"changes":profile}))["roads"]["pathWidth"],
        4
    );
    assert_eq!(
        s.call("create_world", json!({"roads":{"mainRoadWidth":7}}))["isError"],
        true
    );
    assert_eq!(
        s.call(
            "create_world",
            json!({"changes":save,"roads":{"enabled":false}})
        )["isError"],
        true
    );
}

#[test]
fn restoring_a_legacy_world_keeps_its_terrain_and_generator_on_save() {
    let mut s = world_server();
    let query = json!({"chunk":[0,0],"details":true,"includeChanges":true});
    let mut save = s.run("inspect_chunk", query.clone())["changes"].take();
    save["seed"] = json!(42);
    for key in ["biomeScale", "waterScale", "formationScale", "roads"] {
        save.as_object_mut().unwrap().remove(key);
    }
    save["generatorVersion"] = json!(1);
    let restored = s.run("create_world", json!({"changes":save}));
    assert_eq!(restored["generatorVersion"], 1);
    s.run("edit_terrain", json!({"plot":[1,1],"elevation":12}));
    let edited = s.run("inspect_chunk", query.clone());
    assert_eq!(edited["plots"][0]["surface"]["water"], "ocean");
    assert_eq!(edited["plots"][0]["basin"]["depth"], 29);
    assert_eq!(edited["changes"]["generatorVersion"], 1);
    s.run("create_world", json!({"changes":edited["changes"]}));
    assert_eq!(s.run("inspect_chunk", query), edited);
}

// These chunks contain no buildings extending beyond the chunk boundary.
fn assert_checked_bricks(survey: &Value, report: &Value) {
    assert_eq!(report["checkedPlots"], 64);
    // Check every exposed brick and feature. Detailed shores include
    // all physical layers and their supports, counted once per owner.
    assert_eq!(report["checkedBricks"], survey["brickCount"]);
    assert_eq!(report["brickCount"], survey["brickCount"]);
}

#[test]
fn shoreline_validation_shares_support_across_plots_at_different_depths() {
    let mut s = world_server();
    let chunk = json!({"chunk":[0,-1]});
    let mut save = s.run(
        "inspect_chunk",
        json!({"chunk":[0,0],"includeChanges":true}),
    )["changes"]
        .take();
    save["seed"] = json!(42);
    for key in ["biomeScale", "waterScale", "formationScale", "roads"] {
        save.as_object_mut().unwrap().remove(key);
    }
    save["generatorVersion"] = json!(1);
    s.run("create_world", json!({"changes":save}));
    let survey = s.run("inspect_chunk", json!({"chunk":[0,-1],"details":true}));
    let levels: std::collections::BTreeSet<_> = survey["plots"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["shore"]["heights"].as_array())
        .map(|hs| hs.iter().map(|h| h.as_i64().unwrap()).min().unwrap().min(1) - 1)
        .collect();
    assert!(levels.len() > 1);
    let report = s.run("validate_world", chunk);
    assert_eq!(report["valid"], true, "{report}");
    assert_checked_bricks(&survey, &report);
}

#[test]
fn world_edits_round_trip_and_keep_content_and_model_independent() {
    let mut s = world_server();
    let before = s.run(
        "add_bricks",
        json!({"bricks":[{"at":[0,0,0],"size":[2,1],"color":"#257ACC"}]}),
    );
    let query = json!({"chunk":[-1,0],"details":true,"includeChanges":true});
    let initial = s.run("inspect_chunk", query.clone());
    assert_eq!(initial["plotCount"], 64);
    assert_eq!(initial["plots"][7]["coord"], json!([-1, 0]));
    let edited = s.run("edit_terrain", json!({"plot":[-1,0],"elevation":240}));
    assert_eq!(edited["chunk"], json!([-1, 0]));
    s.run("edit_terrain", json!({"plot":[0,0],"elevation":4}));
    s.run("place_structure", json!({"plot":[-1,0],"template":"post"}));
    let saved = s.run("inspect_chunk", query.clone());
    assert_eq!(saved["editCount"], 2);
    assert_eq!(saved["features"]["post"], 1);
    assert_eq!(saved["plots"][7]["surface"]["elevation"], 240);
    let good = s.run("validate_world", json!({"chunk":[-1,0]}));
    assert_eq!(good["valid"], true);
    assert_checked_bricks(&saved, &good);

    s.run(
        "place_structure",
        json!({"plot":[-1,0],"template":"overlap"}),
    );
    let bad = s.run("validate_world", json!({"chunk":[-1,0]}));
    assert_eq!(bad["valid"], false);
    assert_eq!(bad["invalidPlots"], 1);
    assert_eq!(bad["failures"][0]["plot"], json!([-1, 0]));
    let validation = &bad["failures"][0]["validation"];
    assert_eq!(validation["separatedCount"], 1);
    let keys = validation["placementKeys"].as_object().unwrap();
    assert!(keys.values().any(|key| key == "tile/-1/0/overlap/a"));
    assert!(keys.values().any(|key| key == "tile/-1/0/overlap/floating"));

    let reset = s.run("regenerate_chunk", json!({"chunk":[-1,0]}));
    assert_eq!(reset["editCount"], 1);
    assert_eq!(
        s.run("inspect_chunk", query.clone())["plots"],
        initial["plots"]
    );
    let restore = json!({"changes":saved["changes"]});
    s.run("create_world", restore.clone());
    assert_eq!(s.run("inspect_chunk", query.clone()), saved);

    // Updating or reloading the library doesn't change the running world's pack.
    s.run(
        "update_content",
        json!({"asset":{"kind":"template","id":"post","version":2,"parts":[
            {"key":"bottom","brickId":"0x17300002A658B001","at":[0,0,0]}
        ]},"expectedVersion":1}),
    );
    s.run("reload_content", json!({}));
    assert_eq!(s.call("create_world", restore)["isError"], true);
    assert_eq!(s.run("inspect_chunk", query), saved);
    assert_eq!(
        s.run("get_statistics", json!({}))["revision"],
        before["revision"]
    );
    assert_eq!(s.run("undo", json!({}))["brickCount"], 0);
    assert_eq!(
        s.run("inspect_chunk", json!({"chunk":[-1,0]}))["editCount"],
        2
    );
}

#[test]
fn world_maps_search_and_limits_use_signed_plots() {
    let mut s = world_server();
    let area = json!({"size":[4,2],"origin":[-3,17]});
    let map = s.call("preview_world", area.clone());
    assert_eq!(map["structuredContent"]["origin"], area["origin"]);
    assert_eq!(map["structuredContent"]["pixelsPerPlot"], 32);
    let png = STANDARD
        .decode(map["content"][1]["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[16..24], &[0, 0, 0, 128, 0, 0, 0, 64]);
    assert_eq!(s.call("preview_world", area.clone()), map);
    s.run("edit_terrain", json!({"plot":[-1,17],"elevation":240}));
    assert_ne!(
        s.call("preview_world", area)["content"][1],
        map["content"][1]
    );
    let found = s.run(
        "find_location",
        json!({"near":[0,17],"radius":1,"water":"dry","minElevation":240}),
    );
    assert_eq!(found["plot"], json!([-1, 17]));
    assert_eq!(found["chunk"], json!([-1, 2]));
    assert_eq!(
        s.run(
            "find_location",
            json!({"near":[-1,17],"radius":0,"water":"river"})
        )["found"],
        false
    );
    assert_eq!(
        s.run(
            "find_location",
            json!({"near":[i32::MIN,i32::MAX],"radius":1})
        )["plot"],
        json!([i32::MIN, i32::MAX])
    );
    for (tool, args) in [
        ("find_location", json!({"radius":129})),
        ("find_location", json!({"water":"salt"})),
        ("preview_world", json!({"size":[257,1]})),
        ("preview_world", json!({"origin":[i32::MAX,0],"size":[2,2]})),
        ("inspect_chunk", json!({"chunk":[i32::MIN,0]})),
        ("edit_terrain", json!({"plot":[-1,17],"elevation":-32749})),
        (
            "place_structure",
            json!({"plot":[-1,17],"template":"missing"}),
        ),
    ] {
        assert_eq!(s.call(tool, args)["isError"], true, "{tool}");
    }
}

#[test]
fn world_player_replays_fixed_inputs_and_resets_only_after_successful_world_edits() {
    let mut s = world_server();
    for x in -2..=1 {
        s.run("edit_terrain", json!({"plot":[x,0],"elevation":12}));
    }
    let before = s.run("get_statistics", json!({}));
    let near = json!({"near":[-4,4]});
    assert_eq!(s.call("step_player", json!({}))["isError"], true);
    let start = s.run("spawn_player", near.clone());
    assert_eq!(start["grounded"], true);
    assert_eq!(start["position"][1], 4.0);
    assert!((start["dt"].as_f64().unwrap() - 1.0 / 60.0).abs() < 1e-12);
    assert_eq!(s.run("get_player", json!({})), start);

    let sprint = |steps| json!({"movement":[1,0],"jump":true,"sprint":true,"steps":steps});
    let moved = s.run("step_player", sprint(24));
    assert!(moved["position"][0].as_f64().unwrap() > start["position"][0].as_f64().unwrap());
    assert!(moved["position"][1].as_f64().unwrap() > 4.0);
    assert!(moved["distance"].as_f64().unwrap() > 0.0);
    assert_eq!(moved["grounded"], false);
    assert_eq!(s.run("spawn_player", near.clone()), start);
    s.run("step_player", sprint(5));
    assert_eq!(s.run("step_player", sprint(19)), moved);
    assert_eq!(s.run("get_statistics", json!({})), before);

    for (tool, args) in [
        ("spawn_player", json!({"near":[1e30,0]})),
        ("step_player", json!({"movement":[0,-1.01]})),
        ("step_player", json!({"steps":0})),
        ("step_player", json!({"steps":601})),
        (
            "place_structure",
            json!({"plot":[0,0],"template":"unknown"}),
        ),
        ("edit_terrain", json!({"plot":[0,0],"elevation":32788})),
        ("regenerate_chunk", json!({"chunk":[i32::MIN,0]})),
        (
            "create_world",
            json!({"seed":1,"changes":{"seed":23,"generatorVersion":1,"contentChecksum":0,"edits":[]}}),
        ),
    ] {
        assert_eq!(s.call(tool, args)["isError"], true, "{tool}");
        assert_eq!(s.run("get_player", json!({})), moved);
    }

    let held = s.run("step_player", json!({"jump":true,"steps":600}));
    assert_eq!(held["grounded"], true);
    s.run("step_player", json!({}));
    assert_eq!(
        s.run("step_player", json!({"jump":true}))["grounded"],
        false
    );

    for (tool, args) in [
        ("place_structure", json!({"plot":[0,0],"template":"post"})),
        ("edit_terrain", json!({"plot":[0,0],"elevation":4})),
        ("regenerate_chunk", json!({"chunk":[0,0]})),
        ("create_world", json!({"seed":17427})),
    ] {
        s.run("spawn_player", near.clone());
        s.run(tool, args);
        assert_eq!(s.call("get_player", json!({}))["isError"], true, "{tool}");
    }
    s.run("spawn_player", json!({"near":[4,4]}));
    s.run("step_player", json!({}));
}

#[test]
fn world_buildings_across_chunks_validate_as_one_and_routes_leave_player_unchanged() {
    let mut s = world_server();
    let house =
        json!({"id":"home","plot":[7,-1],"elevation":12,"plan":{"kind":"house","open":false}});
    assert_eq!(
        s.run("place_building", house.clone())["size"],
        json!([3, 3])
    );
    s.run(
        "pave_street",
        json!({"from":[9,2],"to":[7,2],"elevation":12,"paving":"path"}),
    );
    let chunk = json!({"chunk":[0,-1]});
    let report = s.run("validate_world", chunk.clone());
    assert_eq!(report["valid"], true, "{report}");
    assert_eq!(report["checkedPlots"], 72); // Only one of the nine house plots lies in this chunk.
    assert_eq!(report["checkedBuildings"], 1);
    let far = s.run("inspect_chunk", json!({"chunk":[1,0]}));
    assert_eq!(far["buildings"][0]["id"], "home");
    assert_eq!(far["features"]["paving.path"], 2);

    let start = s.run("spawn_player", json!({"near":[68,19]}));
    // Through the entrance, west to the side stairs, north up the flight,
    // then east along the landing to the middle window.
    let route = json!({
        "near":[68,19],"target":[68,-5],"targetY":40./3.,
        "inputs":[
            {"movement":[0,-1],"steps":69},
            {"movement":[-1,0],"steps":56},
            {"movement":[0,-1],"steps":110},
            {"movement":[1,0],"steps":60}
        ]
    });
    let blocked = s.run("check_route", route.clone());
    assert_eq!(blocked["reached"], false, "{blocked}");
    assert_eq!(s.run("get_player", json!({})), start);
    assert_eq!(
        s.call("edit_terrain", json!({"plot":[9,1],"elevation":3}))["isError"],
        true
    );
    assert_eq!(s.run("get_player", json!({})), start);
    // A house has one door by default. Per-leaf edits should fail
    // without changing the saved door or discarding the active player.
    for leaf in ["left", "right"] {
        let response = s.call("set_door", json!({"id":"home","open":true,"leaf":leaf}));
        assert_eq!(response["isError"], true, "{response}");
    }
    assert_eq!(s.run("get_player", json!({})), start);
    assert_eq!(s.run("check_route", route.clone())["reached"], false);
    s.run("set_door", json!({"id":"home","open":true}));
    assert_eq!(s.call("get_player", json!({}))["isError"], true);
    let climbed = s.run("check_route", route.clone());
    assert_eq!(climbed["reached"], true, "{climbed}");
    assert_eq!(climbed["end"]["respawns"], 0);
    assert_eq!(s.call("get_player", json!({}))["isError"], true);
    let mut wrong_floor = route.clone();
    wrong_floor["targetY"] = json!(4);
    assert_eq!(s.run("check_route", wrong_floor)["reached"], false);
    let mut excessive = route;
    excessive["inputs"] = json!(vec![json!({"steps":600}); 7]);
    assert_eq!(s.call("check_route", excessive)["isError"], true);
    assert_eq!(
        s.run("validate_world", json!({"chunk":[1,0]}))["valid"],
        true
    );
    let save = s.run(
        "inspect_chunk",
        json!({"chunk":[1,0],"includeChanges":true}),
    );
    s.run("regenerate_chunk", chunk);
    assert_eq!(
        s.run("inspect_chunk", json!({"chunk":[1,0]}))["buildings"],
        json!([])
    );
    s.run("create_world", json!({"changes":save["changes"]}));
    assert_eq!(
        s.run("inspect_chunk", json!({"chunk":[1,0]}))["buildings"][0]["plan"]["open"],
        true
    );

    let mut moved = house;
    moved["plot"] = json!([i32::MIN, i32::MAX - 2]);
    assert_eq!(s.run("place_building", moved.clone())["buildingCount"], 1);
    assert_eq!(
        s.run("validate_world", json!({"chunk":[i32::MIN/8,i32::MAX/8]}))["valid"],
        true
    );
    // A requested double entrance still exposes two independent leaves.
    moved["plan"]["doorLayout"] = json!("double");
    s.run("place_building", moved.clone());
    s.run("set_door", json!({"id":"home","open":true,"leaf":"right"}));
    let after = s.run("inspect_chunk", json!({"chunk":[i32::MIN/8,i32::MAX/8]}));
    let plan = &after["buildings"][0]["plan"];
    assert_eq!(plan["open"], false);
    assert_eq!(plan["rightDoor"]["open"], true);
    moved["plot"] = json!([i32::MAX, 0]);
    assert_eq!(s.call("place_building", moved)["isError"], true);
    assert_eq!(
        s.run("remove_building", json!({"id":"home"}))["buildingCount"],
        0
    );
}

#[test]
fn world_map_marks_visible_buildings_and_streets_only() {
    let mut s = world_server();
    let area = json!({"origin":[-1,-1],"size":[3,4]});
    let terrain = s.call("preview_world", area.clone());
    s.run(
        "place_building",
        json!({"id":"home","plot":[-1,-1],"elevation":12,"plan":{"kind":"house"}}),
    );
    for (x, paving) in [(-1, "road"), (0, "path"), (1, "square")] {
        s.run(
            "pave_street",
            json!({"from":[x,2],"to":[x,2],"elevation":12,"paving":paving}),
        );
    }
    let map = s.call("preview_world", area);
    let bytes = STANDARD
        .decode(map["content"][1]["data"].as_str().unwrap())
        .unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    let legend = &map["structuredContent"]["legend"];
    for z in 0..4 {
        for x in 0..3 {
            let kind = if z < 3 {
                "building"
            } else {
                ["road", "path", "square"][x]
            };
            let offset = 3 * (z * 32 * 96 + x * 32);
            let [r, g, b] = pixels[offset..offset + 3] else {
                unreachable!()
            };
            assert_eq!(legend[kind], format!("#{r:02X}{g:02X}{b:02X}"));
        }
    }
    let outside = s.run("preview_world", json!({"origin":[2,2],"size":[1,1]}));
    assert_eq!(outside["legend"], terrain["structuredContent"]["legend"]);
}

#[test]
fn live_options_are_paired_and_local_only() {
    for flags in [
        vec!["--live-server", "http://127.0.0.1:8080"],
        vec!["--live-token-file", "/unused"],
        vec![
            "--live-server",
            "http://192.0.2.1:8080",
            "--live-token-file",
            "/unused",
        ],
        vec![
            "--live-server",
            "http://127.0.0.1:8080",
            "--live-token-file",
            "relative.token",
        ],
    ] {
        let reply = Command::new(env!("CARGO_BIN_EXE_frustum-mcp"))
            .args(flags)
            .arg("--no-preview")
            .output()
            .unwrap();
        assert!(!reply.status.success());
        assert!(String::from_utf8_lossy(&reply.stderr).contains("--live-"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_tools_use_the_configured_server_revision_and_keep_secrets_private() {
    use axum::{
        http::{HeaderMap, StatusCode},
        response::{IntoResponse, Redirect},
        routing::post,
        Json, Router,
    };
    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sent, received) = mpsc::channel();
    let app = Router::new().route(
        "/api/live",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let sent = sent.clone();
            async move {
                assert!(headers["authorization"] == format!("Bearer {TOKEN}"));
                sent.send(body.clone()).unwrap();
                match body["chunk"][0].as_i64() {
                    Some(1) => return Redirect::temporary("/elsewhere").into_response(),
                    Some(2) => return "x".repeat(1024 * 1024 + 1).into_response(),
                    Some(3) => {
                        return (StatusCode::FORBIDDEN, Json(json!({"error":TOKEN})))
                            .into_response()
                    }
                    _ => {}
                }
                if body["op"] == "performance" {
                    return Json(json!({"tick":42,"revision":77,"serverTickHz":60,
                        "players":[{"playerId":7,"samples":[{"ageMs":82,"stats":{"fps":29.5}}]}]
                    }))
                    .into_response();
                }
                if body["op"] == "edit" {
                    if body["revision"] != 77 {
                        return (
                            StatusCode::CONFLICT,
                            Json(json!({"error":"stale revision"})),
                        )
                            .into_response();
                    }
                    return Json(
                        json!({"revision":78,"applied":body["edits"].as_array().unwrap().len()}),
                    )
                    .into_response();
                }
                Json(json!({"revision":77,"tick":42,"players":[{"id":"visitor"}]})).into_response()
            }
        }),
    );
    let mock = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut server = Server::launch(false, false, |cmd, dir| {
        let path = dir.join("live.token");
        fs::write(&path, format!("{TOKEN}\n")).unwrap();
        cmd.arg("--live-server")
            .arg(url)
            .arg("--live-token-file")
            .arg(path)
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("NO_PROXY", "");
    });
    let tools = handshake(&mut server);
    let list = tools["tools"].as_array().unwrap();
    let edit = list
        .iter()
        .find(|t| t["name"] == "edit_live_world")
        .unwrap();
    assert!(edit["inputSchema"].to_string().contains("removeBuilding"));
    assert!(list.iter().any(|t| t["name"] == "inspect_live_world"));
    let performance = list
        .iter()
        .find(|t| t["name"] == "inspect_live_performance")
        .unwrap();
    assert_eq!(performance["annotations"]["readOnlyHint"], true);
    assert!(!list.iter().any(|t| t["name"] == "create_world"));
    assert!(!tools.to_string().contains(TOKEN));
    let before = server.run("get_statistics", json!({}));
    let live = server.run(
        "inspect_live_world",
        json!({"chunk":[-7,1],"includeChanges":true}),
    );
    assert_eq!(live["revision"], 77);
    assert_eq!(live["players"][0]["id"], "visitor");
    assert_eq!(
        received.try_recv().unwrap(),
        json!({"op":"inspect","chunk":[-7,1],"includeChanges":true})
    );
    let reports = server.run("inspect_live_performance", json!({}));
    assert_eq!(reports["players"][0]["samples"][0]["stats"]["fps"], 29.5);
    assert_eq!(
        received.try_recv().unwrap(),
        json!({"op":"performance","samples":1})
    );
    server.run(
        "inspect_live_performance",
        json!({"playerId":7,"samples":15}),
    );
    assert_eq!(
        received.try_recv().unwrap(),
        json!({"op":"performance","playerId":7,"samples":15})
    );
    for args in [
        json!({"playerId":0}),
        json!({"samples":0}),
        json!({"samples":16}),
    ] {
        assert_eq!(
            server.call("inspect_live_performance", args)["isError"],
            true
        );
    }
    assert!(received.try_recv().is_err());

    let edits = json!([
        {"kind":"building","building":{"id":"a","plot":[1,1],"elevation":6,"plan":{"kind":"house","open":true,"direction":0,"palette":"classic"}}},
        {"kind":"door","id":"a","open":false},
        {"kind":"removeBuilding","id":"a"},
        {"kind":"terrain","plot":[3,4],"elevation":12},
        {"kind":"structure","plot":[3,4],"template":"oak"},
        {"kind":"pave","from":[0,0],"to":[0,1],"elevation":12,"paving":"path"},
        {"kind":"section","chunk":[0,0],"section":300,"min":[0,0,0],"max":[8,18,8],"fill":"air"},
        {"kind":"regenerate","chunk":[2,-3]}
    ]);
    let result = server.run("edit_live_world", json!({"revision":77,"edits":edits}));
    assert_eq!(result["revision"], 78);
    assert_eq!(result["applied"], 8);
    assert_eq!(
        received.try_recv().unwrap(),
        json!({"op":"edit","revision":77,"edits":edits})
    );
    assert_eq!(server.run("get_statistics", json!({})), before);

    for invalid in [
        json!([]),
        json!(vec![edits[0].clone(); 65]),
        json!([{"kind":"removeBuilding","id":"a".repeat(65536)}]),
    ] {
        assert_eq!(
            server.call("edit_live_world", json!({"revision":77,"edits":invalid}))["isError"],
            true
        );
    }
    assert!(received.try_recv().is_err());
    let stale = server.call("edit_live_world", json!({"revision":76,"edits":edits}));
    assert_eq!(stale["isError"], true);
    assert!(stale.to_string().contains("stale revision"));
    for (x, error) in [(1, "redirects"), (2, "1 MiB"), (3, "sensitive")] {
        let r = server.call("inspect_live_world", json!({"chunk":[x,0]}));
        assert_eq!(r["isError"], true);
        assert!(r.to_string().contains(error));
        assert!(!r.to_string().contains(TOKEN));
    }
    mock.abort();
}

#[test]
fn edit_section_preserves_the_rest_of_the_column() {
    let mut s = world_server();
    s.run("edit_terrain", json!({"plot":[-1,0],"elevation":20}));
    let cut = json!({"chunk":[-1,0], "section":300, "min":[56,0,0], "max":[64,18,8], "fill":"air"});
    assert_eq!(s.run("edit_section", cut.clone())["changedPlots"], 1);
    assert_eq!(s.run("edit_section", cut.clone())["changedPlots"], 0);
    let query = json!({"chunk":[-1,0],"section":300,"includeChanges":true});
    let saved = s.run("inspect_chunk", query.clone());
    assert_eq!(
        saved["changes"]["edits"][0]["column"],
        json!({"top":32768,"cavities":[{"bottom":28800,"top":28818}]})
    );
    let mut invalid = cut;
    invalid["max"][1] = json!(97);
    assert_eq!(s.call("edit_section", invalid)["isError"], true);
    assert_eq!(s.run("inspect_chunk", query), saved);
}

#[test]
fn mining_uses_world_studs_and_absolute_quad_layers() {
    let mut s = world_server();
    s.run("edit_terrain", json!({"plot":[-1,0],"elevation":19}));
    let cell = json!({"x":-1,"y":32766,"z":0});
    assert_eq!(s.run("mine_cell", cell.clone())["removedQuads"], 1);
    assert_eq!(s.run("mine_cell", cell.clone())["removedQuads"], 0);
    assert_eq!(s.run("restore_cell", cell)["restored"], true);
}
