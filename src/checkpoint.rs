//! Crash-resumable render checkpoints (counterpart of `checkpoint.js`).

use std::fs;
use std::path::{Path, PathBuf};

use crate::json::{parse, Json};
use crate::util::{iso_now, Result};

const VERSION: i64 = 1;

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
    pub fn new(file: &Path) -> Checkpoint {
        let mut cp = Checkpoint {
            file: file.to_path_buf(),
            data: Json::obj(),
            existed: false,
        };
        cp.load();
        cp
    }

    fn load(&mut self) {
        let Ok(text) = fs::read_to_string(&self.file) else {
            self.data = default_data(0);
            return;
        };
        let Ok(raw) = parse(&text) else {
            self.data = default_data(0);
            return;
        };
        if raw.get("version").and_then(Json::as_i64) == Some(VERSION) {
            self.existed = raw.get("updated").map(|v| !v.is_null()).unwrap_or(false);
            self.data = raw;
        } else {
            self.data = default_data(0);
        }
    }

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
        self.data = default_data(total);
        self.existed = true;
        let _ = self.flush();
    }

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

    pub fn flush(&self) -> Result<()> {
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| crate::util::LogicError::io(format!("cannot create {}: {e}", parent.display())))?;
        }
        let tmp = self.file.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, format!("{}\n", self.data.pretty()))
            .map_err(|e| crate::util::LogicError::io(format!("cannot write checkpoint: {e}")))?;
        fs::rename(&tmp, &self.file)
            .map_err(|e| crate::util::LogicError::io(format!("cannot replace checkpoint: {e}")))?;
        Ok(())
    }
}

fn default_data(total: i64) -> Json {
    let mut j = Json::obj();
    j.set("version", Json::Int(VERSION))
        .set("frames", Json::Arr(Vec::new()))
        .set("done", Json::Int(0))
        .set("total", Json::Int(total))
        .set("updated", Json::str(iso_now()));
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_id_is_safe() {
        let mut comp = Json::obj();
        comp.set("id", Json::str("main"));
        let id = checkpoint_id(&comp, 30.0, 1920, 1080, 0, 90, Some("libx264"), Path::new("a/b/out.mp4"));
        assert!(!id.contains('/'));
        assert!(id.len() <= 120);
    }
}
