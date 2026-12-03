//! Crash-resumable render checkpoints (counterpart of `checkpoint.js`).
//!
//! A checkpoint is a tiny JSON file next to the render cache that records the
//! plan id and the frames confirmed written. If the process dies the next
//! `--resume` run reads the checkpoint, skips cached frames and continues.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::json::{parse, Json};
use crate::util::{iso_now, LogicError, Result};

const VERSION: i64 = 1;

/// Stable id for a render job: same plan → same checkpoint.
pub fn checkpoint_id(
    comp: &Json,
    fps: f64,
    width: i64,
    height: i64,
    from_frame: i64,
    to_frame: i64,
    encoder: Option<&str>,
    out: &Path,
) -> String {
    let comp_id = comp
        .get("id")
        .and_then(Json::as_str)
        .unwrap_or("comp");
    let raw = format!(
        "{}_{}x{}_{}fps_{}-{}_{}_{}",
        comp_id,
        width,
        height,
        fps,
        from_frame,
        to_frame,
        encoder.unwrap_or("auto"),
        out.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    );
    let mut cleaned = String::new();
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '@' | '-') {
            cleaned.push(ch);
            last_dash = false;
        } else if !last_dash {
            cleaned.push('-');
            last_dash = true;
        }
    }
    cleaned.chars().take(120).collect()
}

pub struct Checkpoint {
    pub file: PathBuf,
    pub data: Json,
    pub existed: bool,
}

impl Checkpoint {
    pub fn new<P: AsRef<Path>>(file: P) -> Checkpoint {
        let mut cp = Checkpoint {
            file: file.as_ref().to_path_buf(),
            data: default_data(0, None),
            existed: false,
        };
        cp.load();
        cp
    }

    /// Read the checkpoint file, ignoring missing or malformed files.
    pub fn load(&mut self) {
        self.existed = false;
        let Ok(text) = fs::read_to_string(&self.file) else {
            self.data = default_data(0, None);
            return;
        };
        let Ok(raw) = parse(&text) else {
            self.data = default_data(0, None);
            return;
        };
        if raw.get("version").and_then(Json::as_i64) == Some(VERSION) {
            self.existed = raw.get("updated").map(|v| !v.is_null()).unwrap_or(false);
            self.data = raw;
        } else {
            self.data = default_data(0, None);
        }
    }

    /// True when a previous run for the same plan exists and may be resumed.
    pub fn exists(&self) -> bool {
        self.data
            .get("updated")
            .map(|v| !v.is_null())
            .unwrap_or(false)
    }

    /// Record the plan id and reset when it does not match the previous run.
    pub fn before_run(&mut self, job_id: &str, total: i64) {
        let same_job = self.data.get("jobId").and_then(Json::as_str) == Some(job_id);
        let same_total = self.data.get("total").and_then(Json::as_i64) == Some(total);
        if !self.existed || !same_job || !same_total {
            self.reset(total);
            self.data.set("jobId", Json::str(job_id));
            let _ = self.flush();
        }
    }

    pub fn reset(&mut self, total: i64) {
        self.data = default_data(total, Some(iso_now()));
        self.existed = true;
        let _ = self.flush();
    }

    /// Record a frame as written; persistence is throttled by the caller.
    pub fn mark(&mut self, frame_index: i64, total: i64) {
        let frames = self
            .data
            .get_mut("frames")
            .and_then(Json::as_arr_mut)
            .expect("frames array");
        if !frames.iter().any(|f| f.as_i64() == Some(frame_index)) {
            frames.push(Json::Int(frame_index));
        }
        let done = frames.len() as i64;
        self.data.set("done", Json::Int(done));
        self.data.set("total", Json::Int(total));
        self.data.set("updated", Json::str(iso_now()));
        self.existed = true;
    }

    pub fn has(&self, frame_index: i64) -> bool {
        self.data
            .get("frames")
            .and_then(Json::as_arr)
            .map(|frames| frames.iter().any(|f| f.as_i64() == Some(frame_index)))
            .unwrap_or(false)
    }

    /// The frames recorded so far, in insertion order.
    pub fn frames(&self) -> Vec<i64> {
        self.data
            .get("frames")
            .and_then(Json::as_arr)
            .map(|frames| frames.iter().filter_map(Json::as_i64).collect())
            .unwrap_or_default()
    }

    /// Replace the recorded frames (duplicates are dropped) and update totals.
    pub fn set_frames(&mut self, frames: &[i64], total: i64) {
        let mut unique: Vec<i64> = Vec::new();
        for &frame in frames {
            if !unique.contains(&frame) {
                unique.push(frame);
            }
        }
        self.data.set(
            "frames",
            Json::Arr(unique.iter().map(|&f| Json::Int(f)).collect()),
        );
        self.data.set("done", Json::Int(unique.len() as i64));
        self.data.set("total", Json::Int(total));
        self.data.set("updated", Json::str(iso_now()));
        self.existed = true;
    }

    /// Atomic write: temp file + rename.
    pub fn flush(&self) -> Result<()> {
        if let Some(parent) = self.file.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    LogicError::io(format!("cannot create {}: {e}", parent.display()))
                })?;
            }
        }
        let mut tmp_name = self.file.as_os_str().to_os_string();
        tmp_name.push(format!(".{}.tmp", std::process::id()));
        let tmp = PathBuf::from(tmp_name);
        fs::write(&tmp, format!("{}\n", self.data.pretty()))
            .map_err(|e| LogicError::io(format!("cannot write checkpoint: {e}")))?;
        fs::rename(&tmp, &self.file).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            LogicError::io(format!("cannot replace checkpoint: {e}"))
        })?;
        Ok(())
    }

    /// Alias for `flush`, matching the checkpoint API's save name.
    pub fn save(&self) -> Result<()> {
        self.flush()
    }

    /// Delete the checkpoint file and reset in-memory state.
    pub fn clear(&mut self) -> Result<()> {
        match fs::remove_file(&self.file) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => {
                return Err(LogicError::io(format!(
                    "cannot clear checkpoint {}: {e}",
                    self.file.display()
                )))
            }
        }
        self.data = default_data(0, None);
        self.existed = false;
        Ok(())
    }
}

fn default_data(total: i64, updated: Option<String>) -> Json {
    let mut j = Json::obj();
    j.set("version", Json::Int(VERSION))
        .set("frames", Json::Arr(Vec::new()))
        .set("done", Json::Int(0))
        .set("total", Json::Int(total))
        .set(
            "updated",
            updated.map(Json::str).unwrap_or(Json::Null),
        );
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "lm-checkpoint-{}-{}-{}",
            tag,
            std::process::id(),
            crate::util::short_id()
        ))
    }

    #[test]
    fn checkpoint_id_is_safe_and_stable() {
        let mut comp = Json::obj();
        comp.set("id", Json::str("main"));
        let id = checkpoint_id(
            &comp,
            30.0,
            1920,
            1080,
            0,
            90,
            Some("libx264"),
            Path::new("a/b/out.mp4"),
        );
        assert!(!id.contains('/'));
        assert!(id.len() <= 120);
        assert_eq!(
            id,
            checkpoint_id(
                &comp,
                30.0,
                1920,
                1080,
                0,
                90,
                Some("libx264"),
                Path::new("elsewhere/out.mp4"),
            )
        );
    }

    #[test]
    fn round_trip_load_save_frames_clear() {
        let dir = temp_dir("roundtrip");
        let file = dir.join("checkpoint.json");
        let mut ck = Checkpoint::new(&file);
        assert!(!ck.existed);
        assert!(!ck.exists());
        assert_eq!(ck.frames(), Vec::<i64>::new());

        ck.reset(10);
        ck.mark(0, 10);
        ck.mark(3, 10);
        ck.mark(3, 10);
        ck.flush().unwrap();

        let mut again = Checkpoint::new(&file);
        assert!(again.existed);
        assert!(again.exists());
        assert!(again.has(0));
        assert!(again.has(3));
        assert!(!again.has(1));
        assert_eq!(again.frames(), vec![0, 3]);
        assert_eq!(again.data.get("done").and_then(Json::as_i64), Some(2));
        assert_eq!(again.data.get("total").and_then(Json::as_i64), Some(10));
        assert_eq!(
            again.data.get("version").and_then(Json::as_i64),
            Some(VERSION)
        );

        again.set_frames(&[5, 5, 7], 20);
        again.save().unwrap();
        let reloaded = Checkpoint::new(&file);
        assert_eq!(reloaded.frames(), vec![5, 7]);
        assert_eq!(reloaded.data.get("total").and_then(Json::as_i64), Some(20));

        let mut cleared = Checkpoint::new(&file);
        cleared.clear().unwrap();
        assert!(!file.exists());
        assert!(!cleared.exists());
        assert_eq!(cleared.frames(), Vec::<i64>::new());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_malformed_files_start_fresh() {
        let dir = temp_dir("missing");
        let file = dir.join("checkpoint.json");
        let ck = Checkpoint::new(&file);
        assert!(!ck.existed);
        assert_eq!(ck.frames(), Vec::<i64>::new());

        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, "{not json").unwrap();
        let ck = Checkpoint::new(&file);
        assert!(!ck.existed);
        assert_eq!(ck.frames(), Vec::<i64>::new());

        let _ = fs::remove_dir_all(&dir);
    }
}
