//! Caption / subtitle export (counterpart of `captions.js`).
//!
//! Cues come from timeline markers. A marker's `name` is the caption text;
//! `time` is the start; `duration` is the length. Markers without a duration
//! run until the next cue, or `default_duration` seconds for the last one.
//!
//! SRT and WebVTT are written from the same cue list so the two formats never
//! drift apart.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::util::{LogicError, Result};

pub const CAPTION_FORMATS: [&str; 2] = ["srt", "vtt"];

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Numeric conversion matching JavaScript's `Number(value)` for the fields we
/// read from markers. Missing/invalid values become `None`; empty strings are 0.
fn number(value: Option<&Json>) -> Option<f64> {
    match value? {
        Json::Null => None,
        Json::Int(n) => Some(*n as f64),
        Json::Num(n) => {
            if n.is_finite() {
                Some(*n)
            } else {
                None
            }
        }
        Json::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Json::Str(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok().filter(|n| n.is_finite())
            }
        }
        Json::Arr(_) | Json::Obj(_) => None,
    }
}

/// `String(marker.name ?? "")` for the JSON scalar types a marker name can
/// reasonably hold.
fn marker_text(value: Option<&Json>) -> String {
    match value {
        None | Some(Json::Null) => String::new(),
        Some(Json::Str(s)) => s.clone(),
        Some(Json::Int(i)) => i.to_string(),
        Some(Json::Num(n)) => {
            if n.fract() == 0.0 && n.is_finite() {
                (*n as i64).to_string()
            } else {
                n.to_string()
            }
        }
        Some(Json::Bool(b)) => b.to_string(),
        Some(Json::Arr(_)) | Some(Json::Obj(_)) => String::new(),
    }
}

/// Collect cues from a list of markers.
///
/// Markers are sorted by `time`; a marker with a positive `duration` ends at
/// `start + duration`, otherwise it ends at the next marker's time, or
/// `start + default_duration` for the last marker. Cues without text are
/// dropped.
pub fn cues_from_markers(markers: &[Json], default_duration: f64) -> Result<Vec<Cue>> {
    let mut ordered: Vec<&Json> = markers.iter().collect();
    ordered.sort_by(|a, b| {
        let ta = number(a.get("time")).unwrap_or(0.0);
        let tb = number(b.get("time")).unwrap_or(0.0);
        ta.partial_cmp(&tb).unwrap_or(Ordering::Equal)
    });

    let mut cues = Vec::new();
    for (i, marker) in ordered.iter().enumerate() {
        let start = number(marker.get("time")).unwrap_or(0.0);
        let end = match number(marker.get("duration")) {
            Some(d) if d > 0.0 => start + d,
            _ => match ordered.get(i + 1) {
                Some(next) => number(next.get("time")).unwrap_or(0.0),
                None => start + default_duration,
            },
        };
        let text = marker_text(marker.get("name")).trim().to_string();
        if !text.is_empty() {
            cues.push(Cue { start, end, text });
        }
    }
    Ok(cues)
}

/// `HH:MM:SS,mmm` (SRT, `millis = ','`) or `HH:MM:SS.mmm` (VTT, `'.'`).
pub fn format_timestamp(seconds: f64, millis: char) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds
    } else {
        0.0
    };
    let h = (total / 3600.0).floor() as i64;
    let m = ((total % 3600.0) / 60.0).floor() as i64;
    let s = (total % 60.0).floor() as i64;
    let ms = ((total - total.floor()) * 1000.0).round() as i64;
    format!("{:02}:{:02}:{:02}{}{:03}", h, m, s, millis, ms)
}

pub fn to_srt(cues: &[Cue]) -> String {
    cues.iter()
        .enumerate()
        .map(|(i, cue)| {
            format!(
                "{}\n{} --> {}\n{}\n",
                i + 1,
                format_timestamp(cue.start, ','),
                format_timestamp(cue.end, ','),
                cue.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn to_vtt(cues: &[Cue]) -> String {
    let body = cues
        .iter()
        .map(|cue| {
            format!(
                "{} --> {}\n{}\n",
                format_timestamp(cue.start, '.'),
                format_timestamp(cue.end, '.'),
                cue.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("WEBVTT\n\n{}", body)
}

/// Serialise cues to the chosen format; also accepts ".srt"/".vtt" and
/// "webvtt".
pub fn format_captions(cues: &[Cue], format: &str) -> Result<String> {
    let fmt = format.to_lowercase();
    let fmt = fmt.strip_prefix('.').unwrap_or(&fmt);
    match fmt {
        "srt" => Ok(to_srt(cues)),
        "vtt" | "webvtt" => Ok(to_vtt(cues)),
        _ => Err(LogicError::usage(format!(
            "unknown caption format \"{}\" (use {})",
            format,
            CAPTION_FORMATS.join(" or ")
        ))),
    }
}

/// Guess the format from an output filename, defaulting to SRT.
pub fn format_from_path<P: AsRef<Path>>(path: P) -> &'static str {
    let is_vtt = path
        .as_ref()
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("vtt"))
        .unwrap_or(false);
    if is_vtt {
        "vtt"
    } else {
        "srt"
    }
}

/// Write cues to `path`, formatted as `format`, atomically via a temp file and
/// rename. Creates parent directories as needed.
pub fn write_captions<P: AsRef<Path>>(cues: &[Cue], path: P, format: &str) -> Result<()> {
    let text = format_captions(cues, format)?;
    let file = path.as_ref();
    if let Some(parent) = file.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                LogicError::io(format!("cannot create {}: {e}", parent.display()))
            })?;
        }
    }

    let mut tmp_name = file.as_os_str().to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp_name);
    fs::write(&tmp, text)
        .map_err(|e| LogicError::io(format!("cannot write captions: {e}")))?;
    if let Err(e) = fs::rename(&tmp, file) {
        let _ = fs::remove_file(&tmp);
        return Err(LogicError::io(format!("cannot replace {}: {e}", file.display())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(time: f64, name: &str, duration: Option<f64>) -> Json {
        let mut m = Json::obj();
        m.set("time", Json::num(time)).set("name", Json::str(name));
        if let Some(d) = duration {
            m.set("duration", Json::num(d));
        }
        m
    }

    #[test]
    fn cues_use_durations_next_marker_and_default() {
        let markers = vec![
            marker(0.0, "Hello there", Some(1.5)),
            marker(2.0, "Second line", None),
            marker(3.25, "Third", Some(0.5)),
        ];
        let cues = cues_from_markers(&markers, 2.0).unwrap();
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].end, 1.5);
        assert_eq!(cues[1].end, 3.25, "missing duration runs to the next cue");
        assert_eq!(cues[2].end, 3.75);

        // The last marker without a duration gets the default.
        let one = vec![marker(5.0, "Last", None)];
        let cues = cues_from_markers(&one, 2.0).unwrap();
        assert_eq!(cues[0].start, 5.0);
        assert_eq!(cues[0].end, 7.0);
    }

    #[test]
    fn cues_sort_and_drop_empty_text() {
        let markers = vec![
            marker(4.0, "later", Some(1.0)),
            marker(1.0, "  earlier  ", Some(1.0)),
            marker(2.0, "   ", Some(1.0)),
        ];
        let cues = cues_from_markers(&markers, 2.0).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "earlier");
        assert_eq!(cues[0].start, 1.0);
        assert_eq!(cues[1].start, 4.0);
    }

    #[test]
    fn srt_and_vtt_formatting() {
        let cues = vec![
            Cue {
                start: 0.0,
                end: 1.5,
                text: "Hello there".to_string(),
            },
            Cue {
                start: 2.0,
                end: 3.25,
                text: "Second line".to_string(),
            },
        ];
        assert_eq!(
            to_srt(&cues),
            "1\n00:00:00,000 --> 00:00:01,500\nHello there\n\n2\n00:00:02,000 --> 00:00:03,250\nSecond line\n"
        );
        assert_eq!(
            to_vtt(&cues),
            "WEBVTT\n\n00:00:00.000 --> 00:00:01.500\nHello there\n\n00:00:02.000 --> 00:00:03.250\nSecond line\n"
        );
        assert_eq!(format_timestamp(3661.042, '.'), "01:01:01.042");
    }

    #[test]
    fn formats_and_paths() {
        let cues = vec![Cue {
            start: 0.0,
            end: 1.0,
            text: "x".to_string(),
        }];
        assert!(format_captions(&cues, "SRT").unwrap().starts_with("1\n"));
        assert!(format_captions(&cues, ".vtt").unwrap().starts_with("WEBVTT"));
        assert!(format_captions(&cues, "webvtt").unwrap().starts_with("WEBVTT"));
        assert!(format_captions(&cues, "ass").is_err());
        assert_eq!(format_from_path("a/b/caption.VTT"), "vtt");
        assert_eq!(format_from_path("a/b/caption.srt"), "srt");
        assert_eq!(format_from_path("a/b/caption.mp4"), "srt");
        assert_eq!(format_from_path(""), "srt");
    }

    #[test]
    fn write_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "lm-captions-{}-{}",
            std::process::id(),
            crate::util::short_id()
        ));
        let file = dir.join("subs.vtt");
        let cues = vec![Cue {
            start: 0.0,
            end: 1.0,
            text: "hi".to_string(),
        }];
        write_captions(&cues, &file, format_from_path(&file)).unwrap();
        let written = fs::read_to_string(&file).unwrap();
        assert!(written.starts_with("WEBVTT\n\n"));
        assert!(written.contains("00:00:00.000 --> 00:00:01.000\nhi"));
        let _ = fs::remove_dir_all(&dir);
    }
}
