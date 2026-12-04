//! Project edit operations (counterpart of `src/ops.js`).

use std::fs;
use std::path::{Path, PathBuf};

use crate::color::{norm_color, norm_fill};
use crate::effects;
use crate::json::Json;
use crate::layers::{self, normalize_marker, normalize_markers, to_vec2};
use crate::path::{delete_path, get_path, set_path};
use crate::project::{
    comp_duration, default_comp, layer_index, resolve_layer, validate_project, Project,
};
use crate::util::{parse_value, round_n, short_id, LogicError, Result};

fn jget<'a>(v: &'a Json, key: &str) -> &'a Json {
    v.get(key).unwrap_or(&Json::Null)
}

fn jnum(v: &Json, default: f64) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(default)
}

fn jstr(v: &Json, default: &str) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| default.to_string())
}

fn truthy(v: &Json) -> bool {
    match v {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Num(n) => *n != 0.0,
        Json::Int(i) => *i != 0,
        Json::Str(s) => !s.is_empty(),
        Json::Arr(a) => !a.is_empty(),
        Json::Obj(_) => true,
    }
}

fn need<'a>(args: &'a Json, key: &str, what: &str) -> Result<&'a Json> {
    match args.get(key) {
        Some(v) if !v.is_null() && !(v.as_str().map(|s| s.is_empty()).unwrap_or(false)) => Ok(v),
        _ => Err(LogicError::invalid(format!("missing {what}"))),
    }
}

fn num_arg(v: &Json, what: &str) -> Result<f64> {
    match v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())) {
        Some(n) if n.is_finite() => Ok(n),
        _ => Err(LogicError::invalid(format!("{what} must be a number"))),
    }
}

fn obj_arg(args: &Json, key: &str) -> Json {
    args.get(key).cloned().unwrap_or_else(Json::obj)
}

/* ---------------- summaries ---------------- */

pub fn project_summary(project: &Project) -> Json {
    let mut out = Json::obj();
    out.set("name", jget(&project.data, "name").clone())
        .set("file", Json::str(project.file.to_string_lossy().to_string()))
        .set("dir", Json::str(project.dir.to_string_lossy().to_string()))
        .set("version", jget(&project.data, "version").clone())
        .set("settings", obj_arg(&project.data, "settings"));
    let comps: Vec<Json> = project
        .comps()
        .iter()
        .map(|c| {
            let mut o = Json::obj();
            o.set("id", jget(c, "id").clone())
                .set("name", jget(c, "name").clone())
                .set("width", jget(c, "width").clone())
                .set("height", jget(c, "height").clone())
                .set("fps", jget(c, "fps").clone())
                .set("duration", jget(c, "duration").clone())
                .set("background", jget(c, "background").clone())
                .set("effects", obj_arg(c, "effects"))
                .set("vignette", jget(c, "vignette").clone())
                .set("grain", jget(c, "grain").clone())
                .set(
                    "layers",
                    Json::Int(c.get("layers").and_then(Json::as_arr).map(|a| a.len()).unwrap_or(0) as i64),
                );
            o
        })
        .collect();
    out.set("comps", Json::Arr(comps));
    out
}

pub fn layer_summary(comp: &Json, layer: &Json) -> Json {
    let mut t = 0.0;
    for l in comp.get("layers").and_then(Json::as_arr).into_iter().flatten() {
        if l.get("id") == layer.get("id") {
            break;
        }
        t += jnum(jget(l, "duration"), 0.0);
    }
    let mut out = Json::obj();
    if let Some(obj) = layer.as_obj() {
        for (k, v) in obj {
            out.set(k, v.clone());
        }
    }
    let index = comp
        .get("layers")
        .and_then(Json::as_arr)
        .and_then(|a| a.iter().position(|l| l.get("id") == layer.get("id")))
        .unwrap_or(0);
    out.set("number", Json::Int(index as i64 + 1))
        .set("timelineStart", Json::num(round_n(t, 4)));
    out
}

/* ---------------- composition helpers ---------------- */

fn sanitize_id_part(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("comp-{}", short_id().chars().take(4).collect::<String>())
    } else {
        trimmed
    }
}

fn comp_key(project: &Project, args: &Json) -> Result<String> {
    let raw = args
        .get("comp")
        .or_else(|| args.get("composition"))
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty());
    match raw {
        Some(k) => Ok(k.to_string()),
        None => project
            .comps()
            .first()
            .and_then(|c| c.get("id"))
            .and_then(Json::as_str)
            .map(str::to_string)
            .ok_or_else(|| LogicError::invalid("project has no compositions")),
    }
}

fn comp_mut<'a>(project: &'a mut Project, args: &Json) -> Result<&'a mut Json> {
    let key = comp_key(project, args)?;
    project.comp_mut(&key)
}

fn layer_index_in(comp: &Json, name: &str) -> Result<usize> {
    let layer = resolve_layer(comp, name)?;
    layer_index(comp, layer).ok_or_else(|| LogicError::not_found(format!("layer not found: {name}")))
}

fn layer_ref<'a>(comp: &'a Json, name: &str) -> Result<&'a Json> {
    resolve_layer(comp, name)
}

fn layer_mut<'a>(comp: &'a mut Json, name: &str) -> Result<&'a mut Json> {
    let i = layer_index_in(comp, name)?;
    Ok(&mut comp
        .get_mut("layers")
        .and_then(Json::as_arr_mut)
        .ok_or_else(|| LogicError::invalid("composition has no layers"))?[i])
}

pub fn make_comp(data: &mut Json, spec: &Json) -> Result<Json> {
    let name_raw = spec.get("name").and_then(Json::as_str);
    let id = spec
        .get("id")
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| name_raw.map(sanitize_id_part))
        .unwrap_or_else(|| format!("comp-{}", short_id().chars().take(4).collect::<String>()));
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
    {
        return Err(LogicError::invalid(
            "composition id may only contain letters, numbers, _ . -",
        ));
    }
    let comps = data
        .get_mut("comps")
        .and_then(Json::as_arr_mut)
        .ok_or_else(|| LogicError::invalid("project has no comps"))?;
    if comps
        .iter()
        .any(|c| c.get("id").and_then(Json::as_str) == Some(&id))
    {
        return Err(LogicError::conflict(format!("composition \"{id}\" already exists")));
    }
    let name = name_raw.unwrap_or(&id).to_string();
    let mut comp = default_comp(&id, &name);
    if let Some(size) = spec.get("size").and_then(Json::as_str) {
        let (w, h) = crate::util::parse_dims(size)?;
        comp.set("width", Json::num(w)).set("height", Json::num(h));
    }
    for key in ["width", "height", "fps", "duration"] {
        if let Some(v) = spec.get(key).filter(|v| truthy(v)) {
            comp.set(key, Json::num(jnum(v, 0.0)));
        }
    }
    if let Some(bg) = spec.get("background").filter(|v| !v.is_null()) {
        let fill = norm_fill(Some(bg), "#000000")?;
        comp.set("background", fill);
    }
    Ok(comp)
}

/* ---------------- property aliases ---------------- */

fn canonical_property(prop: &str) -> String {
    let mapped = match prop {
        "position" => "transform.position",
        "anchor" => "transform.anchor",
        "scale" => "transform.scale",
        "rotation" => "transform.rotation",
        "opacity" => "transform.opacity",
        "blend" => "blend",
        "start" => "start",
        "duration" => "duration",
        "in" => "in",
        "speed" => "speed",
        "name" => "name",
        "enabled" => "enabled",
        "volume" => "audio.volume",
        "color" => "text.color",
        "size" => "text.size",
        "tracking" => "text.letterSpacing",
        "fontSize" => "text.size",
        "font" => "text.font",
        "text" => "text.value",
        "align" => "text.align",
        "baseline" => "text.baseline",
        "fill" => "shape.fill",
        "stroke" => "shape.stroke",
        "strokeWidth" => "shape.strokeWidth",
        "radius" => "shape.radius",
        "width" => "shape.width",
        "height" => "shape.height",
        "src" => "media.src",
        "fit" => "media.fit",
        "feather" => "masks[0].feather",
        "z" => "transform.z",
        "guide" => "guide",
        "solo" => "solo",
        "posterize" => "posterizeTime",
        "motion-blur" => "motionBlur",
        other => other,
    };
    mapped.to_string()
}

fn is_numeric_value(v: &Json) -> bool {
    match v {
        Json::Num(n) => n.is_finite(),
        Json::Int(_) => true,
        Json::Arr(a) => !a.is_empty() && a.iter().all(is_numeric_value),
        _ => false,
    }
}

pub fn normalize_motion_blur(spec: &Json) -> Result<Json> {
    let obj = if spec.as_bool() == Some(true) {
        Json::obj()
    } else if spec.as_obj().is_some() {
        spec.clone()
    } else {
        return Err(LogicError::invalid(
            "motionBlur must be true or {shutter, samples}",
        ));
    };
    let shutter = jnum(jget(&obj, "shutter"), 0.5);
    let samples = jnum(jget(&obj, "samples"), 5.0).round() as i64;
    if !(shutter > 0.0) || shutter > 2.0 {
        return Err(LogicError::invalid("motion blur shutter must be in (0, 2]"));
    }
    if !(2..=16).contains(&samples) {
        return Err(LogicError::invalid("motion blur samples must be between 2 and 16"));
    }
    let mut out = Json::obj();
    out.set("enabled", Json::Bool(jget(&obj, "enabled").as_bool() != Some(false)))
        .set("shutter", Json::num(shutter))
        .set("samples", Json::Int(samples));
    Ok(out)
}

fn nullish(v: &Json) -> bool {
    v.is_null()
        || v.as_bool() == Some(false)
        || v.as_str().map(|s| s.is_empty() || s == "null").unwrap_or(false)
}

pub fn set_layer_property(layer: &mut Json, prop: &str, raw: &Json) -> Result<Json> {
    let p = canonical_property(prop);
    let mut value = raw.clone();
    let type_name = jstr(jget(layer, "type"), "");
    match p.as_str() {
        "start" => {
            let n = num_arg(&value, "start")?;
            value = Json::num(n);
        }
        "duration" => {
            let n = num_arg(&value, "duration")?;
            if !(n > 0.0) {
                return Err(LogicError::invalid("duration must be > 0"));
            }
            value = Json::num(n);
        }
        "in" => {
            let n = num_arg(&value, "in")?;
            if n < 0.0 {
                return Err(LogicError::invalid("in must be >= 0"));
            }
            value = Json::num(n);
        }
        "speed" => {
            let n = num_arg(&value, "speed")?;
            if !(n > 0.0) {
                return Err(LogicError::invalid("speed must be > 0"));
            }
            value = Json::num(n);
        }
        "name" => value = Json::str(jstr(&value, "")),
        "enabled" | "guide" | "solo" | "audio.enabled" => {
            value = Json::Bool(
                value.as_bool() == Some(true)
                    || value.as_str() == Some("true")
                    || value.as_i64() == Some(1),
            )
        }
        "blend" => {
            let s = jstr(&value, "");
            let allowed = [
                "normal", "add", "screen", "multiply", "overlay", "soft-light", "hard-light",
                "difference", "exclusion", "lighten", "darken", "color-dodge", "color-burn",
            ];
            if !allowed.contains(&s.as_str()) {
                return Err(LogicError::invalid(format!("unknown blend mode \"{s}\"")));
            }
            value = Json::str(s);
        }
        "posterizeTime" => {
            if nullish(&value) {
                value = Json::Null;
            } else {
                let n = num_arg(&value, "posterizeTime")?;
                if !(n > 0.0) {
                    return Err(LogicError::invalid("posterizeTime must be > 0 or null"));
                }
                value = Json::num(n);
            }
        }
        "motionBlur" => {
            if nullish(&value) {
                value = Json::Null;
            } else {
                value = normalize_motion_blur(&value)?;
            }
        }
        "transform.z" => value = Json::num(num_arg(&value, "transform.z")?),
        "text.path" => {
            if nullish(&value) {
                value = Json::Null;
            } else {
                value = Json::str(jstr(&value, ""));
            }
        }
        "text.pathOffset" => value = Json::num(num_arg(&value, "text.pathOffset")?),
        "camera.zoom" | "camera.focus" => {
            let n = num_arg(&value, &p)?;
            if !(n > 0.0) {
                return Err(LogicError::invalid(format!("{p} must be > 0")));
            }
            value = Json::num(n);
        }
        "camera.aperture" => {
            let n = num_arg(&value, &p)?;
            if n < 0.0 {
                return Err(LogicError::invalid("camera.aperture must be >= 0"));
            }
            value = Json::num(n);
        }
        "transform.position" | "transform.anchor" | "transform.scale" => {
            value = Json::Arr(to_vec2(&value, &p)?);
        }
        "transform.rotation" | "transform.opacity" => {
            value = Json::num(num_arg(&value, &p)?)
        }
        "text.value" => value = Json::str(jstr(&value, "")),
        "text.size" => {
            let n = num_arg(&value, "text size")?;
            if !(n > 0.0) {
                return Err(LogicError::invalid("text size must be > 0"));
            }
            value = Json::num(n);
        }
        "text.color" => value = Json::str(norm_color(Some(&value), "#ffffff")?),
        "text.align" => {
            let s = jstr(&value, "");
            if !["left", "center", "right"].contains(&s.as_str()) {
                return Err(LogicError::invalid("align must be one of left, center, right"));
            }
            value = Json::str(s);
        }
        "text.baseline" => {
            let s = jstr(&value, "");
            if !["top", "middle", "bottom"].contains(&s.as_str()) {
                return Err(LogicError::invalid(
                    "baseline must be one of top, middle, bottom",
                ));
            }
            value = Json::str(s);
        }
        "text.maxWidth" => {
            if nullish(&value) {
                value = Json::Null;
            } else {
                let n = num_arg(&value, "maxWidth")?;
                if !(n > 0.0) {
                    return Err(LogicError::invalid("maxWidth must be > 0"));
                }
                value = Json::num(n);
            }
        }
        "text.lineHeight" | "text.letterSpacing" => value = Json::num(num_arg(&value, &p)?),
        "text.stroke" => value = layers::normalize_text_stroke(Some(&value), None)?,
        "text.shadow" => {
            if nullish(&value) {
                value = Json::Null;
            } else {
                value = layers::normalize_text_shadow(Some(&value))?;
            }
        }
        "solid.color" => value = Json::str(norm_color(Some(&value), "#ffffff")?),
        "solid.width" | "solid.height" => {
            let n = num_arg(&value, &p)?;
            if !(n > 0.0) {
                return Err(LogicError::invalid(format!("{p} must be > 0")));
            }
            value = Json::num(n);
        }
        "solid.radius" => {
            let n = num_arg(&value, &p)?;
            if n < 0.0 {
                return Err(LogicError::invalid(format!("{p} must be >= 0")));
            }
            value = Json::num(n);
        }
        "shape.fill" => value = norm_fill(Some(&value), "#ffffff")?,
        "shape.stroke" => {
            let s = jstr(&value, "");
            if nullish(&value) || s == "none" {
                value = Json::Null;
            } else {
                value = Json::str(norm_color(Some(&value), "#ffffff")?);
            }
        }
        "shape.width" | "shape.height" => {
            let n = num_arg(&value, &p)?;
            if !(n > 0.0) {
                return Err(LogicError::invalid(format!("{p} must be > 0")));
            }
            value = Json::num(n);
        }
        "shape.radius" | "shape.strokeWidth" => {
            let n = num_arg(&value, &p)?;
            if n < 0.0 {
                return Err(LogicError::invalid(format!("{p} must be >= 0")));
            }
            value = Json::num(n);
        }
        "shape.kind" => {
            let s = jstr(&value, "");
            if !["rect", "ellipse", "polygon", "star", "line", "path"].contains(&s.as_str()) {
                return Err(LogicError::invalid(format!("unknown shape \"{s}\"")));
            }
            value = Json::str(s);
        }
        "media.width" | "media.height" => {
            let n = num_arg(&value, &p)?;
            if !(n > 0.0) {
                return Err(LogicError::invalid(format!("{p} must be > 0")));
            }
            value = Json::num(n);
        }
        "media.fit" => {
            let s = jstr(&value, "");
            if !["contain", "cover", "fill", "none"].contains(&s.as_str()) {
                return Err(LogicError::invalid(
                    "fit must be one of contain, cover, fill, none",
                ));
            }
            value = Json::str(s);
        }
        "audio.volume" | "audio.fadeIn" | "audio.fadeOut" => {
            let n = num_arg(&value, &p)?;
            if n < 0.0 {
                return Err(LogicError::invalid(format!("{p} must be >= 0")));
            }
            value = Json::num(n);
        }
        "matte" => {
            if nullish(&value) {
                value = Json::Null;
            } else if value.as_obj().is_some() {
                let mut m = Json::obj();
                m.set(
                    "source",
                    Json::str(
                        value
                            .get("source")
                            .or_else(|| value.get("from"))
                            .and_then(Json::as_str)
                            .unwrap_or(""),
                    ),
                )
                .set(
                    "mode",
                    Json::str(value.get("mode").and_then(Json::as_str).unwrap_or("alpha")),
                );
                value = m;
            } else {
                let mut m = Json::obj();
                m.set("source", Json::str(jstr(&value, "")))
                    .set("mode", Json::str("alpha"));
                value = m;
            }
        }
        _ => {}
    }

    if get_path(layer, &p).is_none() {
        // A new nested property is fine as long as the parent path exists.
        if crate::path::split_path(&p).map(|k| k.is_empty()).unwrap_or(true) {
            return Err(LogicError::invalid(format!("invalid property \"{prop}\"")));
        }
    }
    set_path(layer, &p, value.clone())?;
    if type_name == "shape"
        && p == "shape.kind"
        && value.as_str() == Some("path")
        && layer
            .get("shape")
            .and_then(|s| s.get("path"))
            .map(|v| v.is_null())
            .unwrap_or(true)
    {
        return Err(LogicError::invalid(
            "shape kind \"path\" needs shape.path set to an SVG path first",
        ));
    }
    Ok(value)
}

/* ---------------- keyframes and expressions ---------------- */

pub fn set_keyframe(
    layer: &mut Json,
    prop: &str,
    time: f64,
    value: Json,
    ease: Option<&Json>,
) -> Result<Json> {
    let p = canonical_property(prop);
    if !layers::is_animatable(layer, &p) {
        return Err(LogicError::invalid(format!(
            "\"{prop}\" is not an animatable property on a {} layer",
            jstr(jget(layer, "type"), "")
        )));
    }
    if !time.is_finite() {
        return Err(LogicError::invalid("keyframe time must be a number"));
    }
    let value = if ["transform.position", "transform.anchor", "transform.scale"].contains(&p.as_str())
    {
        Json::Arr(to_vec2(&value, &p)?)
    } else {
        value
    };
    if !is_numeric_value(&value) {
        return Err(LogicError::invalid(
            "keyframe value must be a number or an array of numbers",
        ));
    }
    let mut kf = Json::obj();
    kf.set("t", Json::num(round_n(time, 5)))
        .set("v", value);
    if let Some(ease) = ease.filter(|e| !e.is_null()) {
        let mut a = Json::obj();
        a.set("t", Json::num(0.0)).set("v", Json::num(0.0)).set("ease", ease.clone());
        let mut b = Json::obj();
        b.set("t", Json::num(1.0)).set("v", Json::num(1.0));
        let list = crate::anim::normalize_keyframes(&[a, b], &format!("{p} ease"))?;
        if let Some(e) = list.first().and_then(|k| k.get("ease")) {
            kf.set("ease", e.clone());
        }
    }
    let mut list = layer
        .get("keyframes")
        .and_then(|k| k.get(&p))
        .and_then(Json::as_arr)
        .cloned()
        .unwrap_or_default();
    let existing = list
        .iter()
        .position(|k| (jnum(jget(k, "t"), 0.0) - round_n(time, 5)).abs() < 1e-6);
    if let Some(i) = existing {
        list[i] = kf.clone();
    } else {
        list.push(kf.clone());
    }
    let normalized = crate::anim::normalize_keyframes(&list, &format!("keyframes.{p}"))?;
    layer
        .get_mut("keyframes")
        .ok_or_else(|| LogicError::invalid("layer has no keyframes"))?
        .set(&p, Json::Arr(normalized));
    Ok(kf)
}

pub fn remove_keyframe(layer: &mut Json, prop: &str, time: Option<f64>) -> Result<usize> {
    let p = canonical_property(prop);
    let list = layer
        .get("keyframes")
        .and_then(|k| k.get(&p))
        .and_then(Json::as_arr)
        .cloned()
        .unwrap_or_default();
    if list.is_empty() {
        return Err(LogicError::invalid(format!("no keyframes on \"{p}\"")));
    }
    let before = list.len();
    let filtered: Vec<Json> = match time {
        None => Vec::new(),
        Some(t) => list
            .iter()
            .filter(|k| (jnum(jget(k, "t"), 0.0) - t).abs() > 1e-6)
            .cloned()
            .collect(),
    };
    if let Some(t) = time {
        if filtered.len() == before {
            return Err(LogicError::invalid(format!("no keyframe at t={t} on \"{p}\"")));
        }
    }
    let removed = before - filtered.len();
    let keyframes = layer
        .get_mut("keyframes")
        .ok_or_else(|| LogicError::invalid("layer has no keyframes"))?;
    if filtered.is_empty() {
        keyframes.remove(&p);
    } else {
        keyframes.set(&p, Json::Arr(filtered));
    }
    Ok(removed)
}

pub fn set_expression(layer: &mut Json, prop: &str, expr: &str) -> Result<String> {
    let p = canonical_property(prop);
    if !layers::is_animatable(layer, &p) {
        return Err(LogicError::invalid(format!(
            "\"{prop}\" is not an animatable property on a {} layer",
            jstr(jget(layer, "type"), "")
        )));
    }
    crate::expr::check(expr)?;
    layer
        .get_mut("expressions")
        .ok_or_else(|| LogicError::invalid("layer has no expressions"))?
        .set(&p, Json::str(expr));
    Ok(p)
}

pub fn remove_expression(layer: &mut Json, prop: &str) -> Result<String> {
    let p = canonical_property(prop);
    let present = layer
        .get("expressions")
        .and_then(|e| e.get(&p))
        .is_some();
    if !present {
        return Err(LogicError::invalid(format!("no expression on \"{p}\"")));
    }
    layer.get_mut("expressions").unwrap().remove(&p);
    Ok(p)
}

/* ---------------- effects & masks ---------------- */

pub fn build_effect(effect_type: &str, params: &Json) -> Result<Json> {
    let mut fx = effects::effect_defaults(effect_type)?;
    if let Some(obj) = params.as_obj() {
        for (k, v) in obj {
            if k == "type" {
                continue;
            }
            let Some(current) = fx.get(k).cloned() else {
                let keys: Vec<String> = fx
                    .as_obj()
                    .map(|o| o.iter().filter(|(n, _)| n != "type").map(|(n, _)| n.clone()).collect())
                    .unwrap_or_default();
                return Err(LogicError::invalid(format!(
                    "effect \"{effect_type}\" has no parameter \"{k}\". Try: {}",
                    keys.join(", ")
                )));
            };
            if matches!(current, Json::Num(_) | Json::Int(_)) {
                let n = v
                    .as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                    .ok_or_else(|| {
                        LogicError::invalid(format!("effect {effect_type}.{k} must be a number"))
                    })?;
                fx.set(k, Json::num(n));
            } else {
                fx.set(k, v.clone());
            }
        }
    }
    if matches!(effect_type, "shadow" | "glow" | "tint") {
        let color = fx.get("color").cloned().unwrap_or_else(|| Json::str("#ffffff"));
        fx.set("color", Json::str(norm_color(Some(&color), "#ffffff")?));
    }
    Ok(fx)
}

fn normalize_mask(spec: &Json, i: usize) -> Result<Json> {
    let kind = spec
        .get("kind")
        .or_else(|| spec.get("shape"))
        .and_then(Json::as_str)
        .unwrap_or("rect")
        .to_string();
    if !["rect", "ellipse", "path"].contains(&kind.as_str()) {
        return Err(LogicError::invalid("mask kind must be one of rect, ellipse, path"));
    }
    let mode = spec
        .get("mode")
        .and_then(Json::as_str)
        .unwrap_or("add")
        .to_string();
    if !["add", "subtract", "intersect"].contains(&mode.as_str()) {
        return Err(LogicError::invalid(
            "mask mode must be one of add, subtract, intersect",
        ));
    }
    let width = jnum(jget(spec, "width"), 600.0);
    let height = jnum(jget(spec, "height"), 600.0);
    let feather = jnum(jget(spec, "feather"), 0.0);
    if !(width > 0.0) || !(height > 0.0) {
        return Err(LogicError::invalid(format!(
            "mask {}: width and height must be > 0",
            i + 1
        )));
    }
    if feather < 0.0 {
        return Err(LogicError::invalid(format!(
            "mask {}: feather must be >= 0",
            i + 1
        )));
    }
    let offset = match spec.get("offset") {
        Some(Json::Arr(a)) => Json::Arr(a.iter().map(|v| Json::num(jnum(v, 0.0))).collect()),
        Some(Json::Str(s)) => Json::Arr(
            s.split(',')
                .map(|p| Json::num(p.trim().parse().unwrap_or(0.0)))
                .collect(),
        ),
        _ => Json::Arr(vec![Json::num(0.0), Json::num(0.0)]),
    };
    if offset.as_arr().map(|a| a.len()) != Some(2)
        || offset
            .as_arr()
            .map(|a| a.iter().any(|v| v.as_f64().is_none()))
            .unwrap_or(true)
    {
        return Err(LogicError::invalid(format!(
            "mask {}: offset must be [x, y]",
            i + 1
        )));
    }
    let path = spec.get("path").cloned().unwrap_or(Json::Null);
    if kind == "path" && path.is_null() {
        return Err(LogicError::invalid("mask kind \"path\" needs a path"));
    }
    let mut mask = Json::obj();
    mask.set("kind", Json::str(kind))
        .set("mode", Json::str(mode))
        .set("width", Json::num(width))
        .set("height", Json::num(height))
        .set("radius", Json::num(jnum(jget(spec, "radius"), 0.0)))
        .set("path", path)
        .set("feather", Json::num(feather))
        .set("opacity", Json::num(jnum(jget(spec, "opacity"), 1.0)))
        .set("inverted", Json::Bool(spec.get("inverted").and_then(Json::as_bool) == Some(true)))
        .set("offset", offset);
    Ok(mask)
}

/* ---------------- markers ---------------- */

fn marker_owner<'a>(project: &'a mut Project, args: &Json) -> Result<&'a mut Json> {
    if let Some(layer) = args.get("layer").and_then(Json::as_str).filter(|s| !s.is_empty()) {
        let comp = comp_mut(project, args)?;
        layer_mut(comp, layer)
    } else {
        comp_mut(project, args)
    }
}

fn marker_read_owner<'a>(project: &'a Project, args: &Json) -> Result<&'a Json> {
    if let Some(layer) = args.get("layer").and_then(Json::as_str).filter(|s| !s.is_empty()) {
        let comp = project.comp(&comp_key(project, args)?)?;
        layer_ref(comp, layer)
    } else {
        project.comp(&comp_key(project, args)?)
    }
}

/* ---------------- operation dispatch ---------------- */

pub fn is_mutating(name: &str) -> bool {
    matches!(
        op_name(name),
        "project.set"
            | "comp.add"
            | "comp.set"
            | "comp.remove"
            | "layer.add"
            | "layer.set"
            | "layer.remove"
            | "layer.move"
            | "layer.duplicate"
            | "marker.add"
            | "marker.remove"
            | "keyframe.set"
            | "keyframe.remove"
            | "expression.set"
            | "expression.remove"
            | "effect.add"
            | "effect.remove"
            | "mask.add"
            | "mask.remove"
            | "batch"
    )
}

pub fn needs_project(name: &str) -> bool {
    !matches!(op_name(name), "project.create" | "fonts" | "schema" | "examples" | "doctor")
}

pub fn op_name(name: &str) -> &str {
    match name {
        "init" | "create" => "project.create",
        "info" | "inspect" => "project.info",
        "comp.new" => "comp.add",
        "comp.rm" => "comp.remove",
        "comp.ls" => "comp.list",
        "layer.new" => "layer.add",
        "layer.rm" => "layer.remove",
        "layer.ls" => "layer.list",
        "layer.mv" => "layer.move",
        "layer.dup" => "layer.duplicate",
        "key.set" => "keyframe.set",
        "key.rm" => "keyframe.remove",
        "key.ls" => "keyframe.list",
        "expr.set" => "expression.set",
        "expr.rm" => "expression.remove",
        "mask.rm" => "mask.remove",
        "effect.rm" => "effect.remove",
        "export" => "render",
        "frame" => "still",
        "cache.rm" => "cache.clear",
        "project.validate" => "validate",
        other => other,
    }
}

pub fn execute(project: &mut Project, name: &str, args: &Json) -> Result<Json> {
    let op = op_name(name);
    match op {
        "project.info" => Ok(project_summary(project)),
        "project.set" => {
            if let Some(v) = args.get("name") {
                project.data.set("name", Json::str(jstr(v, "")));
            }
            if let Some(v) = args.get("jobs") {
                let n = num_arg(v, "jobs")?;
                if n < 0.0 || n.fract() != 0.0 {
                    return Err(LogicError::invalid("jobs must be an integer"));
                }
                project
                    .settings()
                    .set("jobs", Json::Int(n as i64));
            }
            if let Some(v) = args.get("cache") {
                project.settings().set("cache", Json::str(jstr(v, "")));
            }
            Ok(project_summary(project))
        }
        "comp.add" => {
            let comp = make_comp(&mut project.data, args)?;
            let id = jget(&comp, "id").clone();
            project
                .data
                .get_mut("comps")
                .and_then(Json::as_arr_mut)
                .ok_or_else(|| LogicError::invalid("project has no comps"))?
                .push(comp.clone());
            let _ = id;
            Ok(comp)
        }
        "comp.list" => {
            let comps: Vec<Json> = project
                .comps()
                .iter()
                .map(|c| {
                    let mut o = Json::obj();
                    o.set("id", jget(c, "id").clone())
                        .set("name", jget(c, "name").clone())
                        .set("width", jget(c, "width").clone())
                        .set("height", jget(c, "height").clone())
                        .set("fps", jget(c, "fps").clone())
                        .set("duration", jget(c, "duration").clone())
                        .set("background", jget(c, "background").clone())
                        .set(
                            "layers",
                            Json::Int(
                                c.get("layers").and_then(Json::as_arr).map(|a| a.len()).unwrap_or(0)
                                    as i64,
                            ),
                        );
                    o
                })
                .collect();
            Ok(Json::Arr(comps))
        }
        "comp.set" => {
            let comp = comp_mut(project, args)?;
            if let Some(v) = args.get("name") {
                comp.set("name", Json::str(jstr(v, "")));
            }
            if let Some(size) = args.get("size").and_then(Json::as_str) {
                let (w, h) = crate::util::parse_dims(size)?;
                comp.set("width", Json::num(w)).set("height", Json::num(h));
            }
            for key in ["width", "height", "fps", "duration"] {
                if let Some(v) = args.get(key) {
                    let n = num_arg(v, key)?;
                    if !(n > 0.0) {
                        return Err(LogicError::invalid(format!("{key} must be > 0")));
                    }
                    comp.set(key, Json::num(n));
                }
            }
            if let Some(v) = args.get("background").or_else(|| args.get("bg")) {
                comp.set("background", norm_fill(Some(v), "#000000")?);
            }
            if let Some(v) = args.get("effects") {
                comp.set("effects", v.clone());
            }
            if let Some(v) = args.get("vignette") {
                comp.set("vignette", v.clone());
            }
            if let Some(v) = args.get("grain") {
                comp.set("grain", v.clone());
            }
            Ok(comp.clone())
        }
        "comp.remove" => {
            let key = comp_key(project, args)?;
            let comps = project
                .data
                .get_mut("comps")
                .and_then(Json::as_arr_mut)
                .ok_or_else(|| LogicError::invalid("project has no comps"))?;
            if comps.len() == 1 {
                return Err(LogicError::invalid("cannot remove the only composition"));
            }
            let idx = comps
                .iter()
                .position(|c| {
                    c.get("id").and_then(Json::as_str) == Some(&key)
                        || c.get("name")
                            .and_then(Json::as_str)
                            .map(|n| n.eq_ignore_ascii_case(&key))
                            .unwrap_or(false)
                })
                .ok_or_else(|| LogicError::not_found(format!("composition not found: {key}")))?;
            let id = comps[idx]
                .get("id")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let used = comps.iter().any(|c| {
                c.get("layers")
                    .and_then(Json::as_arr)
                    .map(|ls| {
                        ls.iter().any(|l| {
                            l.get("type").and_then(Json::as_str) == Some("precomp")
                                && l.get("precomp")
                                    .and_then(|p| p.get("comp"))
                                    .and_then(Json::as_str)
                                    == Some(&id)
                        })
                    })
                    .unwrap_or(false)
            });
            if used {
                return Err(LogicError::invalid(format!(
                    "composition \"{id}\" is used by a precomp layer; remove those layers first"
                )));
            }
            comps.remove(idx);
            let mut out = Json::obj();
            out.set("removed", Json::str(id));
            Ok(out)
        }
        "layer.add" => {
            let idx = args
                .get("index")
                .and_then(Json::as_f64)
                .map(|n| (n as i64 - 1).max(0) as usize);
            let spec = normalize_layer_spec(args);
            let root = project.data.clone();
            let dir = project.dir.clone();
            let comp = comp_mut(project, args)?;
            let layer = layers::make_layer(&dir, &root, comp, &spec)?;
            let added = layers::add_layer(comp, layer, idx)?;
            Ok(layer_summary(comp, &added))
        }
        "layer.list" => {
            let comp = comp_mut(project, args)?;
            let list: Vec<Json> = comp
                .get("layers")
                .and_then(Json::as_arr)
                .map(|ls| ls.iter().map(|l| layer_summary(comp, l)).collect())
                .unwrap_or_default();
            let mut out = Json::obj();
            out.set("comp", jget(comp, "id").clone())
                .set("duration", jget(comp, "duration").clone())
                .set("layers", Json::Arr(list));
            Ok(out)
        }
        "layer.get" => {
            let key = comp_key(project, args)?;
            let comp = project.comp(&key)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            Ok(layer_summary(comp, layer_ref(comp, &name)?))
        }
        "layer.set" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            if let Some(values) = args.get("values").filter(|v| v.as_obj().is_some()) {
                let mut out = Json::obj();
                for (k, v) in values.as_obj().unwrap() {
                    let applied = set_layer_property(layer, k, &parse_value(v))?;
                    out.set(k, applied);
                }
                let mut result = Json::obj();
                result
                    .set("layer", jget(layer, "id").clone())
                    .set("values", out);
                return Ok(result);
            }
            let prop = jstr(need(args, "property", "property name")?, "");
            let value = parse_value(args.get("value").unwrap_or(&Json::Null));
            let applied = set_layer_property(layer, &prop, &value)?;
            let mut out = Json::obj();
            out.set("layer", jget(layer, "id").clone())
                .set("property", Json::str(prop))
                .set("value", applied);
            Ok(out)
        }
        "layer.remove" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_ref(comp, &name)?.clone();
            let id = jstr(jget(&layer, "id"), "");
            layers::remove_layer(comp, &id)?;
            let mut out = Json::obj();
            out.set("removed", Json::str(id)).set(
                "layers",
                Json::Int(comp.get("layers").and_then(Json::as_arr).map(|a| a.len()).unwrap_or(0) as i64),
            );
            Ok(out)
        }
        "layer.move" => {
            let comp = comp_mut(project, args)?;
            let from = num_arg(need(args, "from", "from layer number")?, "from")? as i64;
            let to = num_arg(need(args, "to", "to layer number")?, "to")? as i64;
            layers::move_layer(comp, (from - 1).max(0) as usize, (to - 1).max(0) as usize)?;
            let ids: Vec<Json> = comp
                .get("layers")
                .and_then(Json::as_arr)
                .map(|ls| ls.iter().map(|l| jget(l, "id").clone()).collect())
                .unwrap_or_default();
            Ok(Json::Arr(ids))
        }
        "layer.duplicate" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let id = jstr(jget(layer_ref(comp, &name)?, "id"), "");
            let copy = layers::duplicate_layer(comp, &id)?;
            Ok(layer_summary(comp, &copy))
        }
        "marker.add" => {
            let spec = args.clone();
            let owner = marker_owner(project, args)?;
            let marker = normalize_marker(&spec, 0)?;
            let mut list = owner
                .get("markers")
                .and_then(Json::as_arr)
                .cloned()
                .unwrap_or_default();
            list.push(marker.clone());
            list.sort_by(|a, b| {
                jnum(jget(a, "time"), 0.0)
                    .partial_cmp(&jnum(jget(b, "time"), 0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            owner.set("markers", Json::Arr(list.clone()));
            let mut out = Json::obj();
            out.set("marker", marker).set("markers", Json::Arr(list));
            Ok(out)
        }
        "marker.remove" => {
            let which = args
                .get("index")
                .or_else(|| args.get("name"))
                .or_else(|| args.get("which"))
                .cloned()
                .unwrap_or(Json::Int(1));
            let owner = marker_owner(project, args)?;
            let mut list = owner
                .get("markers")
                .and_then(Json::as_arr)
                .cloned()
                .unwrap_or_default();
            if list.is_empty() {
                return Err(LogicError::invalid("no markers"));
            }
            let index = match &which {
                Json::Num(_) | Json::Int(_) => {
                    let n = which.as_f64().unwrap_or(1.0) as i64 - 1;
                    if n < 0 || n as usize >= list.len() {
                        return Err(LogicError::not_found(format!("no marker {which:?}")));
                    }
                    n as usize
                }
                Json::Str(s) if s.chars().all(|c| c.is_ascii_digit()) && !s.is_empty() => {
                    let n = s.parse::<i64>().unwrap_or(1) - 1;
                    if n < 0 || n as usize >= list.len() {
                        return Err(LogicError::not_found(format!("no marker {s}")));
                    }
                    n as usize
                }
                Json::Str(s) => list
                    .iter()
                    .position(|m| {
                        jstr(jget(m, "name"), "").eq_ignore_ascii_case(s)
                    })
                    .ok_or_else(|| LogicError::not_found(format!("no marker {s}")))?,
                _ => 0,
            };
            let removed = list.remove(index);
            owner.set("markers", Json::Arr(list.clone()));
            let mut out = Json::obj();
            out.set("removed", removed).set("markers", Json::Arr(list));
            Ok(out)
        }
        "marker.list" => {
            let owner = marker_read_owner(project, args)?;
            let mut out = Json::obj();
            out.set(
                "markers",
                owner.get("markers").cloned().unwrap_or_else(|| Json::Arr(vec![])),
            );
            Ok(out)
        }
        "keyframe.set" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let prop = jstr(need(args, "property", "property")?, "");
            let time = num_arg(need(args, "time", "keyframe time")?, "time")?;
            let value = parse_value(need(args, "value", "keyframe value")?);
            let kf = crate::ops::set_keyframe(
                layer,
                &prop,
                time,
                value,
                args.get("ease"),
            )?;
            let mut out = Json::obj();
            out.set("layer", jget(layer, "id").clone())
                .set("property", Json::str(prop))
                .set("keyframe", kf)
                .set(
                    "keyframes",
                    layer.get("keyframes").cloned().unwrap_or_else(Json::obj),
                );
            Ok(out)
        }
        "keyframe.remove" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let prop = jstr(need(args, "property", "property")?, "");
            let time = args
                .get("time")
                .and_then(Json::as_f64)
                .or_else(|| args.get("time").and_then(Json::as_str).and_then(|s| s.parse().ok()));
            let removed = remove_keyframe(layer, &prop, time)?;
            let mut out = Json::obj();
            out.set("layer", jget(layer, "id").clone())
                .set("property", Json::str(prop))
                .set("removed", Json::Int(removed as i64));
            Ok(out)
        }
        "keyframe.list" => {
            let key = comp_key(project, args)?;
            let comp = project.comp(&key)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_ref(comp, &name)?;
            let mut out = Json::obj();
            out.set("layer", jget(layer, "id").clone())
                .set("keyframes", layer.get("keyframes").cloned().unwrap_or_else(Json::obj))
                .set("expressions", layer.get("expressions").cloned().unwrap_or_else(Json::obj));
            Ok(out)
        }
        "expression.set" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let prop = jstr(need(args, "property", "property")?, "");
            let expr = jstr(need(args, "expression", "expression")?, "");
            set_expression(layer, &prop, &expr)?;
            let mut out = Json::obj();
            out.set("layer", jget(layer, "id").clone())
                .set("property", Json::str(prop))
                .set("expression", Json::str(expr));
            Ok(out)
        }
        "expression.remove" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let prop = jstr(need(args, "property", "property")?, "");
            let removed = remove_expression(layer, &prop)?;
            let mut out = Json::obj();
            out.set("layer", jget(layer, "id").clone())
                .set("removed", Json::str(removed));
            Ok(out)
        }
        "effect.add" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let effect_type = jstr(need(args, "type", "effect type")?, "");
            let params = match args.get("params") {
                Some(p) if p.as_obj().is_some() => p.clone(),
                _ => {
                    let mut p = Json::obj();
                    if let Some(obj) = args.as_obj() {
                        if let Some(defaults) = effects::effect_def(&effect_type) {
                            for (k, _) in defaults.params {
                                if let Some(v) = obj.iter().find(|(n, _)| n == k).map(|(_, v)| v) {
                                    p.set(k, v.clone());
                                }
                            }
                        }
                    }
                    p
                }
            };
            let fx = build_effect(&effect_type, &params)?;
            let effects = layer
                .get_mut("effects")
                .and_then(Json::as_arr_mut)
                .ok_or_else(|| LogicError::invalid("layer has no effects"))?;
            effects.push(fx.clone());
            Ok(fx)
        }
        "effect.remove" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let which = args
                .get("index")
                .or_else(|| args.get("type"))
                .or_else(|| args.get("which"))
                .cloned()
                .unwrap_or(Json::Null);
            let effects = layer
                .get_mut("effects")
                .and_then(Json::as_arr_mut)
                .ok_or_else(|| LogicError::invalid("layer has no effects"))?;
            if effects.is_empty() {
                return Err(LogicError::invalid("layer has no effects"));
            }
            let idx = match &which {
                Json::Num(_) | Json::Int(_) => {
                    let n = which.as_f64().unwrap_or(1.0) as i64 - 1;
                    if n < 0 || n as usize >= effects.len() {
                        return Err(LogicError::not_found(format!("no such effect: {which:?}")));
                    }
                    n as usize
                }
                Json::Str(s) if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) => {
                    let n = s.parse::<i64>().unwrap_or(1) - 1;
                    if n < 0 || n as usize >= effects.len() {
                        return Err(LogicError::not_found(format!("no such effect: {s}")));
                    }
                    n as usize
                }
                Json::Str(s) => effects
                    .iter()
                    .position(|f| f.get("type").and_then(Json::as_str) == Some(s))
                    .ok_or_else(|| LogicError::not_found(format!("no such effect: {s}")))?,
                _ => 0,
            };
            let removed = effects.remove(idx);
            let types: Vec<Json> = effects
                .iter()
                .map(|f| f.get("type").cloned().unwrap_or(Json::Null))
                .collect();
            let mut out = Json::obj();
            out.set("removed", jget(&removed, "type").clone())
                .set("effects", Json::Arr(types));
            Ok(out)
        }
        "mask.add" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let existing = layer
                .get("masks")
                .and_then(Json::as_arr)
                .map(|a| a.len())
                .unwrap_or(0);
            let mask = normalize_mask(args, existing)?;
            layer
                .get_mut("masks")
                .and_then(Json::as_arr_mut)
                .ok_or_else(|| LogicError::invalid("layer has no masks"))?
                .push(mask.clone());
            Ok(mask)
        }
        "mask.remove" => {
            let comp = comp_mut(project, args)?;
            let name = jstr(need(args, "layer", "layer id/name")?, "");
            let layer = layer_mut(comp, &name)?;
            let which = args
                .get("index")
                .or_else(|| args.get("which"))
                .and_then(Json::as_f64)
                .unwrap_or(1.0) as i64;
            let masks = layer
                .get_mut("masks")
                .and_then(Json::as_arr_mut)
                .ok_or_else(|| LogicError::invalid("layer has no masks"))?;
            if masks.is_empty() {
                return Err(LogicError::invalid("layer has no masks"));
            }
            let idx = which - 1;
            if idx < 0 || idx as usize >= masks.len() {
                return Err(LogicError::not_found(format!("no mask {which}")));
            }
            let removed = masks.remove(idx as usize);
            let mut out = Json::obj();
            out.set("removed", removed);
            Ok(out)
        }
        "captions" => {
            let key = comp_key(project, args)?;
            let comp = project.comp(&key)?;
            let layer_name = args.get("layer").and_then(Json::as_str).filter(|s| !s.is_empty());
            let markers: Vec<Json> = if let Some(name) = layer_name {
                let layer = resolve_layer(comp, name)?;
                let list = layer
                    .get("markers")
                    .and_then(Json::as_arr)
                    .cloned()
                    .unwrap_or_default();
                if list.is_empty() {
                    return Err(LogicError::invalid(format!(
                        "layer \"{}\" has no markers",
                        layer
                            .get("name")
                            .and_then(Json::as_str)
                            .or_else(|| layer.get("id").and_then(Json::as_str))
                            .unwrap_or("")
                    )));
                }
                list
            } else {
                comp.get("markers")
                    .and_then(Json::as_arr)
                    .cloned()
                    .unwrap_or_default()
            };
            let default_duration = args
                .get("defaultDuration")
                .and_then(Json::as_f64)
                .unwrap_or(2.0);
            let cues = crate::captions::cues_from_markers(&markers, default_duration)?;
            let out_arg = args.get("out").and_then(Json::as_str).filter(|s| !s.is_empty());
            let format = match args.get("format").and_then(Json::as_str).filter(|s| !s.is_empty()) {
                Some(f) => f.to_lowercase(),
                None => crate::captions::format_from_path(out_arg.unwrap_or("")).to_string(),
            };
            let text = crate::captions::format_captions(&cues, &format)?;
            let out_path = match out_arg {
                Some(out) => {
                    let p = Path::new(out);
                    if p.is_absolute() {
                        p.to_path_buf()
                    } else {
                        project.dir.join(p)
                    }
                }
                None => {
                    let name = comp
                        .get("name")
                        .and_then(Json::as_str)
                        .or_else(|| comp.get("id").and_then(Json::as_str))
                        .unwrap_or("output");
                    let safe: String = name
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                                c
                            } else {
                                '-'
                            }
                        })
                        .collect();
                    let safe = safe.trim_matches('-');
                    let safe = if safe.is_empty() { "output" } else { safe };
                    project.dir.join(format!("{safe}.{format}"))
                }
            };
            crate::captions::write_captions(&cues, &out_path, &format)?;
            let cue_json: Vec<Json> = cues
                .iter()
                .map(|c| {
                    let mut o = Json::obj();
                    o.set("start", Json::num(c.start))
                        .set("end", Json::num(c.end))
                        .set("text", Json::str(&c.text));
                    o
                })
                .collect();
            let mut out = Json::obj();
            out.set(
                "out",
                Json::str(out_path.to_string_lossy().to_string()),
            )
            .set("format", Json::str(format))
            .set("cues", Json::Int(cues.len() as i64))
            .set("captions", Json::Arr(cue_json))
            .set("text", Json::str(text));
            Ok(out)
        }
        "render" | "still" | "preview" => Err(LogicError::new(
            "E_USAGE",
            "render operations are handled by the CLI renderer",
        )),
        "undo" => {
            let file = project.undo()?;
            let timeline: Vec<Json> = project
                .comps()
                .iter()
                .map(|c| {
                    let mut o = Json::obj();
                    o.set("comp", jget(c, "id").clone()).set(
                        "layers",
                        Json::Int(
                            c.get("layers").and_then(Json::as_arr).map(|a| a.len()).unwrap_or(0)
                                as i64,
                        ),
                    );
                    o
                })
                .collect();
            let mut out = Json::obj();
            out.set("undone", Json::str(file)).set("timeline", Json::Arr(timeline));
            Ok(out)
        }
        "cache.clear" => {
            let cache = project.cache_dir();
            let mut removed = Vec::new();
            for sub in ["frames", "stills", "tmp", "fontconfig"] {
                let dir = cache.join(sub);
                if dir.exists() {
                    let _ = fs::remove_dir_all(&dir);
                    removed.push(Json::str(sub));
                }
            }
            let mut out = Json::obj();
            out.set("removed", Json::Arr(removed))
                .set("cache", Json::str(cache.to_string_lossy().to_string()));
            Ok(out)
        }
        "validate" => {
            validate_project(&project.data)?;
            let layers: usize = project
                .comps()
                .iter()
                .map(|c| c.get("layers").and_then(Json::as_arr).map(|a| a.len()).unwrap_or(0))
                .sum();
            let mut out = Json::obj();
            out.set("ok", Json::Bool(true))
                .set("comps", Json::Int(project.comps().len() as i64))
                .set("layers", Json::Int(layers as i64));
            Ok(out)
        }
        "batch" => {
            let ops = args
                .get("ops")
                .and_then(Json::as_arr)
                .ok_or_else(|| LogicError::invalid("batch needs a non-empty ops array"))?;
            if ops.is_empty() {
                return Err(LogicError::invalid("batch needs a non-empty ops array"));
            }
            let mut results = Vec::new();
            for (i, entry) in ops.iter().enumerate() {
                let Some(name) = entry
                    .get("op")
                    .or_else(|| entry.get("cmd"))
                    .or_else(|| entry.get("command"))
                    .and_then(Json::as_str)
                else {
                    return Err(LogicError::invalid(format!(
                        "batch op #{} is missing \"op\"",
                        i + 1
                    )));
                };
                let op = op_name(name);
                if op == "batch" {
                    return Err(LogicError::invalid("nested batch is not allowed"));
                }
                if op == "project.create" {
                    return Err(LogicError::invalid(
                        "project.create is not allowed inside batch",
                    ));
                }
                let mut op_args = obj_arg(entry, "args");
                if let Some(obj) = entry.as_obj() {
                    for (k, v) in obj {
                        if !matches!(k.as_str(), "op" | "cmd" | "command" | "args") {
                            op_args.set(k, v.clone());
                        }
                    }
                }
                results.push(execute(project, name, &op_args)?);
            }
            let mut out = Json::obj();
            out.set("results", Json::Arr(results));
            Ok(out)
        }
        other => Err(LogicError::usage(format!(
            "unknown operation \"{other}\""
        ))),
    }
}

/* ---------------- layer spec normalisation ---------------- */

fn normalize_layer_spec(args: &Json) -> Json {
    let mut spec = args.clone();
    let aliases = [
        ("font_size", "fontSize"),
        ("max_width", "maxWidth"),
        ("line_height", "lineHeight"),
        ("letter_spacing", "letterSpacing"),
        ("stroke_width", "strokeWidth"),
        ("inner_radius", "innerRadius"),
        ("fade_in", "fadeIn"),
        ("fade_out", "fadeOut"),
    ];
    for (from, to) in aliases {
        if let Some(v) = spec.get(from).cloned() {
            if spec.get(to).is_none() {
                spec.set(to, v);
            }
        }
    }
    if let Some(v) = spec.get("at").cloned() {
        if spec.get("start").is_none() {
            spec.set("start", v);
        }
    }
    if let Some(v) = spec.get("from").cloned() {
        if spec.get("in").is_none() {
            spec.set("in", v);
        }
    }
    if let Some(v) = spec.get("color").cloned() {
        if spec.get("fill").is_none() {
            spec.set("fill", v);
        }
    }
    if let Some(v) = spec.get("kind").cloned() {
        if spec.get("shape").is_none() {
            spec.set("shape", v);
        }
    }
    if spec.get("type").and_then(Json::as_str) == Some("precomp") {
        if let Some(v) = spec.get("comp").cloned() {
            if spec.get("precomp").is_none() {
                spec.set("precomp", v);
            }
        }
    }
    if let Some(v) = spec.get("src") {
        if v.as_str().is_some() {
            spec.set("src", Json::str(jstr(v, "")));
        }
    }
    for key in [
        "fill",
        "stroke",
        "shadow",
        "trim",
        "repeat",
        "animators",
        "markers",
        "motionBlur",
        "camera",
        "particles",
    ] {
        if let Some(Json::Str(s)) = spec.get(key).cloned() {
            let t = s.trim();
            if t.starts_with('[') || t.starts_with('{') {
                if let Ok(parsed) = crate::json::parse(t) {
                    spec.set(key, parsed);
                }
            }
        }
    }
    if let Some(v) = spec.get("motion_blur").cloned() {
        if spec.get("motionBlur").is_none() {
            spec.set("motionBlur", v);
        }
    }
    if let Some(v) = spec.get("text_path").cloned() {
        if spec.get("textPath").is_none() {
            spec.set("textPath", v);
        }
    }
    if let Some(v) = spec.get("path_offset").cloned() {
        if spec.get("pathOffset").is_none() {
            spec.set("pathOffset", v);
        }
    }
    if let Some(v) = spec.get("posterize").cloned() {
        if spec.get("posterizeTime").is_none() {
            spec.set("posterizeTime", v);
        }
    }
    spec
}
