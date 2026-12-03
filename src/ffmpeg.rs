//! Thin wrappers around the external ffmpeg / ffprobe / rsvg-convert tools.
//! The Rust port stays dependency-free by shelling out, exactly like the JS
//! engine.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::json::{parse, Json};
use crate::util::{has_binary, round_n, LogicError, Result};

pub fn ffmpeg() -> String {
    std::env::var("LOGIC_MOTION_FFMPEG").unwrap_or_else(|_| "ffmpeg".into())
}
pub fn ffprobe() -> String {
    std::env::var("LOGIC_MOTION_FFPROBE").unwrap_or_else(|_| "ffprobe".into())
}
pub fn rsvg() -> String {
    std::env::var("LOGIC_MOTION_RSVG").unwrap_or_else(|_| "rsvg-convert".into())
}

pub fn missing_tools() -> Vec<String> {
    let mut missing = Vec::new();
    for tool in [ffmpeg(), ffprobe(), rsvg()] {
        if !has_binary(&tool) {
            missing.push(tool);
        }
    }
    missing
}

pub fn assert_tools() -> Result<()> {
    let missing = missing_tools();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(LogicError::new(
            "E_TOOLS",
            format!(
                "missing required tools: {}\n  Termux:  pkg install ffmpeg librsvg\n  Or set:  LOGIC_MOTION_FFMPEG, LOGIC_MOTION_FFPROBE, LOGIC_MOTION_RSVG",
                missing.join(", ")
            ),
        ))
    }
}

fn num_of(v: Option<&Json>) -> Option<f64> {
    v.and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
}

#[derive(Clone, Debug, Default)]
pub struct ProbeInfo {
    pub path: PathBuf,
    pub size: u64,
    pub duration: f64,
    pub bitrate: f64,
    pub format: String,
    pub has_video: bool,
    pub has_audio: bool,
    pub width: f64,
    pub height: f64,
    pub fps: f64,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub sample_rate: f64,
    pub channels: f64,
    pub rotation: f64,
    pub is_image: bool,
}

/// Probe a media file with ffprobe.
pub fn probe(file: &Path) -> Result<ProbeInfo> {
    if !file.exists() {
        return Err(LogicError::not_found(format!(
            "file not found: {}",
            file.display()
        )));
    }
    let abs = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let st = fs::metadata(&abs)
        .map_err(|e| LogicError::io(format!("cannot stat {}: {e}", abs.display())))?;
    let out = Command::new(ffprobe())
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(&abs)
        .output()
        .map_err(|e| {
            LogicError::new(
                "E_TOOLS",
                format!(
                    "could not run ffprobe: {e}. Install ffmpeg (pkg install ffmpeg)."
                ),
            )
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr.lines().next().unwrap_or("unknown error");
        return Err(LogicError::invalid(format!(
            "could not read {}: {first}",
            abs.file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        )));
    }
    let raw = parse(&String::from_utf8_lossy(&out.stdout)).map_err(|e| {
        LogicError::invalid(format!(
            "could not parse ffprobe output for {}: {e}",
            abs.file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        ))
    })?;
    let streams = raw.get("streams").and_then(Json::as_arr);
    let video = streams.and_then(|s| {
        s.iter().find(|st| {
            st.get("codec_type").and_then(Json::as_str) == Some("video")
                && st
                    .get("disposition")
                    .and_then(|d| d.get("attached_pic"))
                    .and_then(Json::as_f64)
                    != Some(1.0)
        })
    });
    let audio = streams.and_then(|s| {
        s.iter()
            .find(|st| st.get("codec_type").and_then(Json::as_str) == Some("audio"))
    });
    let fmt = raw.get("format").cloned().unwrap_or_else(Json::obj);
    let duration = num_of(fmt.get("duration"))
        .or_else(|| num_of(video.and_then(|v| v.get("duration"))))
        .or_else(|| num_of(audio.and_then(|a| a.get("duration"))))
        .unwrap_or(0.0);

    let mut fps = 0.0;
    if let Some(v) = video {
        let rate = v
            .get("avg_frame_rate")
            .or_else(|| v.get("r_frame_rate"))
            .and_then(Json::as_str)
            .unwrap_or("0/0");
        if rate != "0/0" {
            let mut parts = rate.split('/');
            let a = parts.next().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
            let b = parts.next().and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
            fps = if b != 0.0 { a / b } else { a };
        }
    }

    let mut info = ProbeInfo {
        path: abs,
        size: st.len(),
        duration: round_n(duration, 3),
        bitrate: num_of(fmt.get("bit_rate")).unwrap_or(0.0),
        format: fmt
            .get("format_name")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string(),
        has_video: video.is_some(),
        has_audio: audio.is_some(),
        width: video
            .and_then(|v| v.get("width"))
            .and_then(Json::as_f64)
            .unwrap_or(0.0),
        height: video
            .and_then(|v| v.get("height"))
            .and_then(Json::as_f64)
            .unwrap_or(0.0),
        fps: round_n(fps, 3),
        video_codec: video
            .and_then(|v| v.get("codec_name"))
            .and_then(Json::as_str)
            .map(|s| s.to_string()),
        audio_codec: audio
            .and_then(|a| a.get("codec_name"))
            .and_then(Json::as_str)
            .map(|s| s.to_string()),
        sample_rate: num_of(audio.and_then(|a| a.get("sample_rate"))).unwrap_or(0.0),
        channels: audio
            .and_then(|a| a.get("channels"))
            .and_then(Json::as_f64)
            .unwrap_or(0.0),
        rotation: video
            .and_then(|v| v.get("tags"))
            .and_then(|t| t.get("rotate"))
            .and_then(Json::as_str)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0),
        is_image: false,
    };
    info.is_image = (video.is_some() && !info.has_audio && duration == 0.0)
        || (info.format.contains("image") && duration == 0.0);
    Ok(info)
}

/// Run ffmpeg and return stdout; on failure include the stderr tail.
pub fn run_ffmpeg_sync(args: &[String]) -> Result<()> {
    let out = Command::new(ffmpeg())
        .args(args)
        .output()
        .map_err(|e| LogicError::new("E_TOOLS", format!("failed to start ffmpeg: {e}")))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let tail: Vec<&str> = stderr.trim().lines().rev().take(8).collect();
    let tail: Vec<&str> = tail.into_iter().rev().collect();
    Err(LogicError::new(
        "E_FFMPEG",
        format!(
            "ffmpeg failed (exit {})\n{}",
            out.status.code().unwrap_or(-1),
            tail.join("\n")
        ),
    ))
}

/// Extract a video span to a PNG sequence at the composition frame rate.
pub fn extract_frames(
    src: &Path,
    in_point: f64,
    duration: f64,
    speed: f64,
    fps: f64,
    width: i64,
    height: i64,
    out_dir: &Path,
) -> Result<i64> {
    fs::create_dir_all(out_dir)
        .map_err(|e| LogicError::io(format!("cannot create {}: {e}", out_dir.display())))?;
    if let Ok(entries) = fs::read_dir(out_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('f')
                && name.ends_with(".png")
                && name[1..name.len() - 4].chars().all(|c| c.is_ascii_digit())
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    let consumed = duration * speed;
    let vf = format!(
        "setpts=(PTS-STARTPTS)/{:.6},fps={:.6},scale={}:{}:force_original_aspect_ratio=decrease:flags=lanczos",
        speed, fps, width, height
    );
    let args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-ss".into(),
        format!("{}", in_point),
        "-t".into(),
        format!("{}", consumed + 0.05),
        "-i".into(),
        src.to_string_lossy().to_string(),
        "-an".into(),
        "-sn".into(),
        "-dn".into(),
        "-vf".into(),
        vf,
        "-start_number".into(),
        "0".into(),
        out_dir.join("f%06d.png").to_string_lossy().to_string(),
    ];
    run_ffmpeg_sync(&args)?;
    let mut count = 0;
    if let Ok(entries) = fs::read_dir(out_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('f')
                && name.ends_with(".png")
                && name[1..name.len() - 4].chars().all(|c| c.is_ascii_digit())
            {
                count += 1;
            }
        }
    }
    if count == 0 {
        return Err(LogicError::invalid(format!(
            "no video frames could be read from {}",
            src.file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        )));
    }
    Ok(count)
}

/// Convert a PNG file to JPEG.
pub fn encode_still(png: &Path, out: &Path, crf: i64) -> Result<()> {
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| LogicError::io(format!("cannot create {}: {e}", parent.display())))?;
    }
    let args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        png.to_string_lossy().to_string(),
        "-q:v".into(),
        crf.to_string(),
        "-frames:v".into(),
        "1".into(),
        out.to_string_lossy().to_string(),
    ];
    run_ffmpeg_sync(&args)
}

/// Rasterise SVG text through rsvg-convert and return the PNG path.
pub fn rasterize(svg: &str, out: &Path, font_config: Option<&Path>) -> Result<()> {
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| LogicError::io(format!("cannot create {}: {e}", parent.display())))?;
    }
    let mut cmd = Command::new(rsvg());
    cmd.args(["-o"]).arg(out);
    if let Some(fc) = font_config {
        cmd.env("FONTCONFIG_FILE", fc);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        LogicError::new(
            "E_TOOLS",
            format!("could not start {}: {e}", rsvg()),
        )
    })?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(svg.as_bytes())
            .map_err(|e| LogicError::io(format!("could not write SVG: {e}")))?;
    }
    drop(child.stdin.take());
    let out_info = child
        .wait_with_output()
        .map_err(|e| LogicError::io(format!("rsvg-convert failed: {e}")))?;
    let stderr = String::from_utf8_lossy(&out_info.stderr);
    let tail: Vec<&str> = stderr.trim().lines().rev().take(6).collect();
    let tail: Vec<&str> = tail.into_iter().rev().collect();
    if !out_info.status.success() {
        let _ = fs::remove_file(out);
        return Err(LogicError::new(
            "E_RSVG",
            format!(
                "{} failed (exit {})\n{}",
                rsvg(),
                out_info.status.code().unwrap_or(-1),
                tail.join("\n")
            ),
        ));
    }
    let bytes = fs::read(out).unwrap_or_default();
    if bytes.is_empty() || bytes[0] != 0x89 || &bytes[1..4] != b"PNG" {
        let _ = fs::remove_file(out);
        return Err(LogicError::new(
            "E_RSVG",
            format!("{} produced no PNG data\n{}", rsvg(), tail.join("\n")),
        ));
    }
    Ok(())
}

pub fn ffmpeg_version() -> String {
    Command::new(ffmpeg())
        .arg("-version")
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("unknown")
                .to_string()
        })
        .unwrap_or_else(|| "unknown".into())
}

/// Create a unique temporary directory under `base`.
pub fn temp_dir(base: &Path, prefix: &str) -> PathBuf {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = base.join(format!("{prefix}-{}-{ts}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    dir
}
