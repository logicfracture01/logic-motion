//! Command-line parsing and dispatch.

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
  still             render one frame to PNG/JPG
  render            render a video or an image sequence
  schema            print the format reference (JSON)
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
                "help" | "version" | "force" | "resume" | "cache" | "all" | "refresh" | "quiet"
            );
            if takes_value && i + 1 < argv.len() && !argv[i + 1].starts_with("--") {
                out.flags.push((rest.to_string(), Some(argv[i + 1].clone())));
                i += 2;
            } else {
                out.flags.push((rest.to_string(), None));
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
                eprintln!("{}", err.stringify());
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
        "doctor" => doctor(args),
        "still" => still(args),
        "render" => render(args),
        "svg" => svg(args),
        "schema" => {
            println!("{}", crate::schema::schema_json());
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
