mod common;

use common::*;
use logic_motion::json::Json;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_logic-motion")
}

fn n(v: f64) -> Json {
    Json::num(v)
}

fn run_cli(args: &[&str], cwd: &Path) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run logic-motion")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

fn read_json(path: &Path) -> Json {
    logic_motion::json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/* ---------------- CLI ---------------- */

#[test]
fn init_inspect_and_edit_a_project_through_the_cli() {
    let dir = tmp_dir("lm-cli-");
    let ok = |out: &Output| {
        assert_eq!(out.status.code(), Some(0), "{}", stderr(out));
    };

    ok(&run_cli(
        &[
            "init",
            "--name",
            "CLI Film",
            "--size",
            "320x180",
            "--fps",
            "12",
            "--duration",
            "1",
        ],
        &dir,
    ));
    assert!(dir.join("project.json").exists());

    let out = run_cli(&["info", "--json"], &dir);
    ok(&out);
    let info = logic_motion::json::parse(&stdout(&out)).unwrap();
    assert_eq!(info.get("name").and_then(Json::as_str), Some("CLI Film"));
    let comp = info.get("comps").and_then(Json::as_arr).unwrap()[0].clone();
    assert_eq!(comp.get("width").and_then(Json::as_f64), Some(320.0));
    assert_eq!(comp.get("height").and_then(Json::as_f64), Some(180.0));

    let out = run_cli(
        &[
            "layer", "add", "shape", "--name", "Card", "--kind", "rect", "--width", "80",
            "--height", "40", "--fill", "#ff3366", "--position", "160,90",
        ],
        &dir,
    );
    ok(&out);
    assert!(stdout(&out).contains("Card"), "{}", stdout(&out));
    let saved = read_json(&dir.join("project.json"));
    let layer_id = saved.get("comps").and_then(Json::as_arr).unwrap()[0]
        .get("layers")
        .and_then(Json::as_arr)
        .unwrap()
        .iter()
        .find(|l| l.get("name").and_then(Json::as_str) == Some("Card"))
        .and_then(|l| l.get("id"))
        .and_then(Json::as_str)
        .unwrap()
        .to_string();

    let ops = dir.join("ops.json");
    std::fs::write(
        &ops,
        serde_like_ops(&layer_id),
    )
    .unwrap();
    ok(&run_cli(&["batch", ops.to_str().unwrap()], &dir));

    let out = run_cli(&["layer", "get", &layer_id, "--json"], &dir);
    ok(&out);
    let layer = logic_motion::json::parse(&stdout(&out)).unwrap();
    assert_eq!(
        layer
            .get("keyframes")
            .and_then(|k| k.get("transform.rotation"))
            .and_then(Json::as_arr)
            .map(|a| a.len()),
        Some(2)
    );
    assert_eq!(
        layer
            .get("expressions")
            .and_then(|e| e.get("transform.opacity"))
            .and_then(Json::as_str),
        Some("clamp(t/0.5, 0, 1)")
    );
    assert_eq!(
        layer
            .get("effects")
            .and_then(Json::as_arr)
            .and_then(|a| a.first())
            .and_then(|e| e.get("type"))
            .and_then(Json::as_str),
        Some("glow")
    );
    assert_eq!(
        layer.get("masks").and_then(Json::as_arr).map(|a| a.len()),
        Some(1)
    );

    ok(&run_cli(
        &[
            "layer", "add", "camera", "Cam", "--zoom", "900", "--focus", "850", "--aperture",
            "12",
        ],
        &dir,
    ));
    ok(&run_cli(
        &[
            "layer", "add", "particles", "Sparks", "--count", "8", "--life", "1",
            "--particle-color", "#ffcc00",
        ],
        &dir,
    ));
    ok(&run_cli(
        &[
            "layer", "add", "shape", "Ring", "--kind", "ellipse", "--width", "50", "--height",
            "50", "--stroke", "#fff", "--stroke-width", "2", "--trim", "0,60", "--repeat", "3",
        ],
        &dir,
    ));
    let saved = read_json(&dir.join("project.json"));
    let ring = saved.get("comps").and_then(Json::as_arr).unwrap()[0]
        .get("layers")
        .and_then(Json::as_arr)
        .unwrap()
        .iter()
        .find(|l| l.get("name").and_then(Json::as_str) == Some("Ring"))
        .cloned()
        .unwrap();
    assert_eq!(
        ring.get("shape")
            .and_then(|s| s.get("trim"))
            .and_then(|t| t.get("end"))
            .and_then(Json::as_f64),
        Some(60.0)
    );
    assert_eq!(
        ring.get("shape")
            .and_then(|s| s.get("repeat"))
            .and_then(|r| r.get("count"))
            .and_then(Json::as_f64),
        Some(3.0)
    );

    ok(&run_cli(&["marker", "add", "0.5", "--name", "Beat"], &dir));
    let out = run_cli(&["marker", "ls", "--json"], &dir);
    ok(&out);
    let markers = logic_motion::json::parse(&stdout(&out)).unwrap();
    assert_eq!(
        markers
            .get("markers")
            .and_then(Json::as_arr)
            .and_then(|a| a.first())
            .and_then(|m| m.get("name"))
            .and_then(Json::as_str),
        Some("Beat")
    );

    ok(&run_cli(
        &["layer", "set", &layer_id, "transform.z", "40"],
        &dir,
    ));
    let out = run_cli(&["validate"], &dir);
    ok(&out);
    assert!(stdout(&out).contains("valid"), "{}", stdout(&out));

    cleanup(&dir);
}

fn serde_like_ops(layer_id: &str) -> String {
    format!(
        r##"{{"ops":[
          {{"op":"keyframe.set","layer":"{layer_id}","property":"transform.rotation","time":0,"value":-10,"ease":"easeOut"}},
          {{"op":"keyframe.set","layer":"{layer_id}","property":"transform.rotation","time":1,"value":10}},
          {{"op":"expression.set","layer":"{layer_id}","property":"transform.opacity","expression":"clamp(t/0.5, 0, 1)"}},
          {{"op":"effect.add","layer":"{layer_id}","type":"glow","params":{{"radius":6,"color":"#ffcc00"}}}},
          {{"op":"mask.add","layer":"{layer_id}","kind":"ellipse","width":70,"height":70,"feather":2}}
        ]}}"##
    )
}

#[test]
fn cli_renders_a_still_and_a_batch_of_operations() {
    if !tools_available() {
        return;
    }
    let dir = tmp_dir("lm-cli-");
    let ok = |out: &Output| {
        assert_eq!(out.status.code(), Some(0), "{}", stderr(out));
    };
    ok(&run_cli(
        &["init", "--size", "160x90", "--fps", "12", "--duration", "0.5"],
        &dir,
    ));
    let batch = logic_motion::json::parse(
        r##"{"ops":[
          {"op":"layer.add","type":"solid","name":"BG","color":"#101020","width":160,"height":90},
          {"op":"layer.add","type":"shape","name":"Dot","shape":"ellipse","width":40,"height":40,"fill":"#00ccff","position":[80,45]},
          {"op":"keyframe.set","layer":"Dot","property":"transform.scale","time":0,"value":[0.2,0.2],"ease":"expoOut"},
          {"op":"keyframe.set","layer":"Dot","property":"transform.scale","time":0.5,"value":[1,1]}
        ]}"##,
    )
    .unwrap();
    let file = dir.join("ops.json");
    std::fs::write(&file, batch.stringify()).unwrap();
    ok(&run_cli(&["batch", file.to_str().unwrap()], &dir));

    let out = run_cli(&["still", "--at", "0.25", "-o", "frame.png"], &dir);
    ok(&out);
    let buf = std::fs::read(dir.join("frame.png")).unwrap();
    assert_eq!(&buf[..8], &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    assert_eq!(u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]), 160);
    assert_eq!(u32::from_be_bytes([buf[20], buf[21], buf[22], buf[23]]), 90);

    cleanup(&dir);
}

#[test]
fn cli_reports_clear_errors_and_exits_nonzero() {
    let dir = tmp_dir("lm-cli-");
    let no_project = run_cli(&["info"], &dir);
    assert_ne!(no_project.status.code(), Some(0));
    assert!(stderr(&no_project).contains("no project"), "{}", stderr(&no_project));

    assert_eq!(run_cli(&["init"], &dir).status.code(), Some(0));
    let bad = run_cli(&["layer", "add", "image"], &dir);
    assert_ne!(bad.status.code(), Some(0));
    assert!(stderr(&bad).contains("needs a source file"), "{}", stderr(&bad));

    let unknown = run_cli(&["frobnicate"], &dir);
    assert_ne!(unknown.status.code(), Some(0));
    assert!(stderr(&unknown).contains("unknown command"), "{}", stderr(&unknown));

    let empty = tmp_dir("lm-cli-");
    let bad_json = run_cli(&["info", "--json"], &empty);
    assert_ne!(bad_json.status.code(), Some(0));
    let parsed = logic_motion::json::parse(&stdout(&bad_json)).unwrap();
    assert_eq!(parsed.get("ok").and_then(Json::as_bool), Some(false));
    assert!(
        parsed.get("error").and_then(Json::as_str).unwrap_or("").contains("no project"),
        "{}",
        stdout(&bad_json)
    );

    cleanup(&empty);
    cleanup(&dir);
}

/* ---------------- MCP ---------------- */

fn mcp(cwd: &Path, messages: &[Json]) -> Vec<Json> {
    let input = messages
        .iter()
        .map(|m| m.stringify())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let mut child = Command::new(bin())
        .arg("mcp")
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn mcp");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| logic_motion::json::parse(l).expect("mcp json line"))
        .collect()
}

fn by_id(responses: &[Json], id: i64) -> &Json {
    responses
        .iter()
        .find(|m| m.get("id").and_then(Json::as_i64) == Some(id))
        .expect("response id")
}

fn rpc(id: i64, method: &str, params: Json) -> Json {
    obj(&[
        ("jsonrpc", s("2.0")),
        ("id", Json::Int(id)),
        ("method", s(method)),
        ("params", params),
    ])
}

fn call(id: i64, name: &str, args: Json) -> Json {
    rpc(
        id,
        "tools/call",
        obj(&[("name", s(name)), ("arguments", args)]),
    )
}

#[test]
fn mcp_server_exposes_tools_and_edits_a_project() {
    let mut small = small_project("Test", 320.0, 180.0, 30.0, 1.0);
    small.project.save().unwrap();

    let messages = vec![
        rpc(
            1,
            "initialize",
            obj(&[
                ("protocolVersion", s("2024-11-05")),
                ("capabilities", Json::obj()),
                ("clientInfo", obj(&[("name", s("test")), ("version", s("1"))])),
            ]),
        ),
        obj(&[("jsonrpc", s("2.0")), ("method", s("notifications/initialized"))]),
        rpc(2, "tools/list", Json::obj()),
        call(3, "project_info", Json::obj()),
        call(
            4,
            "layer_add",
            obj(&[
                ("type", s("shape")),
                ("name", s("Card")),
                ("shape", s("rect")),
                ("width", n(100.0)),
                ("height", n(50.0)),
                ("fill", s("#ff3366")),
                ("position", num_list(&[160.0, 90.0])),
            ]),
        ),
        call(
            5,
            "keyframe_set",
            obj(&[
                ("layer", s("Card")),
                ("property", s("transform.rotation")),
                ("time", n(0.0)),
                ("value", n(-10.0)),
                ("ease", s("easeOut")),
            ]),
        ),
        call(
            6,
            "keyframe_set",
            obj(&[
                ("layer", s("Card")),
                ("property", s("transform.rotation")),
                ("time", n(1.0)),
                ("value", n(10.0)),
            ]),
        ),
        call(7, "layer_get", obj(&[("layer", s("Card"))])),
        call(8, "no_such_tool", Json::obj()),
        rpc(
            9,
            "resources/read",
            obj(&[("uri", s("logic-motion://schema"))]),
        ),
        rpc(10, "ping", Json::obj()),
    ];

    let responses = mcp(&small.dir, &messages);
    let init = by_id(&responses, 1);
    assert_eq!(
        init.get("result")
            .and_then(|r| r.get("serverInfo"))
            .and_then(|s| s.get("name"))
            .and_then(Json::as_str),
        Some("logic-motion")
    );
    assert_eq!(
        init.get("result")
            .and_then(|r| r.get("protocolVersion"))
            .and_then(Json::as_str),
        Some("2024-11-05")
    );

    let tools = by_id(&responses, 2)
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_arr)
        .unwrap();
    assert!(tools.len() >= 30);
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t.get("name").and_then(Json::as_str))
        .collect();
    for required in [
        "project_create",
        "layer_add",
        "keyframe_set",
        "expression_set",
        "effect_add",
        "mask_add",
        "marker_add",
        "marker_list",
        "render",
        "still",
        "batch",
        "schema",
    ] {
        assert!(names.contains(&required), "missing tool {required}");
    }

    let info_text = by_id(&responses, 3)
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap();
    assert!(info_text.contains("\"name\": \"Test\""), "{info_text}");

    let added = by_id(&responses, 4).get("result").unwrap();
    assert_ne!(added.get("isError").and_then(Json::as_bool), Some(true));
    let added_id = added
        .get("structuredContent")
        .and_then(|c| c.get("id"))
        .and_then(Json::as_str)
        .unwrap();
    assert!(added_id.starts_with("l_"));

    let layer_text = by_id(&responses, 7)
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap();
    let layer = logic_motion::json::parse(layer_text).unwrap();
    assert_eq!(layer.get("name").and_then(Json::as_str), Some("Card"));
    assert_eq!(
        layer
            .get("keyframes")
            .and_then(|k| k.get("transform.rotation"))
            .and_then(Json::as_arr)
            .map(|a| a.len()),
        Some(2)
    );

    let unknown = by_id(&responses, 8).get("result").unwrap();
    assert_eq!(unknown.get("isError").and_then(Json::as_bool), Some(true));
    assert!(unknown
        .get("content")
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .contains("unknown tool"));

    let schema = by_id(&responses, 9);
    assert!(schema
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(Json::as_arr)
        .and_then(|a| a.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .contains("\"name\": \"logic-motion\""));

    let ping = by_id(&responses, 10).get("result").unwrap();
    assert_eq!(ping.as_obj().map(Vec::len), Some(0));
}

#[test]
fn mcp_still_tool_writes_a_frame() {
    if !tools_available() {
        return;
    }
    let mut small = small_project("Test", 160.0, 90.0, 30.0, 0.5);
    small.project.save().unwrap();
    let out = small.dir.join("mcp-still.png");
    let responses = mcp(
        &small.dir,
        &[
            rpc(
                1,
                "initialize",
                obj(&[("protocolVersion", s("2024-11-05"))]),
            ),
            call(
                2,
                "still",
                obj(&[
                    ("at", n(0.2)),
                    ("out", s(out.to_str().unwrap())),
                ]),
            ),
        ],
    );
    let result = by_id(&responses, 2).get("result").unwrap();
    assert_ne!(result.get("isError").and_then(Json::as_bool), Some(true));
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(&bytes[..8], &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
}
