//! Video frame preparation and still extraction (counterpart of `assets.js`).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::easing::hash_string;
use crate::ffmpeg;
use crate::json::Json;
use crate::project::{resolve_comp, Project};
use crate::scene::{asset_key, Assets, SceneAsset};
use crate::util::{clamp, even, round_n, LogicError, Result};

fn jget<'a>(v: &'a Json, key: &str) -> &'a Json {
    v.get(key).unwrap_or(&Json::Null)
}

fn jnum(v: &Json, default: f64) -> f64 {
    v.as_f64().unwrap_or(default)
}

fn jstr(v: &Json, default: &str) -> String {
    v.as_str().unwrap_or(default).to_string()
}

fn mtime_ms(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn target_size(root_comp: &Json, layer: &Json) -> (i64, i64) {
    let media = jget(layer, "media");
    let natural_w = if media.get("sourceWidth").and_then(Json::as_f64).unwrap_or(0.0) > 0.0 {
        jnum(jget(media, "sourceWidth"), 0.0)
    } else if media.get("width").and_then(Json::as_f64).unwrap_or(0.0) > 0.0 {
        jnum(jget(media, "width"), 0.0)
    } else {
        640.0
    };
    let natural_h = if media.get("sourceHeight").and_then(Json::as_f64).unwrap_or(0.0) > 0.0 {
        jnum(jget(media, "sourceHeight"), 0.0)
    } else if media.get("height").and_then(Json::as_f64).unwrap_or(0.0) > 0.0 {
        jnum(jget(media, "height"), 0.0)
    } else {
        360.0
    };
    let max_w = (jnum(jget(root_comp, "width"), 1920.0) * 1.25).max(640.0);
    let width = natural_w.min(max_w);
    let height = natural_h * width / natural_w.max(1.0);
    (even(width).max(2), even(height).max(2))
}

/// Extract every video layer's span (recursively through precomps).
pub fn prepare_assets<'a>(
    project: &Project,
    comp: &Json,
    fps: f64,
    mut on_log: Option<&'a mut (dyn FnMut(&str) + 'static)>,
) -> Result<Assets> {
    let mut assets = Assets::new();
    let mut visited: HashSet<String> = HashSet::new();
    prepare_walk(project, comp, comp, fps, 0, &mut visited, &mut assets, &mut on_log)?;
    Ok(assets)
}

#[allow(clippy::too_many_arguments)]
fn prepare_walk<'a>(
    project: &Project,
    root_comp: &Json,
    current: &Json,
    fps: f64,
    depth: usize,
    visited: &mut HashSet<String>,
    assets: &mut Assets,
    on_log: &mut Option<&'a mut (dyn FnMut(&str) + 'static)>,
) -> Result<()> {
    if depth > 8 {
        return Err(LogicError::invalid(
            "compositions are nested more than 8 levels deep",
        ));
    }
    let id = jstr(jget(current, "id"), "");
    if visited.contains(&id) {
        return Ok(());
    }
    visited.insert(id);
    let layers = current
        .get("layers")
        .and_then(Json::as_arr)
        .cloned()
        .unwrap_or_default();
    for layer in &layers {
        if jget(layer, "enabled").as_bool() == Some(false) {
            continue;
        }
        match jstr(jget(layer, "type"), "").as_str() {
            "video" => {
                let key = asset_key(current, layer);
                let asset = prepare_video(project, root_comp, current, layer, fps, on_log)?;
                assets.insert(key, asset);
            }
            "precomp" => {
                let name = layer
                    .get("precomp")
                    .and_then(|p| p.get("comp"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let sub = resolve_comp(&project.data, name)?.clone();
                prepare_walk(project, root_comp, &sub, fps, depth + 1, visited, assets, on_log)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn prepare_video<'a>(
    project: &Project,
    root_comp: &Json,
    comp: &Json,
    layer: &Json,
    fps: f64,
    on_log: &mut Option<&'a mut (dyn FnMut(&str) + 'static)>,
) -> Result<SceneAsset> {
    let media = jget(layer, "media");
    let src_rel = jstr(jget(media, "src"), "");
    let src = project.resolve(&src_rel);
    if !src.exists() {
        return Err(LogicError::not_found(format!(
            "video file not found: {src_rel} (layer \"{}\")",
            jstr(jget(layer, "name"), "")
        )));
    }
    let size = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    let target = target_size(root_comp, layer);
    let key = [
        src.to_string_lossy().to_string(),
        size.to_string(),
        mtime_ms(&src).to_string(),
        format!("{}", jnum(jget(layer, "in"), 0.0)),
        format!("{}", jnum(jget(layer, "duration"), 0.0)),
        format!("{}", jnum(jget(layer, "speed"), 1.0)),
        format!("{fps}"),
        target.0.to_string(),
        target.1.to_string(),
    ]
    .join("|");
    let hash = format!("{:x}", hash_string(&key));
    let dir = project
        .cache_dir()
        .join("frames")
        .join(format!(
            "{}-{}-{hash}",
            jstr(jget(comp, "id"), ""),
            jstr(jget(layer, "id"), "")
        ));
    let meta_file = dir.join("meta.json");
    if meta_file.exists() {
        if let Ok(text) = fs::read_to_string(&meta_file) {
            if let Ok(meta) = crate::json::parse(&text) {
                let same_key = meta.get("key").and_then(Json::as_str) == Some(key.as_str());
                let count = meta.get("count").and_then(Json::as_i64).unwrap_or(0);
                if same_key && count > 0 && dir.join("f000000.png").exists() {
                    return Ok(SceneAsset {
                        kind: "sequence".into(),
                        path: None,
                        dir: Some(dir),
                        count,
                    });
                }
            }
        }
    }

    if let Some(log) = on_log.as_mut() {
        log(&format!(
            "extracting {} ({}s @ {}fps)",
            jstr(jget(layer, "name"), ""),
            round_n(jnum(jget(layer, "duration"), 0.0), 2),
            fps
        ));
    }
    let count = ffmpeg::extract_frames(
        &src,
        jnum(jget(layer, "in"), 0.0),
        jnum(jget(layer, "duration"), 0.0),
        jnum(jget(layer, "speed"), 1.0),
        fps,
        target.0,
        target.1,
        &dir,
    )?;
    let mut meta = Json::obj();
    meta.set("key", Json::str(&key))
        .set("count", Json::num(count as f64))
        .set("fps", Json::num(fps))
        .set("width", Json::num(target.0 as f64))
        .set("height", Json::num(target.1 as f64))
        .set("dir", Json::str(dir.to_string_lossy().to_string()));
    let _ = fs::write(&meta_file, meta.pretty());
    Ok(SceneAsset {
        kind: "sequence".into(),
        path: None,
        dir: Some(dir),
        count,
    })
}

/// Extract only the frame needed for a still, per video layer.
pub fn prepare_still_assets<'a>(
    project: &Project,
    comp: &Json,
    time: f64,
    mut on_log: Option<&'a mut (dyn FnMut(&str) + 'static)>,
) -> Result<Assets> {
    let mut assets = Assets::new();
    let mut visited: HashSet<String> = HashSet::new();
    prepare_still_walk(project, comp, comp, time, 0, &mut visited, &mut assets, &mut on_log)?;
    Ok(assets)
}

#[allow(clippy::too_many_arguments)]
fn prepare_still_walk<'a>(
    project: &Project,
    root_comp: &Json,
    current: &Json,
    t: f64,
    depth: usize,
    visited: &mut HashSet<String>,
    assets: &mut Assets,
    on_log: &mut Option<&'a mut (dyn FnMut(&str) + 'static)>,
) -> Result<()> {
    if depth > 8 {
        return Err(LogicError::invalid(
            "compositions are nested more than 8 levels deep",
        ));
    }
    let visit_key = format!(
        "{}@{}",
        jstr(jget(current, "id"), ""),
        round_n(t, 4)
    );
    if visited.contains(&visit_key) {
        return Ok(());
    }
    visited.insert(visit_key);
    let layers = current
        .get("layers")
        .and_then(Json::as_arr)
        .cloned()
        .unwrap_or_default();
    for layer in &layers {
        if jget(layer, "enabled").as_bool() == Some(false) {
            continue;
        }
        match jstr(jget(layer, "type"), "").as_str() {
            "video" => {
                let local = t - jnum(jget(layer, "start"), 0.0);
                let duration = jnum(jget(layer, "duration"), 0.0);
                if local < -1e-6 || local > duration + 1e-6 {
                    continue;
                }
                let source_time = jnum(jget(layer, "in"), 0.0)
                    + clamp(local, 0.0, duration) * jnum(jget(layer, "speed"), 1.0);
                let asset =
                    extract_still(project, root_comp, current, layer, source_time, on_log)?;
                assets.insert(asset_key(current, layer), asset);
            }
            "precomp" => {
                let local = t - jnum(jget(layer, "start"), 0.0);
                let duration = jnum(jget(layer, "duration"), 0.0);
                if local < -1e-6 || local > duration + 1e-6 {
                    continue;
                }
                let name = layer
                    .get("precomp")
                    .and_then(|p| p.get("comp"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let sub = resolve_comp(&project.data, name)?.clone();
                let sub_t = jnum(jget(layer, "in"), 0.0)
                    + clamp(local, 0.0, duration) * jnum(jget(layer, "speed"), 1.0);
                prepare_still_walk(
                    project, root_comp, &sub, sub_t, depth + 1, visited, assets, on_log,
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn extract_still<'a>(
    project: &Project,
    root_comp: &Json,
    comp: &Json,
    layer: &Json,
    source_time: f64,
    on_log: &mut Option<&'a mut (dyn FnMut(&str) + 'static)>,
) -> Result<SceneAsset> {
    let media = jget(layer, "media");
    let src_rel = jstr(jget(media, "src"), "");
    let src = project.resolve(&src_rel);
    if !src.exists() {
        return Err(LogicError::not_found(format!(
            "video file not found: {src_rel} (layer \"{}\")",
            jstr(jget(layer, "name"), "")
        )));
    }
    let size = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    let target = target_size(root_comp, layer);
    let key = [
        src.to_string_lossy().to_string(),
        size.to_string(),
        mtime_ms(&src).to_string(),
        round_n(source_time, 4).to_string(),
        target.0.to_string(),
        target.1.to_string(),
    ]
    .join("|");
    let hash = format!("{:x}", hash_string(&key));
    let dir = project
        .cache_dir()
        .join("stills")
        .join(format!(
            "{}-{}-{hash}",
            jstr(jget(comp, "id"), ""),
            jstr(jget(layer, "id"), "")
        ));
    let file = dir.join("frame.png");
    if file.exists() {
        return Ok(SceneAsset {
            kind: "single".into(),
            path: Some(file),
            dir: None,
            count: 1,
        });
    }
    fs::create_dir_all(&dir)
        .map_err(|e| LogicError::io(format!("cannot create {}: {e}", dir.display())))?;
    if let Some(log) = on_log.as_mut() {
        log(&format!(
            "extracting still from {} at {}s",
            jstr(jget(layer, "name"), ""),
            round_n(source_time, 2)
        ));
    }
    let args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-v".into(),
        "error".into(),
        "-ss".into(),
        format!("{source_time}"),
        "-i".into(),
        src.to_string_lossy().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        format!(
            "scale={}:{}:flags=lanczos",
            target.0, target.1
        ),
        file.to_string_lossy().to_string(),
    ];
    ffmpeg::run_ffmpeg_sync(&args)?;
    Ok(SceneAsset {
        kind: "single".into(),
        path: Some(file),
        dir: None,
        count: 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_dimensions() {
        assert_eq!(even(101.0), 102);
        assert_eq!(even(100.0), 100);
    }
}
