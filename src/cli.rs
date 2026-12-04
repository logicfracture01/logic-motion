//! Command-line parsing and dispatch.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::json::Json;
use crate::project::{comp_duration, CreateOptions, Project, PROJECT_FILE};
use crate::util::{parse_time, LogicError, Result};

pub const HELP: &str = "\
logic-motion — motion graphics and video from JSON

USAGE
  logic-motion <command> [options]

COMMANDS
  init [dir]        create a new project.json
  info              show the project summary
  check             validate project.json and source paths
  doctor            report ffmpeg, rsvg-convert and the render budget
  comp              list, add, set or remove compositions
  layer             add, list, get, set, move, duplicate or remove layers
  key               set, list or remove keyframes
  expr              set or remove expressions
  effect            add or remove effects
  mask              add or remove masks
  marker            add, list or remove timeline markers
  captions          export markers as SRT/WebVTT subtitles
  batch             apply many operations from JSON
  undo              step back one edit
  validate          check project.json
  fonts             list installed font families
  still             render one frame to PNG/JPG
  render            render a video or an image sequence
  preview           fast half-size preview render
  schema            print the format reference (JSON)
  mcp               start the MCP server (stdio)
  version           print the version
  help              this text

GLOBAL OPTIONS
  --project <dir>   operate on a project in another directory
  --comp <id|name>  choose a composition (default: the first)
  --json            machine-readable output on stdout
";

#[derive(Debug, Default, Clone)]
pub struct Args {
    pub positional: Vec<String>,
    pub flags: Vec<(String, Option<String>)>,
    pub json: bool,
}

impl Args {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| v.as_deref())
    }
    pub fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(k, _)| k == name)
    }
}

pub fn parse_args(argv: &[String]) -> Args {
    let mut out = Args::default();
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if let Some(rest) = a.strip_prefix("--") {
            if rest == "json" {
                out.json = true;
                i += 1;
                continue;
            }
            if let Some((k, v)) = rest.split_once('=') {
                out.flags.push((k.to_string(), Some(v.to_string())));
                i += 1;
                continue;
            }
            let takes_value = !matches!(
                rest,
                "help"
                    | "version"
                    | "force"
                    | "resume"
                    | "cache"
                    | "all"
                    | "refresh"
                    | "quiet"
                    | "guide"
                    | "solo"
                    | "mute"
                    | "audio"
                    | "normalize"
                    | "no-audio"
                    | "keep-temp"
                    | "motion-blur"
                    | "invert"
                    | "inverted"
            );
            if takes_value && i + 1 < argv.len() && !argv[i + 1].starts_with("--") {
                out.flags.push((rest.to_string(), Some(argv[i + 1].clone())));
                i += 2;
            } else {
                out.flags.push((rest.to_string(), None));
                i += 1;
            }
        } else if a.starts_with('-') && a.len() == 2 && a != "-" {
            let name = match a.as_str() {
                "-o" => "out",
                "-c" => "comp",
                "-j" => "jobs",
                "-d" => "duration",
                _ => {
                    out.positional.push(a.clone());
                    i += 1;
                    continue;
                }
            };
            if i + 1 < argv.len() {
                out.flags.push((name.to_string(), Some(argv[i + 1].clone())));
                i += 2;
            } else {
                out.flags.push((name.to_string(), None));
                i += 1;
            }
        } else {
            out.positional.push(a.clone());
            i += 1;
        }
    }
    out
}

pub fn run(argv: &[String]) -> i32 {
    let args = parse_args(argv);
    let command = args
        .positional
        .first()
        .cloned()
        .unwrap_or_else(|| "help".into());
    match execute(&command, &args) {
        Ok(()) => 0,
        Err(e) => {
            if args.json {
                let mut err = Json::obj();
                err.set("ok", Json::Bool(false));
                let mut inner = Json::obj();
                inner
                    .set("code", Json::str(e.code))
                    .set("message", Json::str(&e.message));
                err.set("error", inner);
                println!("{}", err.stringify());
            } else {
                eprintln!("error: {}", e.message);
            }
            e.exit_code()
        }
    }
}

impl LogicError {
    fn exit_code(&self) -> i32 {
        if self.code == "E_USAGE" {
            2
        } else {
            1
        }
    }
}

fn execute(command: &str, args: &Args) -> Result<()> {
    match command {
        "help" | "-h" | "--help" => {
            print!("{HELP}");
            Ok(())
        }
        "version" | "-V" | "--version" => {
            println!("logic-motion {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "init" => init(args),
        "info" => info(args),
        "check" => check(args),
        "project" => command_project(args),
        "comp" | "composition" => command_comp(args),
        "layer" | "layers" => command_layer(args),
        "ls" => run_edit("layer.list", &Json::obj(), args),
        "key" | "keyframe" => command_key(args),
        "expr" | "expression" => command_expr(args),
        "effect" | "fx" => command_effect(args),
        "mask" => command_mask(args),
        "marker" => command_marker(args),
        "captions" | "subtitles" => command_captions(args),
        "undo" => run_edit("undo", &Json::obj(), args),
        "validate" => run_edit("validate", &Json::obj(), args),
        "cache" => command_cache(args),
        "batch" | "apply" => command_batch(args),
        "fonts" => command_fonts(args),
        "examples" => command_examples(args),
        "doctor" => doctor(args),
        "mcp" => {
            let cwd = std::env::current_dir().ok();
            let project = if args.get("project").is_some() {
                Some(project_path(args))
            } else {
                None
            };
            crate::mcp::start(cwd, project)
        }
        "still" => still(args),
        "render" => render(args),
        "preview" => preview(args),
        "svg" => svg(args),
        "schema" => {
            if args.json {
                println!("{}", crate::schema::schema_json());
            } else {
                print_schema();
            }
            Ok(())
        }
        other => Err(LogicError::usage(format!("unknown command: {other}"))),
    }
}

fn project_path(args: &Args) -> PathBuf {
    match args.get("project") {
        Some(p) => {
            let path = Path::new(p);
            if path.is_dir() || !p.ends_with(".json") {
                path.join(PROJECT_FILE)
            } else {
                path.to_path_buf()
            }
        }
        None => find_project(&std::env::current_dir().unwrap_or_default()),
    }
}

fn find_project(start: &Path) -> PathBuf {
    let mut dir = start.to_path_buf();
    loop {
        let candidate = dir.join(PROJECT_FILE);
        if candidate.exists() {
            return candidate;
        }
        if !dir.pop() {
            return start.join(PROJECT_FILE);
        }
    }
}

fn parse_size_arg(value: &str) -> Result<(f64, f64)> {
    let (w, h) = value
        .split_once(['x', 'X', ':'])
        .ok_or_else(|| LogicError::usage(format!("invalid size \"{value}\" (expected WxH)")))?;
    let width: f64 = w
        .trim()
        .parse()
        .map_err(|_| LogicError::usage(format!("invalid size \"{value}\"")))?;
    let height: f64 = h
        .trim()
        .parse()
        .map_err(|_| LogicError::usage(format!("invalid size \"{value}\"")))?;
    if width < 2.0 || height < 2.0 {
        return Err(LogicError::usage("size must be at least 2x2"));
    }
    Ok((width, height))
}

fn init(args: &Args) -> Result<()> {
    let dir = args
        .positional
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let (width, height) = match args.get("size") {
        Some(s) => {
            let (w, h) = parse_size_arg(s)?;
            (Some(w), Some(h))
        }
        None => (None, None),
    };
    let opts = CreateOptions {
        name: args.get("name").map(str::to_string),
        width,
        height,
        fps: args.get("fps").map(|v| v.parse().unwrap_or(30.0)),
        duration: args.get("duration").map(|v| parse_time(v)).transpose()?,
        background: None,
        comp_id: args.get("comp-id").map(str::to_string),
        comp_name: args.get("comp-name").map(str::to_string),
    };
    let project = Project::create(&dir, &opts)?;
    let comp = project.comp("main")?;
    if args.json {
        let mut out = Json::obj();
        out.set("ok", Json::Bool(true))
            .set("project", Json::str(project.file.to_string_lossy()))
            .set("comp", comp.clone());
        println!("{}", out.stringify());
    } else {
        println!("created {}", project.file.display());
        println!(
            "  {}x{} @ {} fps, {}s",
            comp.get("width").and_then(Json::as_f64).unwrap_or(0.0),
            comp.get("height").and_then(Json::as_f64).unwrap_or(0.0),
            comp.get("fps").and_then(Json::as_f64).unwrap_or(0.0),
            comp.get("duration").and_then(Json::as_f64).unwrap_or(0.0)
        );
    }
    Ok(())
}

fn info(args: &Args) -> Result<()> {
    let project = Project::load(&project_path(args))?;
    let mut comps_out = Vec::new();
    for comp in project.comps() {
        let layers = comp.get("layers").and_then(Json::as_arr).map(Vec::len).unwrap_or(0);
        let mut c = Json::obj();
        c.set("id", comp.get("id").cloned().unwrap_or(Json::Null))
            .set("name", comp.get("name").cloned().unwrap_or(Json::Null))
            .set(
                "width",
                comp.get("width").cloned().unwrap_or(Json::Null),
            )
            .set(
                "height",
                comp.get("height").cloned().unwrap_or(Json::Null),
            )
            .set("fps", comp.get("fps").cloned().unwrap_or(Json::Null))
            .set("duration", Json::num(comp_duration(comp)))
            .set("layers", Json::Int(layers as i64));
        comps_out.push(c);
    }
    if args.json {
        let mut out = Json::obj();
        out.set("ok", Json::Bool(true))
            .set("project", Json::str(project.file.to_string_lossy()))
            .set("name", project.data.get("name").cloned().unwrap_or(Json::Null))
            .set("comps", Json::Arr(comps_out));
        println!("{}", out.stringify());
    } else {
        println!("{}", project.file.display());
        println!(
            "  name    {}",
            project.data.get("name").and_then(Json::as_str).unwrap_or("")
        );
        for (i, c) in comps_out.iter().enumerate() {
            if i == 1 {
                println!("  comps");
            }
            println!(
                "    {}  {}x{} @{}fps  {}s  {} layers",
                c.get("name").and_then(Json::as_str).unwrap_or(""),
                c.get("width").and_then(Json::as_f64).unwrap_or(0.0) as i64,
                c.get("height").and_then(Json::as_f64).unwrap_or(0.0) as i64,
                c.get("fps").and_then(Json::as_f64).unwrap_or(0.0),
                c.get("duration").and_then(Json::as_f64).unwrap_or(0.0),
                c.get("layers").and_then(Json::as_i64).unwrap_or(0)
            );
        }
    }
    Ok(())
}

fn check(args: &Args) -> Result<()> {
    let project = Project::load(&project_path(args))?;
    let mut missing = Vec::new();
    for comp in project.comps() {
        if let Some(layers) = comp.get("layers").and_then(Json::as_arr) {
            for layer in layers {
                for (kind, src) in [
                    ("media", layer.get("media").and_then(|m| m.get("src"))),
                    ("audio", layer.get("audio").and_then(|m| m.get("src"))),
                ] {
                    if let Some(src) = src.and_then(Json::as_str) {
                        if !src.starts_with("data:") && !project.resolve(src).exists() {
                            missing.push(format!("{kind}: {src}"));
                        }
                    }
                }
            }
        }
    }
    if missing.is_empty() {
        if args.json {
            let mut out = Json::obj();
            out.set("ok", Json::Bool(true)).set("project", Json::str(project.file.to_string_lossy()));
            println!("{}", out.stringify());
        } else {
            println!("ok  {}", project.file.display());
        }
        Ok(())
    } else {
        Err(LogicError::not_found(format!(
            "missing source files:\n{}",
            missing.join("\n")
        )))
    }
}

fn doctor(args: &Args) -> Result<()> {
    let ffmpeg = version_of("ffmpeg", &["-version"]);
    let rsvg = version_of("rsvg-convert", &["--version"]);
    let ffprobe = version_of("ffprobe", &["-version"]);
    let ok = ffmpeg.is_some() && rsvg.is_some();
    if args.json {
        let mut out = Json::obj();
        out.set("ok", Json::Bool(ok))
            .set("node", Json::str(std::env::var("NODE").unwrap_or_else(|_| "not required".into())))
            .set(
                "platform",
                Json::str(format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
            )
            .set("ffmpeg", opt_str(ffmpeg))
            .set("ffprobe", opt_str(ffprobe))
            .set("rsvg", opt_str(rsvg));
        println!("{}", out.stringify());
    } else {
        println!("Environment");
        println!(
            "  platform      {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        println!(
            "  ffmpeg        {}",
            ffmpeg.as_deref().unwrap_or("missing")
        );
        println!(
            "  ffprobe       {}",
            ffprobe.as_deref().unwrap_or("missing")
        );
        println!(
            "  rsvg-convert  {}",
            rsvg.as_deref().unwrap_or("missing")
        );
        println!("  status        {}", if ok { "ready" } else { "missing tools" });
        if !ok {
            println!("\ninstall: pkg install ffmpeg librsvg");
        }
    }
    if ok {
        Ok(())
    } else {
        Err(LogicError::new("E_TOOLS", "missing required tools"))
    }
}

fn load_project(args: &Args) -> Result<Project> {
    Project::load(&project_path(args))
}

fn selected_comp<'a>(args: &Args, project: &'a Project) -> Result<&'a Json> {
    match args.get("comp") {
        Some(name) => crate::project::resolve_comp(&project.data, name),
        None => project
            .comps()
            .first()
            .ok_or_else(|| LogicError::not_found("project has no compositions")),
    }
}

fn flag_f64(args: &Args, name: &str) -> Result<Option<f64>> {
    match args.get(name) {
        None => Ok(None),
        Some(raw) => raw
            .parse()
            .map(Some)
            .map_err(|_| LogicError::usage(format!("--{name} must be a number, got \"{raw}\""))),
    }
}

fn size_flags(args: &Args) -> Result<(Option<f64>, Option<f64>)> {
    if let Some(size) = args.get("size") {
        let (w, h) = parse_size_arg(size)?;
        return Ok((Some(w), Some(h)));
    }
    Ok((flag_f64(args, "width")?, flag_f64(args, "height")?))
}

fn print_json_with_ok(info: &Json) {
    let mut out = Json::obj();
    out.set("ok", Json::Bool(true));
    if let Some(obj) = info.as_obj() {
        for (k, v) in obj {
            out.set(k, v.clone());
        }
    }
    println!("{}", out.stringify());
}

fn svg(args: &Args) -> Result<()> {
    let project = load_project(args)?;
    let comp = selected_comp(args, &project)?;
    let at = match args.get("at").or_else(|| args.get("time")) {
        Some(raw) => parse_time(raw)?,
        None => 0.0,
    };
    let (width, height) = size_flags(args)?;
    let fps = comp.get("fps").and_then(Json::as_f64).unwrap_or(30.0);
    let assets = crate::assets::prepare_still_assets(&project, comp, at, None)?;
    let svg = crate::scene::render_frame_svg(
        &project,
        comp,
        at,
        assets,
        &crate::scene::FrameOptions {
            width,
            height,
            frame_index: (at * fps).round() as i64,
            fps,
        },
    )?;
    print!("{svg}");
    Ok(())
}

fn still(args: &Args) -> Result<()> {    let project = load_project(args)?;
    let comp = selected_comp(args, &project)?;
    let at = match args.get("at").or_else(|| args.get("time")) {
        Some(raw) => Some(parse_time(raw)?),
        None => None,
    };
    let (width, height) = size_flags(args)?;
    let scale = flag_f64(args, "scale")?.unwrap_or(1.0);
    let opts = crate::render::StillOptions {
        out: args.get("out").map(PathBuf::from),
        at,
        time: None,
        scale,
        width,
        height,
    };
    let info = crate::render::render_still(&project, comp, &opts, None)?;
    if args.json {
        print_json_with_ok(&info);
    } else {
        println!(
            "wrote {} ({}x{}, {}s, {:.1} KB)",
            info.get("out").and_then(Json::as_str).unwrap_or(""),
            info.get("width").and_then(Json::as_f64).unwrap_or(0.0) as i64,
            info.get("height").and_then(Json::as_f64).unwrap_or(0.0) as i64,
            info.get("time").and_then(Json::as_f64).unwrap_or(0.0),
            info.get("size").and_then(Json::as_f64).unwrap_or(0.0) / 1024.0
        );
    }
    Ok(())
}

fn render(args: &Args) -> Result<()> {
    let project = load_project(args)?;
    let comp = selected_comp(args, &project)?;
    let out = args
        .get("out")
        .map(PathBuf::from)
        .or_else(|| args.positional.get(1).map(PathBuf::from))
        .ok_or_else(|| LogicError::usage("render needs --out <file> (or a positional path)"))?;
    let (width, height) = size_flags(args)?;
    let limit = match args.get("limit") {
        Some(raw) => crate::limiter::parse_limit(raw)?,
        None => project
            .data
            .get("settings")
            .and_then(|s| s.get("limit"))
            .cloned()
            .unwrap_or_else(Json::obj),
    };
    let json = args.json;
    let mut on_log: Option<Box<dyn FnMut(&str)>> = if json {
        None
    } else {
        Some(Box::new(|message: &str| {
            eprintln!("  {message}");
        }))
    };
    let mut on_progress: Option<Box<dyn FnMut(crate::render::Progress)>> = if json {
        None
    } else {
        Some(Box::new(|p: crate::render::Progress| {
            eprint!(
                "\r  frame {}/{} ({:.0}%)",
                p.frame, p.total, p.percent
            );
        }))
    };
    let mut opts = crate::render::VideoOptions {
        out,
        width,
        height,
        fps: flag_f64(args, "fps")?,
        crf: flag_f64(args, "crf")?,
        preset: args.get("preset").map(str::to_string),
        encoder: args.get("encoder").map(str::to_string),
        bitrate: args.get("bitrate").map(str::to_string),
        jobs: flag_f64(args, "jobs")?,
        audio: !args.has("no-audio"),
        normalize_audio: args.has("normalize"),
        lufs: flag_f64(args, "lufs")?,
        true_peak: flag_f64(args, "true-peak")?,
        range: args.get("range").map(str::to_string),
        from: args.get("from").map(str::to_string),
        to: args.get("to").map(str::to_string),
        frames: flag_f64(args, "frames")?,
        resume: args.has("resume"),
        cache: args.has("cache"),
        cache_dir: args.get("cache-dir").map(PathBuf::from),
        limit,
        keep_temp: args.has("keep-temp"),
        on_log: on_log.take(),
        on_progress: on_progress.take(),
    };
    let info = crate::render::render_video(&project, comp, &mut opts)?;
    if !json {
        eprintln!();
        if info.get("sequence").and_then(Json::as_bool) == Some(true) {
            println!(
                "wrote {} frames to {}",
                info.get("frames").and_then(Json::as_i64).unwrap_or(0),
                info.get("out").and_then(Json::as_str).unwrap_or("")
            );
        } else {
            println!(
                "wrote {} ({}x{} @ {}fps, {} frames, {:.1} MB)",
                info.get("out").and_then(Json::as_str).unwrap_or(""),
                info.get("width").and_then(Json::as_f64).unwrap_or(0.0) as i64,
                info.get("height").and_then(Json::as_f64).unwrap_or(0.0) as i64,
                info.get("fps").and_then(Json::as_f64).unwrap_or(0.0),
                info.get("frames").and_then(Json::as_i64).unwrap_or(0),
                info.get("size").and_then(Json::as_f64).unwrap_or(0.0) / (1024.0 * 1024.0)
            );
        }
    } else {
        print_json_with_ok(&info);
    }
    Ok(())
}

fn preview(args: &Args) -> Result<()> {
    let project = load_project(args)?;
    let comp = selected_comp(args, &project)?;
    let out = match args.get("out") {
        Some(raw) => PathBuf::from(raw),
        None => {
            let id = comp.get("id").and_then(Json::as_str).unwrap_or("comp");
            project.cache_dir().join(format!("preview-{id}.mp4"))
        }
    };
    let width = crate::util::even(
        comp.get("width").and_then(Json::as_f64).unwrap_or(1920.0) * 0.5,
    ) as f64;
    let height = crate::util::even(
        comp.get("height").and_then(Json::as_f64).unwrap_or(1080.0) * 0.5,
    ) as f64;
    let limit = match args.get("limit") {
        Some(raw) => crate::limiter::parse_limit(raw)?,
        None => project
            .data
            .get("settings")
            .and_then(|s| s.get("limit"))
            .cloned()
            .unwrap_or_else(Json::obj),
    };
    let json = args.json;
    let mut on_log: Option<Box<dyn FnMut(&str)>> = if json {
        None
    } else {
        Some(Box::new(|message: &str| {
            eprintln!("  {message}");
        }))
    };
    let mut opts = crate::render::VideoOptions {
        out,
        width: Some(width),
        height: Some(height),
        fps: flag_f64(args, "fps")?,
        crf: Some(30.0),
        preset: Some("ultrafast".to_string()),
        encoder: None,
        bitrate: None,
        jobs: flag_f64(args, "jobs")?,
        audio: !args.has("no-audio"),
        normalize_audio: args.has("normalize"),
        lufs: flag_f64(args, "lufs")?,
        true_peak: flag_f64(args, "true-peak")?,
        range: args.get("range").map(str::to_string),
        from: args.get("from").map(str::to_string),
        to: args.get("to").map(str::to_string),
        frames: flag_f64(args, "frames")?,
        resume: args.has("resume"),
        cache: args.has("cache"),
        cache_dir: args.get("cache-dir").map(PathBuf::from),
        limit,
        keep_temp: args.has("keep-temp"),
        on_log: on_log.take(),
        on_progress: None,
    };
    let info = crate::render::render_video(&project, comp, &mut opts)?;
    if json {
        print_json_with_ok(&info);
    } else {
        eprintln!();
        println!(
            "wrote preview {} ({}x{})",
            info.get("out").and_then(Json::as_str).unwrap_or(""),
            info.get("width").and_then(Json::as_f64).unwrap_or(0.0) as i64,
            info.get("height").and_then(Json::as_f64).unwrap_or(0.0) as i64
        );
    }
    Ok(())
}

/* ---------------- editing commands ---------------- */

fn set_num_flag(out: &mut Json, args: &Args, flag: &str, key: &str) -> Result<()> {
    if let Some(raw) = args.get(flag) {
        let n: f64 = raw
            .trim()
            .parse()
            .map_err(|_| LogicError::usage(format!("--{flag} must be a number")))?;
        out.set(key, Json::num(n));
    }
    Ok(())
}

fn set_time_flag(out: &mut Json, args: &Args, flag: &str, key: &str) -> Result<()> {
    if let Some(raw) = args.get(flag) {
        out.set(key, Json::num(parse_time(raw)?));
    }
    Ok(())
}

fn set_str_flag(out: &mut Json, args: &Args, flag: &str, key: &str) {
    if let Some(raw) = args.get(flag) {
        out.set(key, Json::str(raw));
    }
}

fn set_json_flag(out: &mut Json, args: &Args, flag: &str, key: &str) {
    if let Some(raw) = args.get(flag) {
        out.set(key, crate::util::parse_value(&Json::str(raw)));
    }
}

fn set_bool_flag(out: &mut Json, args: &Args, flag: &str, key: &str) {
    if args.has(flag) {
        out.set(key, Json::Bool(true));
    }
}

fn positional(args: &Args, index: usize) -> Option<&str> {
    args.positional.get(index).map(String::as_str)
}

fn joined(args: &Args, from: usize) -> Option<String> {
    if args.positional.len() <= from {
        return None;
    }
    Some(args.positional[from..].join(" "))
}

fn run_edit(name: &str, params: &Json, args: &Args) -> Result<()> {
    let path = project_path(args);
    let mut project = Project::load(&path)?;
    let mutating = crate::ops::is_mutating(name);
    let snapshot = if mutating {
        Some(project.snapshot(name)?)
    } else {
        None
    };
    match crate::ops::execute(&mut project, name, params) {
        Ok(result) => {
            if mutating {
                project.save()?;
            }
            print_result(name, &result, args.json);
            Ok(())
        }
        Err(e) => {
            if let Some(snap) = snapshot {
                let _ = fs::remove_file(project.history_dir().join(snap));
            }
            Err(e)
        }
    }
}

fn print_result(name: &str, result: &Json, json: bool) {
    let op = crate::ops::op_name(name);
    if json {
        if result.as_obj().is_some() {
            let mut out = Json::obj();
            out.set("ok", Json::Bool(true));
            if let Some(obj) = result.as_obj() {
                for (k, v) in obj {
                    out.set(k, v.clone());
                }
            }
            println!("{}", out.stringify());
        } else {
            println!("{}", result.stringify());
        }
        return;
    }
    match op {
        "layer.add" | "layer.get" | "layer.duplicate" => {
            println!(
                "✓ {}  {}",
                result.get("name").and_then(Json::as_str).unwrap_or(""),
                result.get("id").and_then(Json::as_str).unwrap_or("")
            );
            println!(
                "  type         {}\n  timeline     {}:00 → {}s",
                result.get("type").and_then(Json::as_str).unwrap_or(""),
                result.get("start").and_then(Json::as_f64).unwrap_or(0.0),
                result.get("duration").and_then(Json::as_f64).unwrap_or(0.0)
            );
        }
        "layer.list" => {
            println!(
                "{}  · {} layers",
                result.get("comp").and_then(Json::as_str).unwrap_or(""),
                result
                    .get("layers")
                    .and_then(Json::as_arr)
                    .map(|a| a.len())
                    .unwrap_or(0)
            );
            if let Some(layers) = result.get("layers").and_then(Json::as_arr) {
                for l in layers {
                    println!(
                        "  {}  {}  {}  {}",
                        l.get("number").and_then(Json::as_i64).unwrap_or(0),
                        l.get("id").and_then(Json::as_str).unwrap_or(""),
                        l.get("type").and_then(Json::as_str).unwrap_or(""),
                        l.get("name").and_then(Json::as_str).unwrap_or("")
                    );
                }
            }
        }
        "comp.list" => {
            if let Some(comps) = result.as_arr() {
                for c in comps {
                    println!(
                        "{}  {}x{} @ {}fps  {}",
                        c.get("id").and_then(Json::as_str).unwrap_or(""),
                        c.get("width").and_then(Json::as_f64).unwrap_or(0.0),
                        c.get("height").and_then(Json::as_f64).unwrap_or(0.0),
                        c.get("fps").and_then(Json::as_f64).unwrap_or(0.0),
                        c.get("name").and_then(Json::as_str).unwrap_or("")
                    );
                }
            }
        }
        "validate" => {
            println!(
                "valid — {} composition(s), {} layer(s)",
                result.get("comps").and_then(Json::as_i64).unwrap_or(0),
                result.get("layers").and_then(Json::as_i64).unwrap_or(0)
            );
        }
        "undo" => {
            println!(
                "undid {}",
                result.get("undone").and_then(Json::as_str).unwrap_or("")
            );
        }
        "marker.add" => {
            if let Some(m) = result.get("marker") {
                println!(
                    "marker {} @ {}s",
                    m.get("name").and_then(Json::as_str).unwrap_or(""),
                    m.get("time").and_then(Json::as_f64).unwrap_or(0.0)
                );
            } else {
                println!("{}", result.pretty());
            }
        }
        "marker.list" => {
            let markers = result
                .get("markers")
                .and_then(Json::as_arr)
                .cloned()
                .unwrap_or_default();
            if markers.is_empty() {
                println!("no markers");
            } else {
                for m in markers {
                    println!(
                        "  {}  {}",
                        m.get("time").and_then(Json::as_f64).unwrap_or(0.0),
                        m.get("name").and_then(Json::as_str).unwrap_or("")
                    );
                }
            }
        }
        "cache.clear" => {
            println!(
                "cleared {}",
                result.get("cache").and_then(Json::as_str).unwrap_or("")
            );
        }
        "captions" => {
            println!(
                "captions: {} ({} cue(s), {})",
                result.get("out").and_then(Json::as_str).unwrap_or(""),
                result.get("cues").and_then(Json::as_i64).unwrap_or(0),
                result.get("format").and_then(Json::as_str).unwrap_or("srt")
            );
        }
        _ => println!("{}", result.pretty()),
    }
}

fn command_project(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("info");
    match sub {
        "set" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "name", "name");
            set_num_flag(&mut p, args, "jobs", "jobs")?;
            set_str_flag(&mut p, args, "cache", "cache");
            run_edit("project.set", &p, args)
        }
        _ => run_edit("project.info", &Json::obj(), args),
    }
}

fn command_comp(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("ls");
    match sub {
        "ls" | "list" => run_edit("comp.list", &Json::obj(), args),
        "add" | "new" => {
            let mut p = Json::obj();
            if let Some(id) = positional(args, 2) {
                p.set("id", Json::str(id));
            }
            if let Some(name) = positional(args, 3).or_else(|| args.get("name")) {
                p.set("name", Json::str(name));
            }
            set_str_flag(&mut p, args, "size", "size");
            set_num_flag(&mut p, args, "width", "width")?;
            set_num_flag(&mut p, args, "height", "height")?;
            set_num_flag(&mut p, args, "fps", "fps")?;
            set_time_flag(&mut p, args, "duration", "duration")?;
            if let Some(bg) = args.get("background").or_else(|| args.get("bg")) {
                p.set("background", Json::str(bg));
            }
            run_edit("comp.add", &p, args)
        }
        "set" => {
            let mut p = Json::obj();
            if let Some(id) = positional(args, 2) {
                p.set("comp", Json::str(id));
            }
            set_str_flag(&mut p, args, "name", "name");
            set_str_flag(&mut p, args, "size", "size");
            set_num_flag(&mut p, args, "width", "width")?;
            set_num_flag(&mut p, args, "height", "height")?;
            set_num_flag(&mut p, args, "fps", "fps")?;
            set_time_flag(&mut p, args, "duration", "duration")?;
            if let Some(bg) = args.get("background").or_else(|| args.get("bg")) {
                p.set("background", Json::str(bg));
            }
            set_json_flag(&mut p, args, "vignette", "vignette");
            set_json_flag(&mut p, args, "grain", "grain");
            run_edit("comp.set", &p, args)
        }
        "rm" | "remove" => {
            let mut p = Json::obj();
            if let Some(id) = positional(args, 2) {
                p.set("comp", Json::str(id));
            }
            run_edit("comp.remove", &p, args)
        }
        other => Err(LogicError::usage(format!(
            "unknown comp command \"{other}\". Try: ls | add | set | rm"
        ))),
    }
}

fn command_layer(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("ls");
    match sub {
        "ls" | "list" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            run_edit("layer.list", &p, args)
        }
        "add" | "new" => run_edit("layer.add", &layer_add_params(args)?, args),
        "get" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            run_edit("layer.get", &p, args)
        }
        "set" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            if let Some(prop) = positional(args, 3) {
                p.set("property", Json::str(prop));
            }
            if let Some(value) = joined(args, 4).or_else(|| args.get("value").map(str::to_string)) {
                p.set("value", crate::util::parse_value(&Json::str(value)));
            }
            set_json_flag(&mut p, args, "values", "values");
            run_edit("layer.set", &p, args)
        }
        "rm" | "remove" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            run_edit("layer.remove", &p, args)
        }
        "mv" | "move" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(from) = positional(args, 2) {
                p.set("from", crate::util::parse_value(&Json::str(from)));
            }
            if let Some(to) = positional(args, 3) {
                p.set("to", crate::util::parse_value(&Json::str(to)));
            }
            run_edit("layer.move", &p, args)
        }
        "dup" | "duplicate" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            run_edit("layer.duplicate", &p, args)
        }
        other => Err(LogicError::usage(format!(
            "unknown layer command \"{other}\". Try: add | ls | get | set | mv | dup | rm"
        ))),
    }
}

fn layer_add_params(args: &Args) -> Result<Json> {
    let ty = positional(args, 2)
        .map(str::to_string)
        .or_else(|| args.get("type").map(str::to_string))
        .ok_or_else(|| {
            LogicError::usage(
                "layer add needs a type: solid, shape, text, image, video, precomp, audio, null, adjustment, camera or particles",
            )
        })?;
    let mut p = Json::obj();
    p.set("type", Json::str(ty.clone()));
    if let Some(name) = positional(args, 3).or_else(|| args.get("name")) {
        p.set("name", Json::str(name));
    }
    set_str_flag(&mut p, args, "comp", "comp");
    set_num_flag(&mut p, args, "index", "index")?;
    set_time_flag(&mut p, args, "at", "at")?;
    set_time_flag(&mut p, args, "start", "start")?;
    set_time_flag(&mut p, args, "duration", "duration")?;
    set_time_flag(&mut p, args, "in", "in")?;
    set_num_flag(&mut p, args, "speed", "speed")?;
    for (flag, key) in [
        ("rotation", "rotation"),
        ("opacity", "opacity"),
        ("z", "z"),
        ("width", "width"),
        ("height", "height"),
        ("sides", "sides"),
        ("inner", "inner"),
        ("radius", "radius"),
        ("count", "count"),
        ("life", "life"),
        ("spread", "spread"),
        ("jitter", "jitter"),
        ("seed", "seed"),
        ("zoom", "zoom"),
        ("focus", "focus"),
        ("aperture", "aperture"),
        ("volume", "volume"),
    ] {
        set_num_flag(&mut p, args, flag, key)?;
    }
    for (flag, key) in [
        ("position", "position"),
        ("anchor", "anchor"),
        ("scale", "scale"),
        ("blend", "blend"),
        ("parent", "parent"),
        ("src", "src"),
        ("fit", "fit"),
        ("text", "text"),
        ("font", "font"),
        ("weight", "weight"),
        ("style", "style"),
        ("color", "color"),
        ("align", "align"),
        ("baseline", "baseline"),
        ("kind", "kind"),
        ("shape", "shape"),
        ("path", "path"),
        ("fill", "fill"),
        ("stroke", "stroke"),
        ("dash", "dash"),
        ("linecap", "linecap"),
        ("offset", "offset"),
        ("precomp", "precomp"),
        ("velocity", "velocity"),
        ("gravity", "gravity"),
        ("emitter", "emitter"),
        ("particle-color", "particleColor"),
        ("particle-shape", "particleShape"),
        ("text-path", "textPath"),
    ] {
        set_str_flag(&mut p, args, flag, key);
    }
    for (flag, key) in [
        ("markers", "markers"),
        ("points", "points"),
        ("shadow", "shadow"),
        ("animators", "animators"),
        ("colors", "colors"),
    ] {
        set_json_flag(&mut p, args, flag, key);
    }
    for flag in ["guide", "solo", "mute"] {
        set_bool_flag(&mut p, args, flag, flag);
    }
    if let Some(v) = args.get("font-size") {
        let n: f64 = v
            .parse()
            .map_err(|_| LogicError::usage("--font-size must be a number"))?;
        p.set("size", Json::num(n));
    }
    if let Some(v) = args.get("line-height") {
        let n: f64 = v
            .parse()
            .map_err(|_| LogicError::usage("--line-height must be a number"))?;
        p.set("lineHeight", Json::num(n));
    }
    if let Some(v) = args.get("tracking") {
        let n: f64 = v
            .trim()
            .parse()
            .map_err(|_| LogicError::usage("--tracking must be a number"))?;
        p.set("letterSpacing", Json::num(n));
    }
    if let Some(v) = args.get("max-width") {
        let n: f64 = v
            .parse()
            .map_err(|_| LogicError::usage("--max-width must be a number"))?;
        p.set("maxWidth", Json::num(n));
    }
    if let Some(v) = args.get("stroke-width") {
        let n: f64 = v
            .parse()
            .map_err(|_| LogicError::usage("--stroke-width must be a number"))?;
        p.set("strokeWidth", Json::num(n));
    }
    if let Some(v) = args.get("inner-radius") {
        let n: f64 = v
            .parse()
            .map_err(|_| LogicError::usage("--inner-radius must be a number"))?;
        p.set("innerRadius", Json::num(n));
    }
    if let Some(v) = args.get("fade-in") {
        p.set("fadeIn", Json::num(parse_time(v)?));
    }
    if let Some(v) = args.get("fade-out") {
        p.set("fadeOut", Json::num(parse_time(v)?));
    }
    if ty == "text" {
        if let Some(color) = args.get("color") {
            p.set("color", Json::str(color));
        }
    } else if let Some(color) = args.get("color") {
        if args.get("fill").is_none() {
            p.set("fill", Json::str(color));
        }
    }
    if args.has("mute") {
        let mut audio = Json::obj();
        audio.set("enabled", Json::Bool(false));
        p.set("audio", audio);
    }
    if let Some(v) = args.get("posterize") {
        let n: f64 = v
            .parse()
            .map_err(|_| LogicError::usage("--posterize must be a number"))?;
        p.set("posterizeTime", Json::num(n));
    }
    if args.has("motion-blur") {
        let shutter = args
            .get("mb-shutter")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.5);
        let samples = args
            .get("mb-samples")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(5.0);
        let mut mb = Json::obj();
        mb.set("shutter", Json::num(shutter))
            .set("samples", Json::Int(samples.round() as i64));
        p.set("motionBlur", mb);
    }
    if let Some(v) = args.get("trim") {
        let parts: Vec<f64> = v
            .split([',', ':'])
            .map(|x| x.trim().parse().unwrap_or(0.0))
            .collect();
        let mut trim = Json::obj();
        trim.set("start", Json::num(*parts.first().unwrap_or(&0.0)))
            .set("end", Json::num(*parts.get(1).unwrap_or(&100.0)))
            .set("offset", Json::num(*parts.get(2).unwrap_or(&0.0)));
        p.set("trim", trim);
    }
    if let Some(raw) = args.get("repeat") {
        let parsed = crate::util::parse_value(&Json::str(raw));
        match parsed {
            Json::Num(_) | Json::Int(_) => {
                let mut rep = Json::obj();
                rep.set("count", parsed);
                p.set("repeat", rep);
            }
            Json::Obj(_) => {
                p.set("repeat", parsed);
            }
            _ => return Err(LogicError::usage("--repeat needs a count or a JSON object")),
        }
    }
    if ty == "camera" {
        let mut cam = Json::obj();
        cam.set(
            "zoom",
            Json::num(args.get("zoom").and_then(|v| v.parse().ok()).unwrap_or(1000.0)),
        )
        .set(
            "focus",
            Json::num(args.get("focus").and_then(|v| v.parse().ok()).unwrap_or(1000.0)),
        )
        .set(
            "aperture",
            Json::num(
                args.get("aperture")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0),
            ),
        );
        p.set("camera", cam);
    }
    if ty == "particles" {
        let mut part = Json::obj();
        for (flag, key) in [
            ("count", "count"),
            ("life", "life"),
            ("spread", "spread"),
            ("jitter", "jitter"),
            ("seed", "seed"),
            ("particle-size", "size"),
            ("size-variance", "sizeVariance"),
        ] {
            if let Some(v) = args.get(flag) {
                let n: f64 = v
                    .parse()
                    .map_err(|_| LogicError::usage(format!("--{flag} must be a number")))?;
                part.set(key, Json::num(n));
            }
        }
        for (flag, key) in [
            ("velocity", "velocity"),
            ("gravity", "gravity"),
            ("emitter", "emitter"),
            ("particle-color", "color"),
            ("particle-shape", "shape"),
        ] {
            if let Some(v) = args.get(flag) {
                part.set(key, Json::str(v));
            }
        }
        if let Some(v) = args.get("colors") {
            part.set("colors", crate::util::parse_value(&Json::str(v)));
        }
        p.set("particles", part);
    }
    Ok(p)
}

fn command_key(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("ls");
    match sub {
        "ls" | "list" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            run_edit("keyframe.list", &p, args)
        }
        "set" | "add" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            if let Some(prop) = positional(args, 3) {
                p.set("property", Json::str(prop));
            }
            if let Some(time) = positional(args, 4) {
                p.set("time", Json::num(parse_time(time)?));
            }
            if let Some(value) = joined(args, 5) {
                p.set("value", crate::util::parse_value(&Json::str(value)));
            }
            set_str_flag(&mut p, args, "ease", "ease");
            run_edit("keyframe.set", &p, args)
        }
        "rm" | "remove" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            if let Some(prop) = positional(args, 3) {
                p.set("property", Json::str(prop));
            }
            if let Some(time) = positional(args, 4) {
                p.set("time", Json::num(parse_time(time)?));
            }
            run_edit("keyframe.remove", &p, args)
        }
        other => Err(LogicError::usage(format!(
            "unknown key command \"{other}\". Try: set | ls | rm"
        ))),
    }
}

fn command_expr(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("set");
    match sub {
        "set" | "add" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            if let Some(prop) = positional(args, 3) {
                p.set("property", Json::str(prop));
            }
            if let Some(expr) = joined(args, 4) {
                p.set("expression", Json::str(expr));
            }
            run_edit("expression.set", &p, args)
        }
        "rm" | "remove" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            if let Some(prop) = positional(args, 3) {
                p.set("property", Json::str(prop));
            }
            run_edit("expression.remove", &p, args)
        }
        other => Err(LogicError::usage(format!(
            "unknown expr command \"{other}\". Try: set | rm"
        ))),
    }
}

fn command_effect(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("add");
    match sub {
        "add" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            let effect_type = positional(args, 3).unwrap_or("");
            p.set("type", Json::str(effect_type));
            if let Some(params) = args.get("params") {
                p.set("params", crate::util::parse_value(&Json::str(params)));
            } else if let Some(def) = crate::effects::effect_def(effect_type) {
                let mut params = Json::obj();
                for (key, default) in def.params {
                    if let Some(raw) = args.get(key) {
                        if matches!(default, crate::effects::ParamDefault::Num(_)) {
                            let n: f64 = raw.parse().map_err(|_| {
                                LogicError::usage(format!("--{key} must be a number"))
                            })?;
                            params.set(key, Json::num(n));
                        } else {
                            params.set(key, Json::str(raw));
                        }
                    }
                }
                if !params.as_obj().map(|o| o.is_empty()).unwrap_or(true) {
                    p.set("params", params);
                }
            }
            run_edit("effect.add", &p, args)
        }
        "rm" | "remove" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            if let Some(which) = positional(args, 3) {
                let parsed = crate::util::parse_value(&Json::str(which));
                match parsed {
                    Json::Num(_) | Json::Int(_) => p.set("index", parsed),
                    _ => p.set("type", parsed),
                };
            }
            run_edit("effect.remove", &p, args)
        }
        other => Err(LogicError::usage(format!(
            "unknown effect command \"{other}\". Try: add | rm"
        ))),
    }
}

fn command_mask(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("add");
    match sub {
        "add" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            set_str_flag(&mut p, args, "kind", "kind");
            set_str_flag(&mut p, args, "shape", "shape");
            set_str_flag(&mut p, args, "mode", "mode");
            set_num_flag(&mut p, args, "width", "width")?;
            set_num_flag(&mut p, args, "height", "height")?;
            set_num_flag(&mut p, args, "radius", "radius")?;
            set_num_flag(&mut p, args, "feather", "feather")?;
            set_num_flag(&mut p, args, "opacity", "opacity")?;
            set_str_flag(&mut p, args, "path", "path");
            set_str_flag(&mut p, args, "offset", "offset");
            if args.has("inverted") || args.has("invert") {
                p.set("inverted", Json::Bool(true));
            }
            run_edit("mask.add", &p, args)
        }
        "rm" | "remove" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            if let Some(layer) = positional(args, 2) {
                p.set("layer", Json::str(layer));
            }
            if let Some(index) = positional(args, 3) {
                p.set("index", crate::util::parse_value(&Json::str(index)));
            }
            run_edit("mask.remove", &p, args)
        }
        other => Err(LogicError::usage(format!(
            "unknown mask command \"{other}\". Try: add | rm"
        ))),
    }
}

fn command_marker(args: &Args) -> Result<()> {
    let sub = positional(args, 1).unwrap_or("ls");
    match sub {
        "ls" | "list" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            set_str_flag(&mut p, args, "layer", "layer");
            run_edit("marker.list", &p, args)
        }
        "add" | "set" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            set_str_flag(&mut p, args, "layer", "layer");
            if let Some(time) = positional(args, 2) {
                p.set("time", Json::num(parse_time(time)?));
            }
            set_str_flag(&mut p, args, "name", "name");
            set_time_flag(&mut p, args, "duration", "duration")?;
            set_str_flag(&mut p, args, "color", "color");
            run_edit("marker.add", &p, args)
        }
        "rm" | "remove" => {
            let mut p = Json::obj();
            set_str_flag(&mut p, args, "comp", "comp");
            set_str_flag(&mut p, args, "layer", "layer");
            if let Some(which) = positional(args, 2) {
                p.set("index", crate::util::parse_value(&Json::str(which)));
            } else if let Some(which) = args.get("index") {
                p.set("index", crate::util::parse_value(&Json::str(which)));
            }
            run_edit("marker.remove", &p, args)
        }
        other => Err(LogicError::usage(format!(
            "unknown marker command \"{other}\". Try: add | ls | rm"
        ))),
    }
}

fn print_schema() {
    println!("logic-motion schema");
    println!("  Full machine-readable schema: lm schema --json");
    println!();
    for (key, value) in [
        ("layers", "solid shape text image video precomp audio"),
        (
            "animate",
            "transform.*, text.size, shape.width, effects[n].*, masks[n].*, audio.volume",
        ),
        (
            "keyframes",
            "{ \"transform.rotation\": [{\"t\":0,\"v\":-8,\"ease\":\"easeOut\"},{\"t\":1,\"v\":0}] }",
        ),
        (
            "expressions",
            "t, lt, value, wiggle(2,10), clamp((t-0.3)/0.6,0,1)",
        ),
        (
            "effects",
            "blur shadow glow brightness contrast saturation hue grayscale sepia invert tint grain",
        ),
        (
            "mattes",
            "{ \"matte\": { \"source\": \"<layer id>\", \"mode\": \"alpha\" } }",
        ),
        (
            "blends",
            "normal multiply screen overlay add darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity",
        ),
    ] {
        println!("{key:<12}{value}");
    }
    println!();
    println!("example project: lm examples  ·  lm schema --json > schema.json");
}

fn command_captions(args: &Args) -> Result<()> {
    let mut p = Json::obj();
    set_str_flag(&mut p, args, "comp", "comp");
    set_str_flag(&mut p, args, "layer", "layer");
    if let Some(comp) = positional(args, 1) {
        p.set("comp", Json::str(comp));
    }
    set_str_flag(&mut p, args, "out", "out");
    set_str_flag(&mut p, args, "format", "format");
    set_time_flag(&mut p, args, "default-duration", "defaultDuration")?;
    run_edit("captions", &p, args)
}

fn command_cache(args: &Args) -> Result<()> {    match positional(args, 1).unwrap_or("") {
        "clear" | "rm" => run_edit("cache.clear", &Json::obj(), args),
        other => Err(LogicError::usage(format!(
            "unknown cache command \"{other}\". Try: cache clear"
        ))),
    }
}

fn command_batch(args: &Args) -> Result<()> {
    let source = args
        .get("file")
        .map(str::to_string)
        .or_else(|| positional(args, 1).map(str::to_string))
        .ok_or_else(|| LogicError::usage("batch needs a JSON file, - for stdin, or inline JSON"))?;
    let raw = if source == "-" {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
            .map_err(|e| LogicError::io(format!("cannot read stdin: {e}")))?;
        text
    } else if source.trim_start().starts_with('{') || source.trim_start().starts_with('[') {
        source
    } else {
        fs::read_to_string(&source)
            .map_err(|e| LogicError::io(format!("cannot read {source}: {e}")))?
    };
    let data = crate::json::parse(&raw)
        .map_err(|e| LogicError::invalid(format!("batch file is not valid JSON: {e}")))?;
    let ops = if data.as_arr().is_some() {
        data
    } else {
        data.get("ops").cloned().unwrap_or(Json::Null)
    };
    if ops.as_arr().is_none() {
        return Err(LogicError::invalid(
            "batch JSON must be an array or {\"ops\": [...]}",
        ));
    }
    let mut params = Json::obj();
    params.set("ops", ops);
    run_edit("batch", &params, args)
}

fn command_fonts(args: &Args) -> Result<()> {
    let fonts = crate::fonts::scan_fonts(None);
    let families = crate::fonts::font_families(None);
    let dirs = crate::fonts::font_dirs(None);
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
    if args.has("all") {
        let all: Vec<Json> = fonts
            .iter()
            .map(|f| {
                let mut o = Json::obj();
                o.set("family", Json::str(&f.family))
                    .set("style", Json::str(&f.style))
                    .set("file", Json::str(f.file.to_string_lossy().to_string()));
                o
            })
            .collect();
        out.set("fonts", Json::Arr(all));
    }
    print_result("fonts", &out, args.json);
    Ok(())
}

fn command_examples(args: &Args) -> Result<()> {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("examples")))
        .unwrap_or_else(|| PathBuf::from("examples"));
    let files: Vec<String> = fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') {
                        None
                    } else {
                        Some(name)
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let mut out = Json::obj();
    out.set("dir", Json::str(dir.to_string_lossy().to_string()))
        .set("files", Json::Arr(files.into_iter().map(Json::str).collect()));
    print_result("examples", &out, args.json);
    Ok(())
}

fn version_of(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().next().map(|s| s.trim().to_string())
}

fn opt_str(v: Option<String>) -> Json {
    match v {
        Some(s) => Json::str(s),
        None => Json::Null,
    }
}
