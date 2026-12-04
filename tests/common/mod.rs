#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use logic_motion::json::Json;
use logic_motion::project::{CreateOptions, Project};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn tmp_dir(prefix: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "{prefix}{}-{}-{stamp}-{n}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn cleanup(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

pub struct Small {
    pub dir: PathBuf,
    pub project: Project,
}

impl Drop for Small {
    fn drop(&mut self) {
        cleanup(&self.dir);
    }
}

pub fn small_project(
    name: &str,
    width: f64,
    height: f64,
    fps: f64,
    duration: f64,
) -> Small {
    let dir = tmp_dir("lm-test-");
    let options = CreateOptions {
        name: Some(name.to_string()),
        width: Some(width),
        height: Some(height),
        fps: Some(fps),
        duration: Some(duration),
        ..Default::default()
    };
    let project = Project::create(&dir, &options).expect("create project");
    Small { dir, project }
}

impl Small {
    pub fn comp(&self) -> &Json {
        &self.project.comps()[0]
    }

    pub fn comp_mut(&mut self) -> &mut Json {
        self.project
            .data
            .get_mut("comps")
            .and_then(Json::as_arr_mut)
            .and_then(|a| a.get_mut(0))
            .expect("comp")
    }

    pub fn layer(&self, id_or_name: &str) -> &Json {
        logic_motion::project::resolve_layer(self.comp(), id_or_name).expect("layer")
    }

    pub fn layer_mut(&mut self, id_or_name: &str) -> &mut Json {
        let comp = self.comp_mut();
        let idx = {
            let layers = comp.get("layers").and_then(Json::as_arr).expect("layers");
            match logic_motion::project::resolve_layer(comp, id_or_name) {
                Ok(_) => layers
                    .iter()
                    .position(|l| {
                        l.get("id").and_then(Json::as_str) == Some(id_or_name)
                            || l.get("name").and_then(Json::as_str) == Some(id_or_name)
                    })
                    .expect("index"),
                Err(e) => panic!("{e}"),
            }
        };
        comp.get_mut("layers")
            .and_then(Json::as_arr_mut)
            .expect("layers")
            .get_mut(idx)
            .expect("layer")
    }

    /// Build a layer against this project and append it.
    pub fn add(&mut self, spec: &Json) -> Json {
        let layer = logic_motion::layers::make_layer(
            &self.dir,
            &self.project.data,
            self.comp(),
            spec,
        )
        .expect("make layer");
        logic_motion::layers::add_layer(self.comp_mut(), layer, None).expect("add layer")
    }

    /// Run an editing operation and return its result.
    pub fn op(&mut self, name: &str, args: &Json) -> logic_motion::util::Result<Json> {
        logic_motion::ops::execute(&mut self.project, name, args)
    }
}

/* ---------------- JSON builders ---------------- */

pub fn obj(pairs: &[(&str, Json)]) -> Json {
    let mut o = Json::obj();
    for (k, v) in pairs {
        o.set(k, v.clone());
    }
    o
}

pub fn num(n: f64) -> Json {
    Json::num(n)
}

pub fn s(v: &str) -> Json {
    Json::str(v)
}

pub fn arr(v: Vec<Json>) -> Json {
    Json::Arr(v)
}

pub fn num_list(v: &[f64]) -> Json {
    Json::Arr(v.iter().map(|n| Json::num(*n)).collect())
}

/* ---------------- operations used by the ported tests ---------------- */

pub fn add_effect(project: &mut Project, layer: &str, effect_type: &str, params: &Json) -> Json {
    let mut args = params.clone();
    args.set("layer", Json::str(layer));
    args.set("type", Json::str(effect_type));
    logic_motion::ops::execute(project, "effect.add", &args).expect("effect.add")
}

pub fn add_mask(project: &mut Project, layer: &str, spec: &Json) -> Json {
    let mut args = spec.clone();
    args.set("layer", Json::str(layer));
    logic_motion::ops::execute(project, "mask.add", &args).expect("mask.add")
}

pub fn add_marker(project: &mut Project, layer: Option<&str>, spec: &Json) -> Json {
    let mut args = spec.clone();
    if let Some(layer) = layer {
        args.set("layer", Json::str(layer));
    }
    logic_motion::ops::execute(project, "marker.add", &args).expect("marker.add")
}

pub fn remove_marker(project: &mut Project, layer: Option<&str>, which: &Json) -> Json {
    let mut args = Json::obj();
    if let Some(layer) = layer {
        args.set("layer", Json::str(layer));
    }
    args.set("which", which.clone());
    logic_motion::ops::execute(project, "marker.remove", &args).expect("marker.remove")
}

pub fn add_comp(project: &mut Project, spec: &Json) -> Json {
    logic_motion::ops::make_comp(&mut project.data, spec).expect("make comp")
}

pub fn tools_available() -> bool {
    logic_motion::ffmpeg::missing_tools().is_empty()
}

pub fn set_keyframes(layer: &mut Json, prop: &str, list: &[Json]) -> Vec<Json> {
    let normalized = logic_motion::anim::normalize_keyframes(list, prop).expect("keyframes");
    layer
        .get_mut("keyframes")
        .expect("keyframes")
        .set(prop, Json::Arr(normalized.clone()));
    normalized
}

pub fn keyframe(t: f64, v: Json, ease: Option<&str>) -> Json {
    let mut k = obj(&[("t", num(t)), ("v", v)]);
    if let Some(ease) = ease {
        k.set("ease", s(ease));
    }
    k
}

pub fn read_png_size(path: &Path) -> Option<(u32, u32)> {
    let buf = std::fs::read(path).ok()?;
    if buf.len() < 24 || &buf[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]);
    let h = u32::from_be_bytes([buf[20], buf[21], buf[22], buf[23]]);
    Some((w, h))
}

pub fn pixel_at(path: &Path, x: u32, y: u32) -> [u8; 3] {
    let out = std::process::Command::new(logic_motion::ffmpeg::ffmpeg())
        .args([
            "-v",
            "error",
            "-i",
            &path.to_string_lossy(),
            "-vf",
            &format!("crop=1:1:{x}:{y}"),
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .expect("ffmpeg");
    assert!(out.status.success(), "ffmpeg pixel read failed");
    [out.stdout[0], out.stdout[1], out.stdout[2]]
}

/// Generate a sine tone WAV with ffmpeg (mirrors the JS helper).
pub fn tone_file(dir: &Path, name: &str, freq: u32, duration: f64, volume: f64) -> PathBuf {
    let file = dir.join(name);
    let mut cmd = std::process::Command::new(logic_motion::ffmpeg::ffmpeg());
    cmd.args([
        "-y",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        &format!("sine=frequency={freq}:duration={duration}:sample_rate=48000"),
        "-c:a",
        "pcm_s16le",
    ]);
    if (volume - 1.0).abs() > 1e-9 {
        cmd.args(["-af", &format!("volume={volume}")]);
    }
    cmd.arg(&file);
    let out = cmd.output().expect("ffmpeg tone");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    file
}

/// Mean volume in dB of `start..start+dur` below 400 Hz, like the JS duck test.
pub fn mean_db(file: &Path, start: f64, dur: f64) -> Option<f64> {
    let out = std::process::Command::new(logic_motion::ffmpeg::ffmpeg())
        .args([
            "-hide_banner",
            "-i",
            &file.to_string_lossy(),
            "-ss",
            &start.to_string(),
            "-t",
            &dur.to_string(),
            "-af",
            "lowpass=f=400,volumedetect",
            "-f",
            "null",
            "-",
        ])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    for line in text.lines() {
        if let Some(pos) = line.find("mean_volume:") {
            let rest = line[pos + "mean_volume:".len()..].trim();
            let value = rest.split_whitespace().next()?;
            return value.parse().ok();
        }
    }
    None
}

pub fn set_px(comp: &mut Json, key: &str, v: f64) {
    comp.set(key, Json::num(v));
}
