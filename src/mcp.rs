//! MCP stdio server (counterpart of `src/mcp.js`).
//!
//! The server speaks newline-delimited JSON-RPC 2.0 on stdin/stdout and
//! exposes the same tool catalogue as the JS engine. Tool schemas are stored
//! verbatim in `mcp_tools.json` (generated from the reference implementation)
//! so the two servers cannot drift.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json::{parse, Json};
use crate::project::{CreateOptions, Project, PROJECT_FILE};
use crate::util::{parse_dims, parse_time, LogicError, Result};

const TOOLS_JSON: &str = include_str!("mcp_tools.json");

struct Catalogue {
    tools: Vec<Json>,
    ops: Vec<(String, String)>,
}

fn catalogue() -> Result<Catalogue> {
    let data = parse(TOOLS_JSON)
        .map_err(|e| LogicError::invalid(format!("cannot parse tool catalogue: {e}")))?;
    let tools = data
        .get("tools")
        .and_then(Json::as_arr)
        .cloned()
        .unwrap_or_default();
    let ops = data
        .get("ops")
        .and_then(Json::as_obj)
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(Catalogue { tools, ops })
}

struct Context {
    cwd: PathBuf,
    project_path: Option<PathBuf>,
    logging_level: String,
}

impl Context {
    fn op_for(&self, tool: &str, catalogue: &Catalogue) -> Option<String> {
        catalogue
            .ops
            .iter()
            .find(|(name, _)| name == tool)
            .map(|(_, op)| op.clone())
    }

    fn resolve_project(&self) -> Option<PathBuf> {
        if let Some(path) = &self.project_path {
            let full = if path.is_absolute() {
                path.clone()
            } else {
                self.cwd.join(path)
            };
            if full.is_dir() {
                return Some(full.join(PROJECT_FILE));
            }
            return Some(full);
        }
        find_project(&self.cwd)
    }
}

fn find_project(start: &Path) -> Option<PathBuf> {
    let mut dir = start.to_path_buf();
    loop {
        let candidate = dir.join(PROJECT_FILE);
        if candidate.exists() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn resolve_against(cwd: &Path, value: &str) -> PathBuf {
    let p = PathBuf::from(value);
    if p.is_absolute() {
        p
    } else {
        cwd.join(p)
    }
}

fn sanitize(value: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "output".to_string()
    } else {
        trimmed
    }
}

/* ---------------- argument helpers ---------------- */

fn arg<'a>(args: &'a Json, key: &str) -> Option<&'a Json> {
    args.get(key).filter(|v| !v.is_null())
}

fn arg_str<'a>(args: &'a Json, key: &str) -> Option<&'a str> {
    arg(args, key).and_then(Json::as_str)
}

fn arg_num(args: &Json, key: &str) -> Option<f64> {
    arg(args, key).and_then(|v| {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
    })
}

fn arg_bool(args: &Json, key: &str) -> Option<bool> {
    arg(args, key).map(|v| match v {
        Json::Bool(b) => *b,
        Json::Num(n) => *n != 0.0,
        Json::Int(i) => *i != 0,
        Json::Str(s) => s == "true" || s == "1",
        _ => false,
    })
}

fn arg_time(args: &Json, key: &str) -> Result<Option<f64>> {
    match arg(args, key) {
        None => Ok(None),
        Some(Json::Num(n)) => Ok(Some(*n)),
        Some(Json::Int(i)) => Ok(Some(*i as f64)),
        Some(Json::Str(s)) => parse_time(s).map(Some),
        Some(_) => Err(LogicError::invalid(format!("{key} must be a number"))),
    }
}

fn arg_time_str(args: &Json, key: &str) -> Result<Option<String>> {
    match arg(args, key) {
        None => Ok(None),
        Some(Json::Str(s)) => Ok(Some(s.clone())),
        Some(Json::Num(n)) => Ok(Some(crate::util::round_n(*n, 6).to_string())),
        Some(Json::Int(i)) => Ok(Some(i.to_string())),
        Some(_) => Err(LogicError::invalid(format!("{key} must be a time value"))),
    }
}

fn arg_stringish(args: &Json, key: &str) -> Option<String> {
    match arg(args, key)? {
        Json::Str(s) => Some(s.clone()),
        Json::Num(n) => Some(n.to_string()),
        Json::Int(i) => Some(i.to_string()),
        _ => None,
    }
}

/* ---------------- JSON-RPC output ---------------- */

fn write_line(value: &Json) {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let _ = writeln!(out, "{}", value.stringify());
    let _ = out.flush();
}

fn send_result(id: &Json, result: Json) {
    if id.is_null() {
        return;
    }
    let mut message = Json::obj();
    message
        .set("jsonrpc", Json::str("2.0"))
        .set("id", id.clone())
        .set("result", result);
    write_line(&message);
}

fn send_error(id: &Json, code: i64, message: &str) {
    if id.is_null() {
        return;
    }
    let mut error = Json::obj();
    error.set("code", Json::Int(code)).set("message", Json::str(message));
    let mut out = Json::obj();
    out.set("jsonrpc", Json::str("2.0"))
        .set("id", id.clone())
        .set("error", error);
    write_line(&out);
}

fn send_notification(method: &str, params: Json) {
    let mut message = Json::obj();
    message
        .set("jsonrpc", Json::str("2.0"))
        .set("method", Json::str(method))
        .set("params", params);
    write_line(&message);
}

fn pretty_text(value: &Json) -> String {
    match value {
        Json::Str(s) => s.clone(),
        _ => {
            let mut text = value.pretty();
            if text.ends_with('\n') {
                text.pop();
            }
            text
        }
    }
}

fn text_result(value: &Json) -> Json {
    let mut content = Json::obj();
    content
        .set("type", Json::str("text"))
        .set("text", Json::str(pretty_text(value)));
    let mut result = Json::obj();
    result.set("content", Json::Arr(vec![content]));
    if matches!(value, Json::Obj(_) | Json::Arr(_)) {
        result.set("structuredContent", value.clone());
    }
    result
}

fn error_result(message: &str) -> Json {
    let mut content = Json::obj();
    content
        .set("type", Json::str("text"))
        .set("text", Json::str(format!("Error: {message}")));
    let mut result = Json::obj();
    result
        .set("content", Json::Arr(vec![content]))
        .set("isError", Json::Bool(true));
    result
}

/* ---------------- operations ---------------- */

fn load_project(ctx: &Context, args: &Json) -> Result<Project> {
    let path = match arg_str(args, "project") {
        Some(p) => {
            let full = resolve_against(&ctx.cwd, p);
            if full.is_dir() {
                full.join(PROJECT_FILE)
            } else {
                full
            }
        }
        None => ctx.resolve_project().ok_or_else(|| {
            LogicError::new(
                "E_NO_PROJECT",
                "no project found. Call project_create first, or run the server inside a project directory.",
            )
        })?,
    };
    if !path.exists() {
        return Err(LogicError::new(
            "E_NO_PROJECT",
            "no project found. Call project_create first, or run the server inside a project directory.",
        ));
    }
    Project::load(&path)
}

fn create_project(ctx: &Context, args: &Json) -> Result<Json> {
    let dir = match arg_str(args, "dir") {
        Some(d) => resolve_against(&ctx.cwd, d),
        None => ctx.cwd.clone(),
    };
    let mut width = arg_num(args, "width");
    let mut height = arg_num(args, "height");
    if let Some(size) = arg_str(args, "size") {
        let (w, h) = parse_dims(size)?;
        if width.is_none() {
            width = Some(w);
        }
        if height.is_none() {
            height = Some(h);
        }
    }
    let background = match arg(args, "background").or_else(|| arg(args, "bg")) {
        Some(Json::Str(s)) => Some(Json::str(s.clone())),
        Some(other) => Some(other.clone()),
        None => None,
    };
    let options = CreateOptions {
        name: arg_str(args, "name").map(str::to_string),
        width,
        height,
        fps: arg_num(args, "fps"),
        duration: arg_time(args, "duration")?,
        background,
        comp_id: arg_str(args, "compId").map(str::to_string),
        comp_name: arg_str(args, "compName").map(str::to_string),
    };
    let project = Project::create(&dir, &options)?;
    let mut summary = crate::ops::project_summary(&project);
    summary.set(
        "projectFile",
        Json::str(project.file.to_string_lossy().to_string()),
    );
    Ok(summary)
}

fn limit_arg(project: Option<&Project>, args: &Json) -> Json {
    match args.get("limit") {
        Some(Json::Str(s)) => crate::limiter::parse_limit(s).unwrap_or_else(|_| Json::obj()),
        Some(v @ Json::Obj(_)) => v.clone(),
        _ => project
            .and_then(|p| p.data.get("settings"))
            .and_then(|s| s.get("limit"))
            .cloned()
            .unwrap_or_else(Json::obj),
    }
}

fn run_render(project: &Project, args: &Json, ctx: &Context, preview: bool) -> Result<Json> {
    let comp = match arg_str(args, "comp") {
        Some(name) => crate::project::resolve_comp(&project.data, name)?,
        None => crate::project::resolve_comp(&project.data, "")?,
    };
    let scale = arg_num(args, "scale").unwrap_or(1.0);
    if !(scale > 0.0) {
        return Err(LogicError::invalid("scale must be > 0"));
    }
    let true_peak = arg_num(args, "truePeak").or_else(|| arg_num(args, "true-peak"));
    let explicit_normalize = arg_bool(args, "normalizeAudio").or_else(|| arg_bool(args, "normalize"));
    let normalize_audio = explicit_normalize
        .unwrap_or_else(|| arg(args, "lufs").is_some() || true_peak.is_some());
    let (out, width, height, crf, preset) = if preview {
        let out = match arg_str(args, "out") {
            Some(out) => resolve_against(&ctx.cwd, out),
            None => project.cache_dir().join(format!(
                "preview-{}.mp4",
                comp.get("id").and_then(Json::as_str).unwrap_or("comp")
            )),
        };
        (
            out,
            arg_num(args, "width").or_else(|| {
                comp.get("width")
                    .and_then(Json::as_f64)
                    .map(|w| crate::util::even(w * 0.5) as f64)
            }),
            arg_num(args, "height").or_else(|| {
                comp.get("height")
                    .and_then(Json::as_f64)
                    .map(|h| crate::util::even(h * 0.5) as f64)
            }),
            Some(30.0),
            Some("ultrafast".to_string()),
        )
    } else {
        let out = match arg_str(args, "out") {
            Some(out) => resolve_against(&ctx.cwd, out),
            None => {
                let name = arg_str(args, "name")
                    .map(str::to_string)
                    .or_else(|| comp.get("name").and_then(Json::as_str).map(str::to_string))
                    .or_else(|| project.data.get("name").and_then(Json::as_str).map(str::to_string))
                    .unwrap_or_else(|| "output".to_string());
                project.dir.join(format!("{}.mp4", sanitize(&name)))
            }
        };
        (
            out,
            arg_num(args, "width").or_else(|| {
                comp.get("width")
                    .and_then(Json::as_f64)
                    .map(|w| crate::util::even(w * scale) as f64)
            }),
            arg_num(args, "height").or_else(|| {
                comp.get("height")
                    .and_then(Json::as_f64)
                    .map(|h| crate::util::even(h * scale) as f64)
            }),
            arg_num(args, "crf"),
            arg_str(args, "preset").map(str::to_string),
        )
    };

    let progress_token = args
        .get("_progressToken")
        .cloned()
        .unwrap_or(Json::Null);
    let mut opts = crate::render::VideoOptions {
        out: out.clone(),
        width,
        height,
        fps: arg_num(args, "fps"),
        crf,
        preset,
        encoder: arg_str(args, "encoder").map(str::to_string),
        bitrate: arg_str(args, "bitrate").map(str::to_string),
        jobs: arg_num(args, "jobs"),
        audio: arg_bool(args, "audio").unwrap_or(true),
        normalize_audio,
        lufs: arg_num(args, "lufs"),
        true_peak,
        range: arg_str(args, "range").map(str::to_string),
        from: arg_time_str(args, "from")?,
        to: arg_time_str(args, "to")?,
        frames: arg_num(args, "frames"),
        resume: arg_bool(args, "resume").unwrap_or(false) || arg_bool(args, "cache").unwrap_or(false),
        cache: arg_bool(args, "cache").unwrap_or(false),
        cache_dir: arg_str(args, "cacheDir").map(|p| resolve_against(&ctx.cwd, p)),
        limit: limit_arg(Some(project), args),
        keep_temp: arg_bool(args, "keepTemp").unwrap_or(false),
        on_log: None,
        on_progress: None,
    };
    opts.on_log = Some(Box::new(|message: &str| {
        send_notification(
            "notifications/message",
            {
                let mut params = Json::obj();
                params
                    .set("level", Json::str("info"))
                    .set("logger", Json::str("logic-motion"))
                    .set("data", Json::str(message));
                params
            },
        );
    }));
    if !progress_token.is_null() {
        opts.on_progress = Some(Box::new(move |p: crate::render::Progress| {
            let mut params = Json::obj();
            params
                .set("progressToken", progress_token.clone())
                .set(
                    "progress",
                    Json::num(crate::util::round_n(p.percent, 1)),
                )
                .set("total", Json::Int(100))
                .set(
                    "message",
                    Json::str(if p.total > 0 {
                        format!("frame {}/{}", p.frame, p.total)
                    } else {
                        "rendering".to_string()
                    }),
                );
            send_notification("notifications/progress", params);
        }));
    }
    let mut info = crate::render::render_video(project, comp, &mut opts)?;
    let label = info
        .get("out")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let base = Path::new(&label)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let link = if preview {
        format!("![preview]({label})")
    } else {
        format!("[{base}]({label})")
    };
    info.set("link", Json::str(link));
    Ok(info)
}

fn run_still(project: &Project, args: &Json, ctx: &Context) -> Result<Json> {
    let comp = match arg_str(args, "comp") {
        Some(name) => crate::project::resolve_comp(&project.data, name)?,
        None => crate::project::resolve_comp(&project.data, "")?,
    };
    let at = match arg_time(args, "at")? {
        Some(t) => Some(t),
        None => arg_time(args, "time")?,
    };
    let opts = crate::render::StillOptions {
        out: arg_str(args, "out").map(|p| resolve_against(&ctx.cwd, p)),
        at,
        time: None,
        scale: arg_num(args, "scale").unwrap_or(1.0),
        width: arg_num(args, "width"),
        height: arg_num(args, "height"),
    };
    let mut info = crate::render::render_still(project, comp, &opts, None)?;
    let out = info
        .get("out")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    info.set("link", Json::str(format!("![still]({out})")));
    Ok(info)
}

fn run_fonts(project: Option<&Project>, args: &Json) -> Json {
    let fonts = crate::fonts::scan_fonts(project);
    let families = crate::fonts::font_families(project);
    let dirs = crate::fonts::font_dirs(project);
    let mut out = Json::obj();
    out.set("count", Json::Int(fonts.len() as i64))
        .set(
            "families",
            Json::Arr(families.into_iter().map(Json::str).collect()),
        )
        .set(
            "dirs",
            Json::Arr(
                dirs.into_iter()
                    .map(|d| Json::str(d.to_string_lossy().to_string()))
                    .collect(),
            ),
        );
    if arg_bool(args, "all").unwrap_or(false) {
        let list: Vec<Json> = fonts
            .iter()
            .map(|f| {
                let mut o = Json::obj();
                o.set("family", Json::str(&f.family))
                    .set("style", Json::str(&f.style))
                    .set("file", Json::str(f.file.to_string_lossy().to_string()));
                o
            })
            .collect();
        out.set("fonts", Json::Arr(list));
    }
    out
}

fn run_doctor(project: Option<&Project>, args: &Json) -> Json {
    let missing = crate::ffmpeg::missing_tools();
    let ffmpeg = if missing.iter().any(|m| m == "ffmpeg") {
        None
    } else {
        Some(crate::ffmpeg::ffmpeg_version())
    };
    let rsvg = if missing
        .iter()
        .any(|m| m == &crate::ffmpeg::rsvg())
    {
        None
    } else {
        Command::new(crate::ffmpeg::rsvg())
            .arg("--version")
            .output()
            .ok()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string()
            })
    };
    let budget = crate::limiter::budget_for(&limit_arg(project, args)).unwrap_or(
        crate::limiter::Budget {
            cpu: 0.0,
            gpu: 0.0,
            ram_mb: 0.0,
            frame_mb: 0.0,
            encoders: 0.0,
            concurrency: 1.0,
            ram_slots: 1.0,
            derived_concurrency: 1.0,
            estimated_ram_mb: 0.0,
        },
    );
    let mut budget_json = Json::obj();
    budget_json
        .set("cpu", Json::num(budget.cpu))
        .set("gpu", Json::num(budget.gpu))
        .set("ramMb", Json::num(budget.ram_mb))
        .set("frameMb", Json::num(budget.frame_mb))
        .set("encoders", Json::num(budget.encoders))
        .set("concurrency", Json::num(budget.concurrency))
        .set("ramSlots", Json::num(budget.ram_slots))
        .set("derivedConcurrency", Json::num(budget.derived_concurrency))
        .set("estimatedRamMb", Json::num(budget.estimated_ram_mb));
    let ok = missing.is_empty();
    let missing_json: Vec<Json> = missing.into_iter().map(Json::str).collect();
    let mut out = Json::obj();
    out.set("node", Json::str("rust"))
        .set(
            "platform",
            Json::str(format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
        )
        .set("ffmpeg", ffmpeg.map(Json::str).unwrap_or(Json::Null))
        .set("rsvg", rsvg.map(Json::str).unwrap_or(Json::Null))
        .set("missing", Json::Arr(missing_json))
        .set("budget", budget_json)
        .set("ok", Json::Bool(ok));
    out
}

fn project_needed(op: &str) -> bool {
    !matches!(
        op,
        "project.create" | "doctor" | "fonts" | "schema" | "examples"
    )
}

fn run_operation(op: &str, args: &Json, ctx: &Context) -> Result<Json> {
    if op == "project.create" {
        return create_project(ctx, args);
    }
    if op == "schema" {
        let text = crate::schema::schema_json();
        return parse(&text)
            .map_err(|e| LogicError::invalid(format!("cannot parse schema: {e}")));
    }
    if op == "fonts" {
        let project = load_project(ctx, args).ok();
        return Ok(run_fonts(project.as_ref(), args));
    }
    if op == "doctor" {
        let project = load_project(ctx, args).ok();
        return Ok(run_doctor(project.as_ref(), args));
    }
    if op == "examples" {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("examples")))
            .unwrap_or_else(|| PathBuf::from("examples"));
        let files: Vec<Json> = std::fs::read_dir(&dir)
            .map(|rd| {
                let mut names: Vec<String> = rd
                    .flatten()
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().to_string();
                        if name.starts_with('.') {
                            None
                        } else {
                            Some(name)
                        }
                    })
                    .collect();
                names.sort();
                names.into_iter().map(Json::str).collect()
            })
            .unwrap_or_default();
        let mut out = Json::obj();
        out.set("dir", Json::str(dir.to_string_lossy().to_string()))
            .set("files", Json::Arr(files));
        return Ok(out);
    }

    let mut project = load_project(ctx, args)?;
    if op == "render" {
        return run_render(&project, args, ctx, false);
    }
    if op == "preview" {
        return run_render(&project, args, ctx, true);
    }
    if op == "still" {
        return run_still(&project, args, ctx);
    }
    if op == "undo" {
        let file = project.undo()?;
        let timeline: Vec<Json> = project
            .comps()
            .iter()
            .map(|c| {
                let mut o = Json::obj();
                o.set("comp", c.get("id").cloned().unwrap_or(Json::Null))
                    .set(
                        "layers",
                        Json::Int(
                            c.get("layers")
                                .and_then(Json::as_arr)
                                .map(|a| a.len())
                                .unwrap_or(0) as i64,
                        ),
                    );
                o
            })
            .collect();
        let mut out = Json::obj();
        out.set("undone", Json::str(file))
            .set("timeline", Json::Arr(timeline));
        return Ok(out);
    }

    let mutating = crate::ops::is_mutating(op);
    let snapshot = if mutating {
        Some(project.snapshot(op)?)
    } else {
        None
    };
    match crate::ops::execute(&mut project, op, args) {
        Ok(result) => {
            if mutating {
                project.save()?;
            }
            Ok(result)
        }
        Err(e) => {
            if let Some(snap) = snapshot {
                let _ = std::fs::remove_file(project.history_dir().join(snap));
            }
            Err(e)
        }
    }
}

/* ---------------- request handling ---------------- */

fn handle_message(message: &Json, ctx: &mut Context, catalogue: &Catalogue) {
    let id = message.get("id").cloned().unwrap_or(Json::Null);
    if message.get("jsonrpc").and_then(Json::as_str) != Some("2.0") {
        send_error(&id, -32600, "invalid JSON-RPC message");
        return;
    }
    let Some(method) = message.get("method").and_then(Json::as_str) else {
        if id.is_null() {
            return;
        }
        if message.get("result").is_some() || message.get("error").is_some() {
            return;
        }
        send_error(&id, -32600, "invalid JSON-RPC request");
        return;
    };
    let params = message.get("params").cloned().unwrap_or_else(Json::obj);
    if id.is_null() {
        return;
    }
    match method {
        "initialize" => {
            let protocol = params
                .get("protocolVersion")
                .and_then(Json::as_str)
                .unwrap_or("2024-11-05")
                .to_string();
            let mut tools = Json::obj();
            tools.set("listChanged", Json::Bool(false));
            let mut resources = Json::obj();
            resources
                .set("listChanged", Json::Bool(false))
                .set("subscribe", Json::Bool(false));
            let mut capabilities = Json::obj();
            capabilities
                .set("tools", tools)
                .set("resources", resources)
                .set("logging", Json::obj());
            let mut server_info = Json::obj();
            server_info
                .set("name", Json::str("logic-motion"))
                .set("version", Json::str(crate::project::VERSION.to_string()));
            let mut result = Json::obj();
            result
                .set("protocolVersion", Json::str(protocol))
                .set("capabilities", capabilities)
                .set("serverInfo", server_info)
                .set(
                    "instructions",
                    Json::str(
                        "logic-motion builds motion graphics from plain JSON. Create a project, add layers \
                         (solid, shape, text, image, video, precomp, audio), animate properties with keyframes or \
                         expressions, add effects and masks, then call render or still. Time is in seconds.",
                    ),
                );
            send_result(&id, result);
        }
        "ping" => send_result(&id, Json::obj()),
        "tools/list" => {
            let mut result = Json::obj();
            result.set("tools", Json::Arr(catalogue.tools.clone()));
            send_result(&id, result);
        }
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(Json::obj);
            let progress_token = params
                .get("_meta")
                .and_then(|m| m.get("progressToken"))
                .cloned();
            let Some(op) = ctx.op_for(&name, catalogue) else {
                send_result(&id, error_result(&format!("unknown tool \"{name}\"")));
                return;
            };
            let mut call_args = args;
            if let Some(token) = progress_token {
                call_args.set("_progressToken", token);
            }
            let precheck = project_needed(&op) && ctx.resolve_project().is_none();
            let result = if precheck {
                Err(LogicError::new(
                    "E_NO_PROJECT",
                    "no project found. Call project_create first, or run the server inside a project directory.",
                ))
            } else {
                run_operation(&op, &call_args, ctx)
            };
            match result {
                Ok(value) => send_result(&id, text_result(&value)),
                Err(e) => send_result(&id, error_result(&e.message)),
            }
        }
        "resources/list" => {
            let mut schema = Json::obj();
            schema
                .set("uri", Json::str("logic-motion://schema"))
                .set("name", Json::str("logic-motion schema"))
                .set(
                    "description",
                    Json::str(
                        "Machine-readable project format: layers, properties, effects, masks, expressions.",
                    ),
                )
                .set("mimeType", Json::str("application/json"));
            let mut result = Json::obj();
            result.set("resources", Json::Arr(vec![schema]));
            send_result(&id, result);
        }
        "resources/read" => {
            let uri = params.get("uri").and_then(Json::as_str).unwrap_or("");
            if uri == "logic-motion://schema" {
                let mut contents = Json::obj();
                contents
                    .set("uri", Json::str(uri))
                    .set("mimeType", Json::str("application/json"))
                    .set("text", Json::str(crate::schema::schema_json()));
                let mut result = Json::obj();
                result.set("contents", Json::Arr(vec![contents]));
                send_result(&id, result);
            } else {
                send_error(&id, -32602, &format!("unknown resource {uri}"));
            }
        }
        "resources/templates/list" => {
            let mut result = Json::obj();
            result.set("resourceTemplates", Json::Arr(vec![]));
            send_result(&id, result);
        }
        "prompts/list" => {
            let mut result = Json::obj();
            result.set("prompts", Json::Arr(vec![]));
            send_result(&id, result);
        }
        "logging/setLevel" => {
            if let Some(level) = params.get("level").and_then(Json::as_str) {
                ctx.logging_level = level.to_string();
            }
            send_result(&id, Json::obj());
        }
        "completion/complete" => {
            let mut completion = Json::obj();
            completion
                .set("values", Json::Arr(vec![]))
                .set("total", Json::Int(0))
                .set("hasMore", Json::Bool(false));
            let mut result = Json::obj();
            result.set("completion", completion);
            send_result(&id, result);
        }
        other => send_error(&id, -32601, &format!("method not found: {other}")),
    }
}

/// Run the MCP server until stdin closes.
pub fn start(cwd: Option<PathBuf>, project_path: Option<PathBuf>) -> Result<()> {
    let ctx = Context {
        cwd: cwd.unwrap_or_else(|| std::env::current_dir().unwrap_or_default()),
        project_path,
        logging_level: "info".to_string(),
    };
    let catalogue = catalogue()?;
    let stdin = io::stdin();
    let mut ctx = ctx;
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| LogicError::io(format!("cannot read stdin: {e}")))?;
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            continue;
        }
        let message = match parse(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if message.as_obj().is_none() {
            send_error(&Json::Null, -32600, "invalid JSON-RPC message");
            continue;
        }
        handle_message(&message, &mut ctx, &catalogue);
    }
    Ok(())
}
