//! Media probing through the system `ffprobe` (the Rust port keeps the same
//! external tools as the JS engine: ffmpeg + rsvg-convert).

use std::path::Path;
use std::process::Command;

use crate::json::{parse, Json};
use crate::util::{LogicError, Result};

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub has_video: bool,
    pub has_audio: bool,
    pub width: f64,
    pub height: f64,
    pub duration: f64,
}

/// Probe a file. Returns an error when ffprobe is missing or the file is not
/// readable as media.
pub fn probe(file: &Path) -> Result<MediaInfo> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,width,height,duration:format=duration",
            "-of",
            "json",
        ])
        .arg(file)
        .output()
        .map_err(|e| LogicError::new("E_TOOLS", format!("ffprobe is required: {e}")))?;
    if !out.status.success() {
        return Err(LogicError::invalid(format!(
            "not a readable media file: {}",
            file.display()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let data = parse(&text).map_err(|e| LogicError::invalid(format!("ffprobe: {e}")))?;
    let mut info = MediaInfo::default();
    if let Some(streams) = data.get("streams").and_then(Json::as_arr) {
        for s in streams {
            match s.get("codec_type").and_then(Json::as_str) {
                Some("video") => {
                    // Ignore cover-art streams with no dimensions.
                    let w = s.get("width").and_then(Json::as_f64).unwrap_or(0.0);
                    let h = s.get("height").and_then(Json::as_f64).unwrap_or(0.0);
                    if w > 0.0 && h > 0.0 && !info.has_video {
                        info.has_video = true;
                        info.width = w;
                        info.height = h;
                    }
                }
                Some("audio") => info.has_audio = true,
                _ => {}
            }
            if info.duration == 0.0 {
                info.duration = s
                    .get("duration")
                    .and_then(|d| d.as_f64().or_else(|| d.as_str().and_then(|s| s.parse().ok())))
                    .unwrap_or(0.0);
            }
        }
    }
    if info.duration == 0.0 {
        info.duration = data
            .get("format")
            .and_then(|f| f.get("duration"))
            .and_then(|d| d.as_f64().or_else(|| d.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0.0);
    }
    Ok(info)
}

pub fn probe_optional(file: &Path) -> Option<MediaInfo> {
    probe(file).ok()
}
