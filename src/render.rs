//! Render pipeline: ranges, sequences, cache/resume, codecs and stills.
//! Counterpart of `src/render.js`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::assets::{prepare_assets, prepare_still_assets};
use crate::checkpoint::{checkpoint_id, Checkpoint};
use crate::easing::hash_string;
use crate::ffmpeg::{self, ProbeInfo};
use crate::fonts::ensure_font_config;
use crate::json::Json;
use crate::limiter::{budget_for, Budget};
use crate::project::Project;
use crate::scene::{render_frame_svg, Assets, FrameOptions};
use crate::util::{clamp, even, round_n, LogicError, Result};

/* ---------------- codecs ---------------- */

#[derive(Clone, Debug)]
pub struct CodecProfile {
    pub ext: String,
    pub label: String,
    pub video: Vec<(&'static str, &'static str)>,
    pub audio: Option<&'static str>,
    pub pix_fmt: Vec<(&'static str, &'static str)>,
    pub supports_audio: bool,
}

fn profile(ext: &str) -> Option<CodecProfile> {
    let h26x = vec![
        ("libx264", "libx264"),
        ("libx265", "libx265"),
        ("h264_videotoolbox", "h264_videotoolbox"),
        ("h264_nvenc", "h264_nvenc"),
        ("h264_mediacodec", "h264_mediacodec"),
        ("hevc_mediacodec", "hevc_mediacodec"),
    ];
    let h26x_pix = vec![
        ("libx264", "yuv420p"),
        ("libx265", "yuv420p10le"),
        ("h264_videotoolbox", "yuv420p"),
        ("h264_nvenc", "yuv420p"),
        ("h264_mediacodec", "yuv420p"),
        ("hevc_mediacodec", "yuv420p"),
    ];
    match ext {
        "mp4" => Some(CodecProfile {
            ext: "mp4".into(),
            label: "MP4 (H.264 + AAC)".into(),
            video: h26x,
            audio: Some("aac"),
            pix_fmt: h26x_pix,
            supports_audio: true,
        }),
        "mov" => Some(CodecProfile {
            ext: "mov".into(),
            label: "QuickTime MOV (H.264 + AAC)".into(),
            video: h26x,
            audio: Some("aac"),
            pix_fmt: h26x_pix,
            supports_audio: true,
        }),
        "webm" => Some(CodecProfile {
            ext: "webm".into(),
            label: "WebM (VP9 + Opus)".into(),
            video: vec![
                ("libvpx", "libvpx"),
                ("libvpx-vp9", "libvpx-vp9"),
                ("libaom-av1", "libaom-av1"),
                ("libsvtav1", "libsvtav1"),
            ],
            audio: Some("libopus"),
            pix_fmt: vec![
                ("libvpx", "yuv420p"),
                ("libvpx-vp9", "yuv420p"),
                ("libaom-av1", "yuv420p"),
                ("libsvtav1", "yuv420p"),
            ],
            supports_audio: true,
        }),
        "gif" => Some(CodecProfile {
            ext: "gif".into(),
            label: "Animated GIF (no audio)".into(),
            video: vec![("gif", "gif")],
            audio: None,
            pix_fmt: vec![("gif", "rgb24")],
            supports_audio: false,
        }),
        _ => None,
    }
}

pub fn codec_profile(out: &Path, encoder: Option<&str>) -> Result<CodecProfile> {
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "mp4".into());
    let profile = profile(&ext).ok_or_else(|| {
        LogicError::usage(format!(
            "unsupported output format \".{ext}\". Use one of: mp4, mov, webm, gif"
        ))
    })?;
    if let Some(encoder) = encoder {
        if !profile.video.iter().any(|(k, _)| *k == encoder) {
            let allowed: Vec<&str> = profile.video.iter().map(|(k, _)| *k).collect();
            return Err(LogicError::usage(format!(
                "encoder \"{encoder}\" cannot write .{ext}. For .{ext} use: {}",
                allowed.join(", ")
            )));
        }
    }
    Ok(profile)
}

fn encoder_args(
    profile: &CodecProfile,
    encoder: Option<&str>,
    crf: Option<f64>,
    preset: Option<&str>,
    bitrate: Option<&str>,
) -> Vec<String> {
    let ext = profile.ext.as_str();
    if ext == "gif" {
        return vec!["-loop".into(), "0".into()];
    }
    let enc = encoder.unwrap_or(if ext == "webm" {
        "libvpx-vp9"
    } else {
        "libx264"
    });
    if enc.starts_with("libx26") {
        return vec![
            "-c:v".into(),
            enc.into(),
            "-preset".into(),
            preset.unwrap_or("veryfast").into(),
            "-crf".into(),
            format!("{}", crf.unwrap_or(20.0)),
        ];
    }
    if enc.contains("vp9") || enc.contains("vp8") {
        return vec![
            "-c:v".into(),
            enc.into(),
            "-b:v".into(),
            bitrate.unwrap_or("0").into(),
            "-crf".into(),
            format!("{}", crf.unwrap_or(32.0)),
            "-row-mt".into(),
            "1".into(),
        ];
    }
    if enc.contains("av1") {
        return vec![
            "-c:v".into(),
            enc.into(),
            "-b:v".into(),
            bitrate.unwrap_or("0").into(),
            "-crf".into(),
            format!("{}", crf.unwrap_or(32.0)),
        ];
    }
    if enc.contains("mediacodec") || enc.contains("nvenc") || enc.contains("videotoolbox") {
        return vec![
            "-c:v".into(),
            enc.into(),
            "-b:v".into(),
            bitrate.unwrap_or("8M").into(),
        ];
    }
    vec!["-c:v".into(), enc.into(), "-q:v".into(), format!("{}", crf.unwrap_or(3.0))]
}

/* ---------------- ranges ---------------- */

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub from_sec: f64,
    pub to_sec: f64,
    pub from_frame: i64,
    pub to_frame: i64,
    pub total: i64,
}

pub fn frame_count(comp: &Json, fps: f64) -> i64 {
    let d = comp.get("duration").and_then(Json::as_f64).unwrap_or(0.0);
    ((d * fps - 1e-9).ceil() as i64).max(1)
}

fn parse_boundary(value: &str, what: &str) -> Result<f64> {
    let text = value.trim();
    if let Ok(n) = text.parse::<f64>() {
        return Ok(n);
    }
    let parts: Vec<&str> = text.split(':').collect();
    match parts.len() {
        2 => {
            let a: f64 = parts[0]
                .parse()
                .map_err(|_| LogicError::usage(format!("{what} must be seconds or MM:SS, got \"{value}\"")))?;
            let b: f64 = parts[1]
                .parse()
                .map_err(|_| LogicError::usage(format!("{what} must be seconds or MM:SS, got \"{value}\"")))?;
            Ok(a * 60.0 + b)
        }
        3 => {
            let a: f64 = parts[0].parse().unwrap_or(0.0);
            let b: f64 = parts[1].parse().unwrap_or(0.0);
            let c: f64 = parts[2].parse().unwrap_or(0.0);
            Ok(a * 3600.0 + b * 60.0 + c)
        }
        _ => Err(LogicError::usage(format!(
            "{what} must be seconds or MM:SS, got \"{value}\""
        ))),
    }
}

pub struct RangeInput<'a> {
    pub range: Option<&'a str>,
    pub from: Option<&'a str>,
    pub to: Option<&'a str>,
    pub frames: Option<f64>,
}

pub fn resolve_range(comp: &Json, fps: f64, input: &RangeInput) -> Result<Range> {
    let total = frame_count(comp, fps);
    let duration = comp.get("duration").and_then(Json::as_f64).unwrap_or(0.0);
    let mut from_sec = 0.0;
    let mut to_sec = duration;
    if let Some(raw) = input.range.filter(|r| !r.is_empty()) {
        let Some((a, b)) = raw.trim().split_once('-') else {
            return Err(LogicError::usage(format!(
                "--range must look like START-END (seconds), got \"{raw}\""
            )));
        };
        from_sec = parse_boundary(a, "--range start")?;
        to_sec = parse_boundary(b, "--range end")?;
    } else {
        if let Some(from) = input.from {
            from_sec = parse_boundary(from, "--from")?;
        }
        if let Some(to) = input.to {
            to_sec = parse_boundary(to, "--to")?;
        }
    }
    if !from_sec.is_finite() || from_sec < 0.0 {
        return Err(LogicError::usage("range start must be >= 0"));
    }
    if !to_sec.is_finite() {
        return Err(LogicError::usage("range end must be a time"));
    }
    if to_sec <= from_sec {
        return Err(LogicError::usage(format!(
            "range end ({to_sec}s) must be greater than start ({from_sec}s)"
        )));
    }
    if from_sec > duration + 1e-9 {
        return Err(LogicError::usage(format!(
            "range start ({from_sec}s) is past the composition ({duration}s)"
        )));
    }
    to_sec = to_sec.min(duration);
    let mut from_frame = (from_sec * fps).round() as i64;
    let mut to_frame = total.min((to_sec * fps - 1e-9).ceil() as i64);
    if let Some(n) = input.frames {
        if !n.is_finite() || n < 1.0 {
            return Err(LogicError::usage("--frames must be a positive integer"));
        }
        to_frame = to_frame.min(from_frame + n.floor() as i64);
    }
    if from_frame >= to_frame {
        return Err(LogicError::usage("the requested range contains no frames"));
    }
    Ok(Range {
        from_sec: from_frame as f64 / fps,
        to_sec: to_frame as f64 / fps,
        from_frame,
        to_frame,
        total: to_frame - from_frame,
    })
}

/* ---------------- cache keys ---------------- */

fn asset_signature(project: &Project, comp: &Json) -> String {
    let mut parts: Vec<String> = Vec::new();
    fn walk(project: &Project, c: &Json, parts: &mut Vec<String>, depth: usize) {
        if depth > 8 {
            return;
        }
        let Some(layers) = c.get("layers").and_then(Json::as_arr) else {
            return;
        };
        for layer in layers {
            let src = layer
                .get("media")
                .and_then(|m| m.get("src"))
                .or_else(|| layer.get("audio").and_then(|a| a.get("src")))
                .and_then(Json::as_str);
            if let Some(src) = src {
                let abs = project.resolve(src);
                match fs::metadata(&abs) {
                    Ok(st) => {
                        let mtime = st
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_millis())
                            .unwrap_or(0);
                        parts.push(format!("{}:{}:{mtime}", abs.display(), st.len()));
                    }
                    Err(_) => parts.push(format!("{src}:missing")),
                }
            }
            if let Some(sub_name) = layer
                .get("precomp")
                .and_then(|p| p.get("comp"))
                .and_then(Json::as_str)
            {
                if let Some(comps) = project.data.get("comps").and_then(Json::as_arr) {
                    if let Some(sub) = comps
                        .iter()
                        .find(|x| x.get("id").and_then(Json::as_str) == Some(sub_name))
                    {
                        walk(project, sub, parts, depth + 1);
                    }
                }
            }
        }
    }
    walk(project, comp, &mut parts, 0);
    format!("{:08x}", hash_string(&parts.join("|")))
}

pub fn content_fingerprint(
    project: &Project,
    comp: &Json,
    fps: f64,
    width: i64,
    height: i64,
) -> String {
    let mut snapshot = project.data.clone();
    snapshot.remove("modified");
    snapshot.remove("created");
    let plan = format!(
        "{}|{}|{}|{}",
        comp.get("id").and_then(Json::as_str).unwrap_or(""),
        width,
        height,
        fps
    );
    format!(
        "{:08x}",
        hash_string(&format!(
            "{plan}|{}|{}",
            snapshot.stringify(),
            asset_signature(project, comp)
        ))
    )
}

pub fn frame_cache_dir(
    project: &Project,
    comp: &Json,
    fps: f64,
    width: i64,
    height: i64,
) -> PathBuf {
    project.cache_dir().join("render-cache").join(format!(
        "{}-{}",
        comp.get("id").and_then(Json::as_str).unwrap_or("comp"),
        content_fingerprint(project, comp, fps, width, height)
    ))
}

/* ---------------- sequences ---------------- */

fn has_pattern(base: &str) -> bool {
    let bytes = base.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'd' {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn sequence_path(template: &Path, frame_index: i64) -> PathBuf {
    let base = template
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let bytes = base.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'd' {
                let width = if j > i + 1 {
                    base[i + 1..j].parse::<usize>().unwrap_or(1)
                } else {
                    1
                };
                let name = format!(
                    "{}{}{}",
                    &base[..i],
                    format!("{frame_index:0width$}"),
                    &base[j + 1..]
                );
                return template.with_file_name(name);
            }
        }
        i += 1;
    }
    template.to_path_buf()
}

/* ---------------- progress ---------------- */

#[derive(Clone, Debug)]
pub struct Progress {
    pub frame: i64,
    pub total: i64,
    pub percent: f64,
    pub frames_done: i64,
    pub frames_cached: i64,
    pub resume: bool,
}

/* ---------------- options ---------------- */

pub struct VideoOptions {
    pub out: PathBuf,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub fps: Option<f64>,
    pub crf: Option<f64>,
    pub preset: Option<String>,
    pub encoder: Option<String>,
    pub bitrate: Option<String>,
    pub jobs: Option<f64>,
    pub audio: bool,
    pub normalize_audio: bool,
    pub lufs: Option<f64>,
    pub true_peak: Option<f64>,
    pub range: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub frames: Option<f64>,
    pub resume: bool,
    pub cache: bool,
    pub cache_dir: Option<PathBuf>,
    pub limit: Json,
    pub keep_temp: bool,
    pub on_log: Option<Box<dyn FnMut(&str)>>,
    pub on_progress: Option<Box<dyn FnMut(Progress)>>,
}

impl Default for VideoOptions {
    fn default() -> Self {
        VideoOptions {
            out: PathBuf::new(),
            width: None,
            height: None,
            fps: None,
            crf: None,
            preset: None,
            encoder: None,
            bitrate: None,
            jobs: None,
            audio: true,
            normalize_audio: false,
            lufs: None,
            true_peak: None,
            range: None,
            from: None,
            to: None,
            frames: None,
            resume: false,
            cache: false,
            cache_dir: None,
            limit: Json::obj(),
            keep_temp: false,
            on_log: None,
            on_progress: None,
        }
    }
}

/* ---------------- helpers ---------------- */

fn write_atomic(file: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| LogicError::io(format!("cannot create {}: {e}", parent.display())))?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, bytes)
        .map_err(|e| LogicError::io(format!("cannot write {}: {e}", tmp.display())))?;
    fs::rename(&tmp, file)
        .map_err(|e| LogicError::io(format!("cannot replace {}: {e}", file.display())))?;
    Ok(())
}

fn read_if_nonempty(file: &Path) -> Option<Vec<u8>> {
    let st = fs::metadata(file).ok()?;
    if st.len() == 0 {
        return None;
    }
    fs::read(file).ok()
}

fn build_video_args(
    profile: &CodecProfile,
    fps: f64,
    frames_pattern: &Path,
    out: &Path,
    options: &VideoOptions,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-framerate".into(),
        format!("{fps}"),
        "-i".into(),
        frames_pattern.to_string_lossy().to_string(),
    ];
    if profile.ext == "gif" {
        args.extend([
            "-vf".into(),
            "split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse".into(),
            "-loop".into(),
            "0".into(),
            out.to_string_lossy().to_string(),
        ]);
        return args;
    }
    args.push("-an".into());
    args.extend(encoder_args(
        profile,
        options.encoder.as_deref(),
        options.crf,
        options.preset.as_deref(),
        options.bitrate.as_deref(),
    ));
    let pix = options
        .encoder
        .as_deref()
        .and_then(|e| profile.pix_fmt.iter().find(|(k, _)| *k == e).map(|(_, v)| *v))
        .unwrap_or("yuv420p");
    args.push("-pix_fmt".into());
    args.push(pix.into());
    if profile.ext == "mp4" || profile.ext == "mov" {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    args.push(out.to_string_lossy().to_string());
    args
}

/* ---------------- video ---------------- */

fn audio_codec_args(profile: &CodecProfile) -> Vec<String> {
    match profile.audio {
        None => vec!["-an".into()],
        Some("libopus") => vec![
            "-c:a".into(),
            "libopus".into(),
            "-b:a".into(),
            "160k".into(),
            "-ar".into(),
            "48000".into(),
            "-ac".into(),
            "2".into(),
        ],
        Some(codec) => vec![
            "-c:a".into(),
            codec.into(),
            "-b:a".into(),
            "192k".into(),
            "-ar".into(),
            "48000".into(),
            "-ac".into(),
            "2".into(),
        ],
    }
}

pub fn render_video(
    project: &Project,
    comp: &Json,
    options: &mut VideoOptions,
) -> Result<Json> {
    ffmpeg::assert_tools()?;
    let raw_out = options.out.to_string_lossy().to_string();
    let raw_out = raw_out.strip_prefix("seq:").unwrap_or(&raw_out);
    let out = resolve_path(raw_out);
    let base = out
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let sequence = has_pattern(&base);
    let fps = options
        .fps
        .or_else(|| comp.get("fps").and_then(Json::as_f64))
        .unwrap_or(30.0);
    let width = even(
        options
            .width
            .unwrap_or_else(|| comp.get("width").and_then(Json::as_f64).unwrap_or(1920.0)),
    )
    .max(2);
    let height = even(
        options
            .height
            .unwrap_or_else(|| comp.get("height").and_then(Json::as_f64).unwrap_or(1080.0)),
    )
    .max(2);
    let range = resolve_range(
        comp,
        fps,
        &RangeInput {
            range: options.range.as_deref(),
            from: options.from.as_deref(),
            to: options.to.as_deref(),
            frames: options.frames,
        },
    )?;
    let total = range.total;
    let budget: Budget = budget_for(&options.limit)?;
    let default_jobs = project
        .data
        .get("settings")
        .and_then(|s| s.get("jobs"))
        .and_then(Json::as_f64)
        .filter(|n| *n > 0.0)
        .unwrap_or(budget.concurrency);
    let jobs = clamp(options.jobs.unwrap_or(default_jobs), 1.0, budget.concurrency) as i64;
    let font_config = ensure_font_config(project);
    let tmp_dir = ffmpeg::temp_dir(&project.cache_dir().join("tmp"), "render");
    let use_cache = options.cache || options.resume;
    let cache_dir = options
        .cache_dir
        .clone()
        .unwrap_or_else(|| frame_cache_dir(project, comp, fps, width, height));
    let codec = if sequence {
        None
    } else {
        Some(codec_profile(&out, options.encoder.as_deref())?)
    };

    let job_id = checkpoint_id(
        comp,
        fps,
        width,
        height,
        range.from_frame,
        range.to_frame,
        options.encoder.as_deref(),
        &out,
    );
    let mut checkpoint = if use_cache {
        let mut cp = Checkpoint::new(&cache_dir.join("checkpoint.json"));
        cp.before_run(&job_id, total);
        Some(cp)
    } else {
        None
    };

    let assets = prepare_assets(project, comp, fps, options.on_log.as_deref_mut())?;

    let mut audio_file: Option<PathBuf> = None;
    if !sequence && options.audio {
        if let Some(p) = codec.as_ref() {
            if p.supports_audio {
                let wav = tmp_dir.join("audio.wav");
                let audio_opts = crate::audio::AudioOptions {
                    normalize: options.normalize_audio,
                    lufs: options.lufs.unwrap_or(-14.0),
                    true_peak: options.true_peak.unwrap_or(-1.5),
                };
                if crate::audio::build_audio(
                    project,
                    comp,
                    &wav,
                    &audio_opts,
                    options.on_log.as_deref_mut(),
                )? {
                    audio_file = Some(wav);
                }
            }
        }
    }

    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| LogicError::io(format!("cannot create {}: {e}", parent.display())))?;
    }

    let video_frames_dir = tmp_dir.join("frames");
    if !sequence {
        fs::create_dir_all(&video_frames_dir)
            .map_err(|e| LogicError::io(format!("cannot create {}: {e}", video_frames_dir.display())))?;
    }

    let mut frames_cached = 0i64;
    let mut frames_rendered = 0i64;
    let mut done = 0i64;
    let mut since_flush = 0i64;

    for frame_index in range.from_frame..range.to_frame {
        let t = frame_index as f64 / fps;
        let cache_file = cache_dir.join(format!("{frame_index}.png"));
        let cached_bytes = if use_cache { read_if_nonempty(&cache_file) } else { None };
        let (bytes, cached) = match cached_bytes {
            Some(bytes) => {
                frames_cached += 1;
                (bytes, true)
            }
            None => {
                let frame_svg = render_frame_svg(
                    project,
                    comp,
                    t,
                    assets.clone(),
                    &FrameOptions {
                        width: Some(width as f64),
                        height: Some(height as f64),
                        frame_index,
                        fps,
                    },
                )
                .map_err(|e| {
                    let debug = project.cache_dir().join("error-frame.svg");
                    if let Some(parent) = debug.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::write(&debug, format!("<error>{}</error>", e.message));
                    LogicError::new(
                        e.code,
                        format!("frame {frame_index} (t={}s) failed: {}", round_n(t, 3), e.message),
                    )
                })?;
                let raster = tmp_dir.join(format!("r{frame_index}.png"));
                ffmpeg::rasterize(&frame_svg, &raster, Some(&font_config)).map_err(|e| {
                    LogicError::new(
                        e.code,
                        format!(
                            "frame {frame_index} (t={}s) failed: {}",
                            round_n(t, 3),
                            e.message
                        ),
                    )
                })?;
                let bytes = fs::read(&raster)
                    .map_err(|e| LogicError::io(format!("cannot read raster: {e}")))?;
                let _ = fs::remove_file(&raster);
                (bytes, false)
            }
        };

        if !cached {
            if use_cache {
                write_atomic(&cache_file, &bytes)?;
            }
            frames_rendered += 1;
            if let Some(cp) = checkpoint.as_mut() {
                cp.mark(frame_index, total);
                since_flush += 1;
                if since_flush >= jobs.max(8) {
                    let _ = cp.flush();
                    since_flush = 0;
                }
            }
        }

        if sequence {
            let target = sequence_path(&out, range.from_frame + done);
            write_atomic(&target, &bytes)?;
        } else {
            let target = video_frames_dir.join(format!("f{done:06}.png"));
            write_atomic(&target, &bytes)?;
        }
        done += 1;
        if let Some(progress) = options.on_progress.as_mut() {
            progress(Progress {
                frame: done,
                total,
                percent: done as f64 / total as f64 * 100.0,
                frames_done: done,
                frames_cached,
                resume: frames_cached > 0,
            });
        }
    }

    if let Some(cp) = checkpoint.as_mut() {
        let _ = cp.flush();
    }

    if sequence {
        let first = sequence_path(&out, range.from_frame);
        let last = sequence_path(&out, range.to_frame - 1);
        let size = fs::metadata(&first).map(|m| m.len()).unwrap_or(0);
        let info = Json::obj();
        let mut info = info;
        info.set("out", Json::str(out.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()))
            .set("first", Json::str(first.to_string_lossy().to_string()))
            .set("last", Json::str(last.to_string_lossy().to_string()))
            .set("frames", Json::Int(total))
            .set("framesCached", Json::Int(frames_cached))
            .set("framesRendered", Json::Int(frames_rendered))
            .set("width", Json::Int(width))
            .set("height", Json::Int(height))
            .set("fps", Json::num(fps))
            .set("duration", Json::num(round_n(total as f64 / fps, 3)))
            .set("size", Json::Int(size as i64))
            .set("audio", Json::Bool(false))
            .set("sequence", Json::Bool(true))
            .set("pattern", Json::str(out.to_string_lossy().to_string()))
            .set("startNumber", Json::Int(range.from_frame));
        if !options.keep_temp {
            let _ = fs::remove_dir_all(&tmp_dir);
        }
        return Ok(info);
    }

    let profile = codec.unwrap();
    let video_target = if audio_file.is_some() {
        tmp_dir.join("video.mp4")
    } else {
        out.clone()
    };
    let pattern = video_frames_dir.join("f%06d.png");
    let mut ff_args = build_video_args(&profile, fps, &pattern, &video_target, options);
    ff_args.retain(|a| !a.is_empty());
    ffmpeg::run_ffmpeg_sync(&ff_args)?;

    if let Some(wav) = &audio_file {
        if let Some(log) = options.on_log.as_mut() {
            log("muxing audio");
        }
        let mut mux: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-v".into(),
            "error".into(),
            "-i".into(),
            video_target.to_string_lossy().to_string(),
            "-i".into(),
            wav.to_string_lossy().to_string(),
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "1:a:0".into(),
            "-c:v".into(),
            "copy".into(),
        ];
        mux.extend(audio_codec_args(&profile));
        mux.push("-shortest".into());
        if profile.ext == "mp4" || profile.ext == "mov" {
            mux.extend(["-movflags".into(), "+faststart".into()]);
        }
        mux.push(out.to_string_lossy().to_string());
        ffmpeg::run_ffmpeg_sync(&mux)?;
    }

    let probe: ProbeInfo = ffmpeg::probe(&out)?;
    let size = fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    let out_w = if probe.width > 0.0 { probe.width } else { width as f64 };
    let out_h = if probe.height > 0.0 { probe.height } else { height as f64 };
    let loudness = if audio_file.is_some() {
        Some(crate::audio::measure_loudness(&out)?)
    } else {
        None
    };
    let mut info = Json::obj();
    info.set("out", Json::str(out.to_string_lossy().to_string()))
        .set("width", Json::num(out_w))
        .set("height", Json::num(out_h))
        .set("fps", Json::num(fps))
        .set("frames", Json::Int(total))
        .set("duration", Json::num(probe.duration))
        .set("size", Json::Int(size as i64))
        .set("audio", Json::Bool(audio_file.is_some()))
        .set("framesCached", Json::Int(frames_cached))
        .set("framesRendered", Json::Int(frames_rendered));
    if let Some(codec) = probe.video_codec {
        info.set("codec", Json::str(codec));
    }
    if let Some(codec) = probe.audio_codec {
        info.set("audioCodec", Json::str(codec));
    }
    if let Some(loudness) = loudness {
        info.set("loudness", loudness);
    }
    let mut range_json = Json::obj();
    range_json
        .set("from", Json::num(range.from_sec))
        .set("to", Json::num(range.to_sec))
        .set("fromFrame", Json::Int(range.from_frame))
        .set("toFrame", Json::Int(range.to_frame));
    info.set("range", range_json);

    if !options.keep_temp {
        let _ = fs::remove_dir_all(&tmp_dir);
    }
    Ok(info)
}

/* ---------------- still ---------------- */

pub struct StillOptions {
    pub out: Option<PathBuf>,
    pub at: Option<f64>,
    pub time: Option<f64>,
    pub scale: f64,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

impl Default for StillOptions {
    fn default() -> Self {
        StillOptions {
            out: None,
            at: None,
            time: None,
            scale: 1.0,
            width: None,
            height: None,
        }
    }
}

pub fn render_still(
    project: &Project,
    comp: &Json,
    options: &StillOptions,
    mut on_log: Option<&mut dyn FnMut(&str)>,
) -> Result<Json> {
    ffmpeg::assert_tools()?;
    let time = options.at.or(options.time).unwrap_or(0.0);
    let duration = comp.get("duration").and_then(Json::as_f64).unwrap_or(0.0);
    if !time.is_finite() || time < 0.0 || time > duration + 1e-9 {
        return Err(LogicError::usage(format!(
            "time must be between 0 and {duration}s"
        )));
    }
    let comp_fps = comp.get("fps").and_then(Json::as_f64).unwrap_or(30.0);
    let width = even(
        options
            .width
            .unwrap_or_else(|| comp.get("width").and_then(Json::as_f64).unwrap_or(1920.0) * options.scale),
    )
    .max(2);
    let height = even(
        options
            .height
            .unwrap_or_else(|| comp.get("height").and_then(Json::as_f64).unwrap_or(1080.0) * options.scale),
    )
    .max(2);
    let out = options.out.clone().unwrap_or_else(|| {
        project.cache_dir().join("stills").join(format!(
            "{}-{}s.png",
            comp.get("id").and_then(Json::as_str).unwrap_or("comp"),
            round_n(time, 3)
        ))
    });
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| LogicError::io(format!("cannot create {}: {e}", parent.display())))?;
    }

    let assets = prepare_still_assets(project, comp, time, None)?;
    let svg = render_frame_svg(
        project,
        comp,
        time,
        assets,
        &FrameOptions {
            width: Some(width as f64),
            height: Some(height as f64),
            frame_index: (time * comp_fps).round() as i64,
            fps: comp_fps,
        },
    )?;
    let raster_tmp = ffmpeg::temp_dir(&project.cache_dir().join("tmp"), "still");
    let png = raster_tmp.join("frame.png");
    let font_config = ensure_font_config(project);
    let result = ffmpeg::rasterize(&svg, &png, Some(&font_config));
    let is_jpeg = out
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let e = e.to_ascii_lowercase();
            e == "jpg" || e == "jpeg"
        })
        .unwrap_or(false);
    let outcome = result.and_then(|_| {
        if is_jpeg {
            ffmpeg::encode_still(&png, &out, 4)
        } else {
            let bytes = fs::read(&png)
                .map_err(|e| LogicError::io(format!("cannot read raster: {e}")))?;
            write_atomic(&out, &bytes)
        }
    });
    let _ = fs::remove_dir_all(&raster_tmp);
    outcome?;
    let size = fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    let mut info = Json::obj();
    info.set("out", Json::str(out.to_string_lossy().to_string()))
        .set("width", Json::Int(width))
        .set("height", Json::Int(height))
        .set("time", Json::num(time))
        .set("size", Json::Int(size as i64));
    Ok(info)
}

fn resolve_path(raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_detection() {
        assert!(has_pattern("frames/%04d.png"));
        assert!(has_pattern("frame-%d.png"));
        assert!(!has_pattern("frame.png"));
    }

    #[test]
    fn sequence_substitution() {
        let p = sequence_path(Path::new("/x/frames/%04d.png"), 12);
        assert_eq!(p, PathBuf::from("/x/frames/0012.png"));
    }

    #[test]
    fn range_caps_frames() {
        let mut comp = Json::obj();
        comp.set("duration", Json::num(10.0));
        let r = resolve_range(
            &comp,
            30.0,
            &RangeInput {
                range: Some("1-3"),
                from: None,
                to: None,
                frames: Some(5.0),
            },
        )
        .unwrap();
        assert_eq!(r.from_frame, 30);
        assert_eq!(r.to_frame, 35);
    }
}
