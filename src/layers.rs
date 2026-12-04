//! Layer creation, normalisation and timeline operations.

use std::path::{Path, PathBuf};

use crate::anim::{canonical_path, normalize_keyframes};
use crate::color::{norm_color, norm_fill, obj_get};
use crate::json::Json;
use crate::media::probe;
use crate::project::{
    resolve_comp, BLENDS, FITS, FONT_WEIGHTS, LAYER_TYPES, PARTICLE_SHAPES, SHAPE_KINDS,
    TEXT_ALIGNS, TEXT_BASELINES, TEXT_RANGE_UNITS,
};
use crate::util::{round_n, short_id, LogicError, Result};

fn obj(v: &Json) -> Option<&Vec<(String, Json)>> {
    v.as_obj()
}

/// Parse a strict `[x, y]` pair. Mirrors the JS `toVec2`: exactly two finite
/// numbers, from an array or a comma-separated string.
pub fn to_vec2(v: &Json, what: &str) -> Result<Vec<Json>> {
    let parts: Vec<Json> = match v {
        Json::Arr(a) => a.clone(),
        Json::Str(s) => s
            .split(',')
            .map(|p| {
                p.trim()
                    .parse::<f64>()
                    .map(Json::num)
                    .map_err(|_| LogicError::invalid(format!("{what} needs two numbers, e.g. \"960,540\"")))
            })
            .collect::<Result<Vec<_>>>()?,
        _ => {
            return Err(LogicError::invalid(format!(
                "{what} needs two numbers, e.g. \"960,540\""
            )))
        }
    };
    if parts.len() != 2 {
        return Err(LogicError::invalid(format!(
            "{what} needs two numbers, e.g. \"960,540\""
        )));
    }
    let mut out = Vec::with_capacity(2);
    for p in parts {
        let n = p
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| LogicError::invalid(format!("{what} needs two numbers, e.g. \"960,540\"")))?;
        out.push(Json::num(n));
    }
    Ok(out)
}

fn vec2_default(v: Option<&Json>, fallback: [f64; 2], what: &str) -> Result<Json> {
    match v {
        None | Some(Json::Null) => Ok(Json::Arr(vec![
            Json::num(fallback[0]),
            Json::num(fallback[1]),
        ])),
        Some(v) => Ok(Json::Arr(to_vec2(v, what)?)),
    }
}

pub fn normalize_marker(spec: &Json, index: usize) -> Result<Json> {
    let time = spec
        .get("time")
        .or_else(|| spec.get("t"))
        .and_then(Json::as_f64)
        .unwrap_or(0.0);
    if !time.is_finite() || time < 0.0 {
        return Err(LogicError::invalid(format!(
            "marker {}: time must be >= 0",
            index + 1
        )));
    }
    let duration = spec
        .get("duration")
        .and_then(Json::as_f64)
        .unwrap_or(0.0);
    if !duration.is_finite() || duration < 0.0 {
        return Err(LogicError::invalid(format!(
            "marker {}: duration must be >= 0",
            index + 1
        )));
    }
    let mut m = Json::obj();
    m.set("time", Json::num(round_n(time, 5))).set(
        "name",
        Json::str(
            spec.get("name")
                .or_else(|| spec.get("label"))
                .and_then(Json::as_str)
                .unwrap_or("Marker"),
        ),
    )
    .set("duration", Json::num(duration));
    if let Some(c) = spec.get("color").filter(|v| !v.is_null()) {
        m.set("color", Json::str(norm_color(Some(c), "#ffffff")?));
    }
    Ok(m)
}

pub fn normalize_markers(list: &[Json], where_: &str) -> Result<Vec<Json>> {
    let mut out = Vec::new();
    for (i, m) in list.iter().enumerate() {
        if m.get("time").and_then(Json::as_f64).is_none() {
            return Err(LogicError::invalid(format!("{where_}[{i}].time must be a number")));
        }
        out.push(normalize_marker(m, i)?);
    }
    out.sort_by(|a, b| {
        a.get("time")
            .and_then(Json::as_f64)
            .unwrap_or(0.0)
            .partial_cmp(&b.get("time").and_then(Json::as_f64).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(out)
}

pub fn normalize_text_stroke(stroke: Option<&Json>, width: Option<&Json>) -> Result<Json> {
    match stroke {
        None | Some(Json::Null) => return Ok(Json::Null),
        Some(Json::Bool(false)) => return Ok(Json::Null),
        Some(Json::Str(s)) if s.is_empty() || s == "none" => return Ok(Json::Null),
        _ => {}
    }
    let stroke = stroke.unwrap();
    let (color, w) = if let Some(o) = stroke.as_obj() {
        (
            norm_color(obj_get(o, "color"), "#ffffff")?,
            obj_get(o, "width").and_then(Json::as_f64).unwrap_or_else(|| {
                width.and_then(Json::as_f64).unwrap_or(2.0)
            }),
        )
    } else {
        (
            norm_color(Some(stroke), "#ffffff")?,
            width.and_then(Json::as_f64).unwrap_or(2.0),
        )
    };
    let mut s = Json::obj();
    s.set("color", Json::str(color)).set("width", Json::num(w));
    Ok(s)
}

pub fn normalize_text_shadow(shadow: Option<&Json>) -> Result<Json> {
    let defaults = |color: String, dx: f64, dy: f64, blur: f64, opacity: f64| {
        let mut s = Json::obj();
        s.set("color", Json::str(color))
            .set("dx", Json::num(dx))
            .set("dy", Json::num(dy))
            .set("blur", Json::num(blur))
            .set("opacity", Json::num(opacity));
        s
    };
    match shadow {
        None | Some(Json::Null) | Some(Json::Bool(false)) => Ok(Json::Null),
        Some(Json::Bool(true)) => Ok(defaults("#000000".into(), 3.0, 5.0, 4.0, 0.6)),
        Some(v) => {
            if let Some(o) = v.as_obj() {
                Ok(defaults(
                    norm_color(obj_get(o, "color"), "#000000")?,
                    obj_get(o, "dx").and_then(Json::as_f64).unwrap_or(3.0),
                    obj_get(o, "dy").and_then(Json::as_f64).unwrap_or(5.0),
                    obj_get(o, "blur").and_then(Json::as_f64).unwrap_or(4.0),
                    obj_get(o, "opacity").and_then(Json::as_f64).unwrap_or(0.6),
                ))
            } else {
                Ok(defaults("#000000".into(), 3.0, 5.0, 4.0, 0.6))
            }
        }
    }
}

pub fn normalize_text_animators(list: Option<&Json>) -> Result<Json> {
    let list = match list {
        None | Some(Json::Null) => return Ok(Json::Arr(vec![])),
        Some(Json::Arr(a)) => a,
        _ => return Err(LogicError::invalid("text.animators must be an array")),
    };
    let mut out = Vec::new();
    for (i, spec) in list.iter().enumerate() {
        let range = spec.get("range").unwrap_or(&Json::Null);
        let props = spec.get("properties");
        let get = |key: &str| -> Option<&Json> {
            props.and_then(|p| p.get(key)).or_else(|| spec.get(key))
        };
        let based_on = spec
            .get("basedOn")
            .and_then(Json::as_str)
            .or_else(|| spec.get("unit").and_then(Json::as_str))
            .unwrap_or("characters");
        if !TEXT_RANGE_UNITS.contains(&based_on) {
            return Err(LogicError::invalid(format!(
                "text.animators[{i}].basedOn must be one of {}",
                TEXT_RANGE_UNITS.join(", ")
            )));
        }
        let start = range.get("start").and_then(Json::as_f64).unwrap_or(0.0);
        let end = range.get("end").and_then(Json::as_f64).unwrap_or(100.0);
        let offset = range.get("offset").and_then(Json::as_f64).unwrap_or(0.0);
        let ease = range
            .get("ease")
            .or_else(|| spec.get("ease"))
            .cloned()
            .unwrap_or(Json::str("easeInOut"));
        crate::easing::easing_for(Some(&ease))?;
        let color = match get("color") {
            None | Some(Json::Null) => Json::Null,
            Some(c) => Json::str(norm_color(Some(c), "#ffffff")?),
        };
        let mut range_out = Json::obj();
        range_out
            .set("start", Json::num(start))
            .set("end", Json::num(end))
            .set("offset", Json::num(offset))
            .set("ease", ease);
        let mut props_out = Json::obj();
        props_out
            .set("position", vec2_default(get("position"), [0.0, 0.0], "position")?)
            .set("scale", vec2_default(get("scale"), [1.0, 1.0], "scale")?)
            .set("rotation", Json::num(get("rotation").and_then(Json::as_f64).unwrap_or(0.0)))
            .set("opacity", Json::num(get("opacity").and_then(Json::as_f64).unwrap_or(1.0)))
            .set("color", color)
            .set("tracking", Json::num(get("tracking").and_then(Json::as_f64).unwrap_or(0.0)))
            .set("blur", Json::num(get("blur").and_then(Json::as_f64).unwrap_or(0.0)));
        let mut a = Json::obj();
        a.set("basedOn", Json::str(based_on))
            .set("range", range_out)
            .set("properties", props_out);
        out.push(a);
    }
    Ok(Json::Arr(out))
}

pub fn normalize_trim(spec: Option<&Json>) -> Result<Json> {
    let field = |obj: &Json, key: &str, default: f64| -> Result<f64> {
        match obj.get(key) {
            None | Some(Json::Null) => Ok(default),
            Some(v) => v
                .as_f64()
                .filter(|n| n.is_finite())
                .ok_or_else(|| LogicError::invalid(format!("shape.trim.{key} must be a number"))),
        }
    };
    let (start, end, offset) = match spec {
        Some(Json::Num(n)) => (0.0, *n, 0.0),
        Some(Json::Int(i)) => (0.0, *i as f64, 0.0),
        Some(v) => (field(v, "start", 0.0)?, field(v, "end", 100.0)?, field(v, "offset", 0.0)?),
        None => (0.0, 100.0, 0.0),
    };
    let mut t = Json::obj();
    t.set("start", Json::num(start))
        .set("end", Json::num(end))
        .set("offset", Json::num(offset));
    Ok(t)
}

pub fn normalize_repeat(spec: Option<&Json>) -> Result<Json> {
    let count = match spec {
        Some(Json::Num(n)) => n.round(),
        Some(Json::Int(i)) => *i as f64,
        Some(v) => v.get("count").and_then(Json::as_f64).unwrap_or(3.0).round(),
        None => 3.0,
    };
    if !(1.0..=200.0).contains(&count) {
        return Err(LogicError::invalid("shape.repeat.count must be between 1 and 200"));
    }
    let rotation = match spec.and_then(|s| s.get("rotation")) {
        None | Some(Json::Null) => 0.0,
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| LogicError::invalid("shape.repeat.rotation must be a number"))?,
    };
    let opacity = match spec.and_then(|s| s.get("opacity")) {
        None | Some(Json::Null) => 1.0,
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| LogicError::invalid("shape.repeat.opacity must be 0..1"))?,
    };
    if !(0.0..=1.0).contains(&opacity) {
        return Err(LogicError::invalid("shape.repeat.opacity must be 0..1"));
    }
    let mut r = Json::obj();
    r.set("count", Json::num(count))
        .set(
            "offset",
            vec2_default(spec.and_then(|s| s.get("offset")), [0.0, 0.0], "shape.repeat.offset")?,
        )
        .set("rotation", Json::num(rotation))
        .set(
            "scale",
            vec2_default(spec.and_then(|s| s.get("scale")), [1.0, 1.0], "shape.repeat.scale")?,
        )
        .set("opacity", Json::num(opacity));
    Ok(r)
}

pub fn normalize_particles(spec: &Json) -> Result<Json> {
    let p = spec.get("particles").filter(|v| v.as_obj().is_some()).unwrap_or(spec);
    let colors = match p.get("colors").or_else(|| p.get("color")) {
        Some(Json::Arr(a)) => {
            let mut out = Vec::new();
            for c in a {
                out.push(Json::str(norm_color(Some(c), "#66ccff")?));
            }
            Json::Arr(out)
        }
        Some(c) => Json::Arr(vec![Json::str(norm_color(Some(c), "#66ccff")?)]),
        None => Json::Arr(vec![Json::str(norm_color(Some(&Json::str("#66ccff")), "#66ccff")?)]),
    };
    let shape = p.get("shape").and_then(Json::as_str).unwrap_or("circle");
    if !PARTICLE_SHAPES.contains(&shape) {
        return Err(LogicError::invalid(format!(
            "particles.shape must be one of {}",
            PARTICLE_SHAPES.join(", ")
        )));
    }
    let count = p.get("count").and_then(Json::as_f64).unwrap_or(120.0).round();
    if !(1.0..=1000.0).contains(&count) {
        return Err(LogicError::invalid("particles.count must be between 1 and 1000"));
    }
    let life = p.get("life").and_then(Json::as_f64).unwrap_or(2.0);
    if life <= 0.0 {
        return Err(LogicError::invalid("particles.life must be > 0"));
    }
    let size = p.get("size").and_then(Json::as_f64).unwrap_or(4.0);
    if size <= 0.0 {
        return Err(LogicError::invalid("particles.size must be > 0"));
    }
    let mut c = Json::obj();
    c.set("count", Json::num(count))
        .set("seed", Json::num(p.get("seed").and_then(Json::as_f64).unwrap_or(1.0)))
        .set("life", Json::num(life))
        .set("size", Json::num(size))
        .set("sizeVariance", Json::num(p.get("sizeVariance").and_then(Json::as_f64).unwrap_or(0.4)))
        .set("opacity", Json::num(p.get("opacity").and_then(Json::as_f64).unwrap_or(0.9)))
        .set("colors", colors)
        .set("velocity", vec2_default(p.get("velocity"), [0.0, -120.0], "particles.velocity")?)
        .set("spread", Json::num(p.get("spread").and_then(Json::as_f64).unwrap_or(30.0)))
        .set("gravity", vec2_default(p.get("gravity"), [0.0, 0.0], "particles.gravity")?)
        .set("emitter", vec2_default(p.get("emitter"), [0.0, 0.0], "particles.emitter")?)
        .set("jitter", Json::num(p.get("jitter").and_then(Json::as_f64).unwrap_or(4.0)))
        .set("shape", Json::str(shape))
        .set("rotation", Json::num(p.get("rotation").and_then(Json::as_f64).unwrap_or(0.0)));
    Ok(c)
}

fn audio_number(v: Option<&Json>, fallback: f64, what: &str, min: f64, max: f64) -> Result<f64> {
    let n = v.and_then(Json::as_f64).unwrap_or(fallback);
    if !n.is_finite() || n < min || n > max {
        return Err(LogicError::invalid(format!(
            "{what} must be a number between {min} and {max}"
        )));
    }
    Ok(n)
}

pub fn normalize_audio(spec: &Json) -> Result<Json> {
    let audio = spec.get("audio").filter(|v| v.as_obj().is_some()).unwrap_or(spec);
    let mut a = Json::obj();
    let enabled = audio.get("enabled").and_then(Json::as_bool).unwrap_or(true)
        && !audio.get("muted").and_then(Json::as_bool).unwrap_or(false);
    let volume = audio.get("volume").and_then(Json::as_f64).unwrap_or(1.0);
    if volume < 0.0 {
        return Err(LogicError::invalid("audio volume must be >= 0"));
    }
    let fade_in = audio.get("fadeIn").and_then(Json::as_f64).unwrap_or(0.0);
    let fade_out = audio.get("fadeOut").and_then(Json::as_f64).unwrap_or(0.0);
    if fade_in < 0.0 || fade_out < 0.0 {
        return Err(LogicError::invalid("audio fades must be >= 0"));
    }
    a.set("enabled", Json::Bool(enabled))
        .set("volume", Json::num(volume))
        .set("fadeIn", Json::num(fade_in))
        .set("fadeOut", Json::num(fade_out));
    if let Some(src) = audio.get("src").and_then(Json::as_str) {
        a.set("src", Json::str(src));
    }
    if let Some(eq) = audio.get("eq").filter(|v| v.as_obj().is_some()) {
        let mut out = Json::obj();
        for band in ["low", "mid", "high"] {
            if let Some(v) = eq.get(band) {
                out.set(band, Json::num(audio_number(Some(v), 0.0, &format!("audio.eq.{band}"), -24.0, 24.0)?));
            }
        }
        a.set("eq", out);
    }
    if let Some(c) = audio.get("compressor").filter(|v| v.as_obj().is_some()) {
        let mut out = Json::obj();
        out.set("threshold", Json::num(audio_number(c.get("threshold"), -18.0, "audio.compressor.threshold", -60.0, 0.0)?))
            .set("ratio", Json::num(audio_number(c.get("ratio"), 3.0, "audio.compressor.ratio", 1.0, 20.0)?))
            .set("attack", Json::num(audio_number(c.get("attack"), 0.01, "audio.compressor.attack", 0.0, 1.0)?))
            .set("release", Json::num(audio_number(c.get("release"), 0.12, "audio.compressor.release", 0.0, 2.0)?))
            .set("knee", Json::num(audio_number(c.get("knee"), 3.0, "audio.compressor.knee", 0.0, 8.0)?))
            .set("makeup", Json::num(audio_number(c.get("makeup"), 0.0, "audio.compressor.makeup", 0.0, 30.0)?));
        a.set("compressor", out);
    }
    if let Some(l) = audio.get("limiter").filter(|v| v.as_obj().is_some()) {
        let mut out = Json::obj();
        out.set("limit", Json::num(audio_number(l.get("limit"), 0.95, "audio.limiter.limit", 0.05, 1.0)?))
            .set("attack", Json::num(audio_number(l.get("attack"), 0.005, "audio.limiter.attack", 0.0, 1.0)?))
            .set("release", Json::num(audio_number(l.get("release"), 0.05, "audio.limiter.release", 0.0, 5.0)?));
        a.set("limiter", out);
    }
    if let Some(d) = audio.get("duck").filter(|v| v.as_obj().is_some()) {
        let src = d.get("source").and_then(Json::as_str).unwrap_or("");
        if src.trim().is_empty() {
            return Err(LogicError::invalid("audio.duck.source must name a speech layer (id or name)"));
        }
        let mut out = Json::obj();
        out.set("source", Json::str(src))
            .set("threshold", Json::num(audio_number(d.get("threshold"), -30.0, "audio.duck.threshold", -60.0, 0.0)?))
            .set("ratio", Json::num(audio_number(d.get("ratio"), 8.0, "audio.duck.ratio", 1.0, 20.0)?))
            .set("attack", Json::num(audio_number(d.get("attack"), 0.02, "audio.duck.attack", 0.0, 1.0)?))
            .set("release", Json::num(audio_number(d.get("release"), 0.15, "audio.duck.release", 0.0, 2.0)?));
        a.set("duck", out);
    }
    Ok(a)
}

fn spec_value<'a>(spec: &'a Json, key: &str, fallback: &'a Json) -> &'a Json {
    spec.get(key).unwrap_or(fallback)
}

fn relativize(dir: &Path, path: &Path) -> String {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    };
    match abs.strip_prefix(dir) {
        Ok(rel) => rel.to_string_lossy().to_string(),
        Err(_) => abs.to_string_lossy().to_string(),
    }
}

pub fn make_layer(dir: &Path, root: &Json, comp: &Json, spec: &Json) -> Result<Json> {
    let ty = spec
        .get("type")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_lowercase();
    if !LAYER_TYPES.contains(&ty.as_str()) {
        return Err(LogicError::invalid(format!(
            "unknown layer type \"{ty}\". Known: {}",
            LAYER_TYPES.join(", ")
        )));
    }
    let comp_duration = comp.get("duration").and_then(Json::as_f64).unwrap_or(10.0);
    let comp_width = comp.get("width").and_then(Json::as_f64).unwrap_or(1920.0);
    let comp_height = comp.get("height").and_then(Json::as_f64).unwrap_or(1080.0);
    let start = spec
        .get("start")
        .or_else(|| spec.get("at"))
        .and_then(Json::as_f64)
        .unwrap_or(0.0);
    let in_point = spec
        .get("in")
        .or_else(|| spec.get("from"))
        .and_then(Json::as_f64)
        .unwrap_or(0.0);
    if in_point < 0.0 {
        return Err(LogicError::invalid("layer in-point must be >= 0"));
    }
    let speed = spec.get("speed").and_then(Json::as_f64).unwrap_or(1.0);
    if speed <= 0.0 {
        return Err(LogicError::invalid("layer speed must be greater than 0"));
    }
    let blend = spec.get("blend").and_then(Json::as_str).unwrap_or("normal");
    if !BLENDS.contains(&blend) {
        return Err(LogicError::invalid(format!(
            "unknown blend mode \"{blend}\". Known: {}",
            BLENDS.join(", ")
        )));
    }

    let mut position = vec![Json::num(comp_width / 2.0), Json::num(comp_height / 2.0)];
    if let Some(p) = spec.get("position") {
        position = to_vec2(p, "position")?;
    }
    let mut anchor = vec![Json::num(0.0), Json::num(0.0)];
    let mut scale = vec![Json::num(1.0), Json::num(1.0)];
    if let Some(s) = spec.get("scale") {
        scale = to_vec2(s, "scale")?;
    }
    let rotation = spec.get("rotation").and_then(Json::as_f64).unwrap_or(0.0);
    let opacity = spec.get("opacity").and_then(Json::as_f64).unwrap_or(1.0);
    let z = spec
        .get("z")
        .and_then(Json::as_f64)
        .unwrap_or(if ty == "camera" { 1000.0 } else { 0.0 });

    let mut transform = Json::obj();
    transform
        .set("anchor", Json::Arr(anchor.clone()))
        .set("position", Json::Arr(position))
        .set("scale", Json::Arr(scale))
        .set("rotation", Json::num(rotation))
        .set("opacity", Json::num(opacity))
        .set("z", Json::num(z));
    if let Some(t) = spec.get("transform").and_then(Json::as_obj) {
        for (k, v) in t {
            transform.set(k, v.clone());
        }
    }

    let mut layer = Json::obj();
    layer
        .set(
            "id",
            Json::str(spec.get("id").and_then(Json::as_str).unwrap_or(&format!("l_{}", short_id()))),
        )
        .set("name", Json::str(spec.get("name").and_then(Json::as_str).unwrap_or("")))
        .set("type", Json::str(&ty))
        .set("start", Json::num(round_n(start, 4)))
        .set("duration", Json::num(round_n((comp_duration - start).max(0.01), 4)))
        .set("in", Json::num(round_n(in_point, 4)))
        .set("speed", Json::num(round_n(speed, 4)))
        .set("enabled", Json::Bool(spec.get("enabled").and_then(Json::as_bool).unwrap_or(true)))
        .set("blend", Json::str(blend))
        .set("parent", spec.get("parent").cloned().unwrap_or(Json::Null))
        .set("transform", transform)
        .set("keyframes", Json::obj())
        .set("expressions", Json::obj())
        .set("effects", Json::Arr(vec![]))
        .set("masks", Json::Arr(vec![]))
        .set("matte", Json::Null);

    if spec.get("guide").and_then(Json::as_bool).unwrap_or(false) {
        layer.set("guide", Json::Bool(true));
    }
    if spec.get("solo").and_then(Json::as_bool).unwrap_or(false) {
        layer.set("solo", Json::Bool(true));
    }
    if let Some(markers) = spec.get("markers").and_then(Json::as_arr) {
        layer.set("markers", Json::Arr(normalize_markers(markers, "layer.markers")?));
    }
    if let Some(p) = spec.get("posterizeTime").and_then(Json::as_f64) {
        if p <= 0.0 {
            return Err(LogicError::invalid("posterizeTime must be > 0"));
        }
        layer.set("posterizeTime", Json::num(p));
    }
    if let Some(mb) = spec
        .get("motionBlur")
        .filter(|v| !v.is_null() && v.as_bool() != Some(false))
    {
        layer.set("motionBlur", crate::ops::normalize_motion_blur(mb)?);
    }

    let mut source_duration = 0.0;
    match ty.as_str() {
        "text" => {
            let tx = spec.get("text").filter(|v| v.as_obj().is_some()).unwrap_or(spec);
            let value = match spec.get("text") {
                Some(Json::Str(s)) => s.clone(),
                _ => tx.get("value").and_then(Json::as_str).unwrap_or("Text").to_string(),
            };
            let size = tx
                .get("size")
                .or_else(|| tx.get("fontSize"))
                .and_then(Json::as_f64)
                .unwrap_or(72.0);
            if size <= 0.0 {
                return Err(LogicError::invalid("text size must be > 0"));
            }
            let align = tx.get("align").and_then(Json::as_str).unwrap_or("center");
            if !TEXT_ALIGNS.contains(&align) {
                return Err(LogicError::invalid(format!("align must be one of {}", TEXT_ALIGNS.join(", "))));
            }
            let baseline = tx.get("baseline").and_then(Json::as_str).unwrap_or("middle");
            if !TEXT_BASELINES.contains(&baseline) {
                return Err(LogicError::invalid(format!("baseline must be one of {}", TEXT_BASELINES.join(", "))));
            }
            let weight = tx.get("weight").and_then(Json::as_str).unwrap_or("normal");
            if !FONT_WEIGHTS.contains(&weight) {
                return Err(LogicError::invalid(format!("weight must be one of {}", FONT_WEIGHTS.join(", "))));
            }
            let mut text = Json::obj();
            text.set("value", Json::str(value.clone()))
                .set("font", Json::str(tx.get("font").and_then(Json::as_str).unwrap_or("Droid Sans")))
                .set("size", Json::num(size))
                .set("weight", Json::str(weight))
                .set("style", Json::str(tx.get("style").and_then(Json::as_str).unwrap_or("normal")))
                .set("color", Json::str(norm_color(tx.get("color"), "#ffffff")?))
                .set("align", Json::str(align))
                .set("baseline", Json::str(baseline))
                .set("lineHeight", Json::num(tx.get("lineHeight").and_then(Json::as_f64).unwrap_or(1.2)))
                .set(
                    "letterSpacing",
                    Json::num(
                        tx.get("letterSpacing")
                            .or_else(|| tx.get("tracking"))
                            .and_then(Json::as_f64)
                            .unwrap_or(0.0),
                    ),
                )
                .set(
                    "maxWidth",
                    match tx.get("maxWidth") {
                        None | Some(Json::Null) => Json::Null,
                        Some(v) => Json::num(v.as_f64().unwrap_or(0.0)),
                    },
                )
                .set("stroke", normalize_text_stroke(tx.get("stroke"), tx.get("strokeWidth"))?)
                .set("shadow", normalize_text_shadow(tx.get("shadow"))?)
                .set(
                    "path",
                    tx.get("textPath")
                        .or_else(|| tx.get("textPathData"))
                        .or_else(|| tx.get("path"))
                        .cloned()
                        .unwrap_or(Json::Null),
                )
                .set("pathOffset", Json::num(tx.get("pathOffset").and_then(Json::as_f64).unwrap_or(0.0)))
                .set("animators", normalize_text_animators(tx.get("animators"))?);
            if !text.get("path").map(|p| p.is_null()).unwrap_or(true)
                && text
                    .get("animators")
                    .and_then(Json::as_arr)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false)
            {
                return Err(LogicError::invalid(
                    "text animators cannot be combined with text.path",
                ));
            }
            let name = layer.get("name").and_then(Json::as_str).unwrap_or("");
            if name.is_empty() {
                layer.set("name", Json::str(value.chars().take(32).collect::<String>()));
            }
            layer.set("text", text);
        }
        "solid" => {
            let sd = spec.get("solid").filter(|v| v.as_obj().is_some()).unwrap_or(spec);
            let mut solid = Json::obj();
            solid
                .set("width", Json::num(sd.get("width").and_then(Json::as_f64).unwrap_or(comp_width)))
                .set("height", Json::num(sd.get("height").and_then(Json::as_f64).unwrap_or(comp_height)))
                .set(
                    "color",
                    Json::str(norm_color(
                        sd.get("color").or_else(|| sd.get("fill")),
                        "#ffffff",
                    )?),
                )
                .set("radius", Json::num(sd.get("radius").and_then(Json::as_f64).unwrap_or(0.0)));
            layer.set("solid", solid);
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str("Solid"));
            }
        }
        "shape" => {
            let sh = spec.get("shape").filter(|v| v.as_obj().is_some()).unwrap_or(spec);
            let kind = match spec.get("shape") {
                Some(Json::Str(s)) => s.clone(),
                _ => sh
                    .get("kind")
                    .and_then(Json::as_str)
                    .or_else(|| sh.get("shape").and_then(Json::as_str))
                    .unwrap_or("rect")
                    .to_string(),
            };
            if !SHAPE_KINDS.contains(&kind.as_str()) {
                return Err(LogicError::invalid(format!(
                    "unknown shape \"{kind}\". Known: {}",
                    SHAPE_KINDS.join(", ")
                )));
            }
            let width = sh.get("width").and_then(Json::as_f64).unwrap_or(400.0);
            let height = sh.get("height").and_then(Json::as_f64).unwrap_or(400.0);
            if width <= 0.0 || height <= 0.0 {
                return Err(LogicError::invalid("shape width and height must be > 0"));
            }
            let path = sh.get("path").cloned().unwrap_or(Json::Null);
            if kind == "path" && matches!(path, Json::Null) {
                return Err(LogicError::invalid("shape kind \"path\" needs a path"));
            }
            let offset = match sh.get("offset") {
                Some(Json::Arr(a)) => Json::Arr(a.clone()),
                Some(Json::Str(s)) => Json::Arr(s.split(',').filter_map(|x| x.trim().parse().ok().map(Json::num)).collect()),
                _ => Json::Arr(vec![Json::num(0.0), Json::num(0.0)]),
            };
            let mut shape = Json::obj();
            shape
                .set("kind", Json::str(kind.clone()))
                .set("width", Json::num(width))
                .set("height", Json::num(height))
                .set("radius", Json::num(sh.get("radius").and_then(Json::as_f64).unwrap_or(0.0)))
                .set("sides", Json::num(sh.get("sides").and_then(Json::as_f64).unwrap_or(6.0)))
                .set(
                    "innerRadius",
                    Json::num(
                        sh.get("innerRadius")
                            .or_else(|| sh.get("inner"))
                            .and_then(Json::as_f64)
                            .unwrap_or(0.5),
                    ),
                )
                .set("points", sh.get("points").cloned().unwrap_or(Json::Null))
                .set("path", path)
                .set(
                    "fill",
                    norm_fill(sh.get("fill").or_else(|| sh.get("color")), "#ff3366")?,
                )
                .set("stroke", match sh.get("stroke") {
                    None | Some(Json::Null) => Json::Null,
                    Some(c) => Json::str(norm_color(Some(c), "#ffffff")?),
                })
                .set("strokeWidth", Json::num(sh.get("strokeWidth").and_then(Json::as_f64).unwrap_or(0.0)))
                .set("dash", sh.get("dash").cloned().unwrap_or(Json::Null))
                .set("linecap", Json::str(sh.get("linecap").and_then(Json::as_str).unwrap_or("round")))
                .set("offset", offset)
                .set("trim", match sh.get("trim") {
                    None | Some(Json::Null) => Json::Null,
                    Some(v) => normalize_trim(Some(v))?,
                })
                .set("repeat", match sh.get("repeat") {
                    None | Some(Json::Null) => Json::Null,
                    Some(v) => normalize_repeat(Some(v))?,
                });
            layer.set("shape", shape);
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                let label = if kind == "rect" { "Rectangle".to_string() } else { format!("{}{}", kind[..1].to_uppercase(), &kind[1..]) };
                layer.set("name", Json::str(label));
            }
        }
        "image" | "video" => {
            let src = spec
                .get("src")
                .and_then(Json::as_str)
                .ok_or_else(|| LogicError::invalid(format!("{ty} layer needs a source file: --src <file>")))?;
            let abs = if Path::new(src).is_absolute() { PathBuf::from(src) } else { dir.join(src) };
            let info = probe(&abs)?;
            if !info.has_video || info.width <= 0.0 {
                return Err(LogicError::invalid(format!("not a readable media file: {src}")));
            }
            source_duration = info.duration;
            let fit = spec.get("fit").and_then(Json::as_str).unwrap_or("contain");
            if !FITS.contains(&fit) {
                return Err(LogicError::invalid(format!("fit must be one of {}", FITS.join(", "))));
            }
            let mut media = Json::obj();
            media
                .set("src", Json::str(relativize(dir, &abs)))
                .set("width", Json::num(spec.get("width").and_then(Json::as_f64).unwrap_or(info.width)))
                .set("height", Json::num(spec.get("height").and_then(Json::as_f64).unwrap_or(info.height)))
                .set("fit", Json::str(fit))
                .set("sourceDuration", Json::num(info.duration))
                .set("sourceWidth", Json::num(info.width))
                .set("sourceHeight", Json::num(info.height))
                .set("hasAudio", Json::Bool(info.has_audio));
            layer.set("media", media.clone());
            if info.has_audio {
                layer.set("audio", normalize_audio(spec)?);
            }
            let anchor = Json::Arr(vec![
                Json::num(media.get("width").and_then(Json::as_f64).unwrap_or(0.0) / 2.0),
                Json::num(media.get("height").and_then(Json::as_f64).unwrap_or(0.0) / 2.0),
            ]);
            layer.get_mut("transform").unwrap().set("anchor", anchor);
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str(abs.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
        "precomp" => {
            let comp_ref = spec
                .get("precomp")
                .or_else(|| spec.get("comp"))
                .and_then(Json::as_str)
                .ok_or_else(|| LogicError::invalid("precomp layer needs --precomp <comp id>"))?;
            let sub = resolve_comp(root, comp_ref)?;
            let sub_id = sub.get("id").and_then(Json::as_str).unwrap_or("");
            if sub_id == comp.get("id").and_then(Json::as_str).unwrap_or("") {
                return Err(LogicError::invalid("a composition cannot contain itself"));
            }
            source_duration = sub.get("duration").and_then(Json::as_f64).unwrap_or(0.0);
            let mut pc = Json::obj();
            pc.set("comp", Json::str(sub_id));
            layer.set("precomp", pc);
            let w = sub.get("width").and_then(Json::as_f64).unwrap_or(0.0);
            let h = sub.get("height").and_then(Json::as_f64).unwrap_or(0.0);
            layer.get_mut("transform").unwrap().set(
                "anchor",
                Json::Arr(vec![Json::num(w / 2.0), Json::num(h / 2.0)]),
            );
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str(sub.get("name").and_then(Json::as_str).unwrap_or("Precomp")));
            }
        }
        "null" => {
            layer.get_mut("transform").unwrap().set("anchor", Json::Arr(vec![Json::num(0.0), Json::num(0.0)]));
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str("Null"));
            }
        }
        "adjustment" => {
            layer.get_mut("transform").unwrap().set("anchor", Json::Arr(vec![Json::num(0.0), Json::num(0.0)]));
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str("Adjustment"));
            }
        }
        "camera" => {
            let cam = spec.get("camera").filter(|v| v.as_obj().is_some()).unwrap_or(spec);
            let zoom = cam.get("zoom").and_then(Json::as_f64).unwrap_or(1000.0);
            let focus = cam.get("focus").and_then(Json::as_f64).unwrap_or(1000.0);
            let aperture = cam.get("aperture").and_then(Json::as_f64).unwrap_or(0.0);
            if zoom <= 0.0 || focus <= 0.0 || aperture < 0.0 {
                return Err(LogicError::invalid("camera zoom/focus must be > 0 and aperture >= 0"));
            }
            let mut c = Json::obj();
            c.set("zoom", Json::num(zoom))
                .set("focus", Json::num(focus))
                .set("aperture", Json::num(aperture));
            layer.set("camera", c);
            layer.get_mut("transform").unwrap().set("anchor", Json::Arr(vec![Json::num(0.0), Json::num(0.0)]));
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str("Camera"));
            }
        }
        "particles" => {
            layer.set("particles", normalize_particles(spec)?);
            layer.get_mut("transform").unwrap().set("anchor", Json::Arr(vec![Json::num(0.0), Json::num(0.0)]));
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str("Particles"));
            }
        }
        "audio" => {
            let src = spec
                .get("src")
                .and_then(Json::as_str)
                .ok_or_else(|| LogicError::invalid("audio layer needs a source file: --src <file>"))?;
            let abs = if Path::new(src).is_absolute() { PathBuf::from(src) } else { dir.join(src) };
            let info = probe(&abs)?;
            if !info.has_audio {
                return Err(LogicError::invalid(format!("no audio stream in {src}")));
            }
            source_duration = info.duration;
            let mut audio = normalize_audio(spec)?;
            audio.set("src", Json::str(relativize(dir, &abs)));
            layer.set("audio", audio);
            if layer.get("name").and_then(Json::as_str).unwrap_or("").is_empty() {
                layer.set("name", Json::str(abs.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
        _ => {}
    }

    // Duration rules.
    let duration = if let Some(d) = spec.get("duration").and_then(Json::as_f64) {
        d
    } else if ty == "precomp" {
        if source_duration > 0.0 { source_duration } else { comp_duration }
    } else if ty == "video" || ty == "audio" {
        let remaining = ((source_duration - in_point) / speed).max(0.0);
        if remaining <= 0.0 {
            return Err(LogicError::invalid(format!(
                "in-point {in_point}s is at or past the end of the source ({source_duration}s)"
            )));
        }
        remaining
    } else {
        let remaining = comp_duration - start;
        if remaining > 0.0 { remaining } else { comp_duration }
    };
    if duration <= 0.0 {
        return Err(LogicError::invalid("layer duration must be > 0"));
    }
    layer.set("duration", Json::num(round_n(duration, 4)));

    if (ty == "video" || ty == "audio") && source_duration > 0.0 {
        let consumed = duration * speed;
        if in_point + consumed > source_duration + 0.06 {
            return Err(LogicError::invalid(format!(
                "{ty} runs past the end of the source: need {:.3}s from {}s, source is {:.3}s",
                round_n(consumed, 3),
                in_point,
                round_n(source_duration, 3)
            )));
        }
    }

    // Explicit transform shorthands override the defaults.
    let tr = layer.get_mut("transform").unwrap();
    if let Some(v) = spec.get("position") {
        tr.set("position", Json::Arr(to_vec2(v, "position")?));
    }
    if let Some(v) = spec.get("anchor") {
        tr.set("anchor", Json::Arr(to_vec2(v, "anchor")?));
    }
    if let Some(v) = spec.get("scale") {
        tr.set("scale", Json::Arr(to_vec2(v, "scale")?));
    }
    if let Some(v) = spec.get("rotation").and_then(Json::as_f64) {
        tr.set("rotation", Json::num(v));
    }
    if let Some(v) = spec.get("opacity").and_then(Json::as_f64) {
        tr.set("opacity", Json::num(v));
    }

    if let Some(effects) = spec.get("effects").and_then(Json::as_arr) {
        // Effects are normalised by `effects.rs`; keep the raw spec for now.
        layer.set("effects", Json::Arr(effects.clone()));
    }
    if let Some(masks) = spec.get("masks").and_then(Json::as_arr) {
        layer.set("masks", Json::Arr(masks.clone()));
    }
    if let Some(matte) = spec.get("matte").filter(|v| v.as_obj().is_some()) {
        let source = matte
            .get("source")
            .or_else(|| matte.get("from"))
            .and_then(Json::as_str)
            .unwrap_or("");
        let mut m = Json::obj();
        m.set("source", Json::str(source))
            .set("mode", Json::str(matte.get("mode").and_then(Json::as_str).unwrap_or("alpha")));
        layer.set("matte", m);
    }

    if let Some(kfs) = spec.get("keyframes").and_then(Json::as_obj) {
        for (prop, list) in kfs {
            let p = canonical_path(prop);
            if !is_animatable(&layer, &p) {
                return Err(LogicError::invalid(format!(
                    "\"{prop}\" is not an animatable property on a {ty} layer"
                )));
            }
            let list = normalize_keyframes(
                list.as_arr().ok_or_else(|| LogicError::invalid(format!("keyframes.{p} must be an array")))?,
                &format!("keyframes.{p}"),
            )?;
            layer
                .get_mut("keyframes")
                .unwrap()
                .set(&p, Json::Arr(list));
        }
    }
    if let Some(exprs) = spec.get("expressions").and_then(Json::as_obj) {
        for (prop, expr) in exprs {
            let p = canonical_path(prop);
            if !is_animatable(&layer, &p) {
                return Err(LogicError::invalid(format!(
                    "\"{prop}\" is not an animatable property on a {ty} layer"
                )));
            }
            let text = expr
                .as_str()
                .ok_or_else(|| LogicError::invalid(format!("expression {prop} must be a string")))?;
            crate::expr::check(text)?;
            layer
                .get_mut("expressions")
                .unwrap()
                .set(&p, Json::str(text));
        }
    }
    Ok(layer)
}

pub fn is_animatable(layer: &Json, path: &str) -> bool {
    crate::anim::animatable_paths(layer)
        .iter()
        .any(|p| p == path)
}

pub fn add_layer(comp: &mut Json, mut layer: Json, index: Option<usize>) -> Result<Json> {
    let layers = comp
        .get_mut("layers")
        .and_then(Json::as_arr_mut)
        .ok_or_else(|| LogicError::invalid("composition has no layers"))?;
    let at = index.unwrap_or(layers.len());
    if at > layers.len() {
        return Err(LogicError::invalid(format!(
            "layer index must be between 0 and {}",
            layers.len()
        )));
    }
    let id = layer.get("id").and_then(Json::as_str).unwrap_or("").to_string();
    if layers.iter().any(|l| l.get("id").and_then(Json::as_str) == Some(&id)) {
        layer.set("id", Json::str(unique_layer_id(layers)));
    }
    layers.insert(at, layer.clone());
    Ok(layer)
}

fn unique_layer_id(layers: &[Json]) -> String {
    loop {
        let id = format!("l_{}", short_id());
        if !layers.iter().any(|l| l.get("id").and_then(Json::as_str) == Some(&id)) {
            return id;
        }
    }
}

pub fn remove_layer(comp: &mut Json, id: &str) -> Result<Json> {
    let layers = comp
        .get_mut("layers")
        .and_then(Json::as_arr_mut)
        .ok_or_else(|| LogicError::invalid("composition has no layers"))?;
    let idx = layers
        .iter()
        .position(|l| l.get("id").and_then(Json::as_str) == Some(id))
        .ok_or_else(|| LogicError::not_found(format!("layer not found: {id}")))?;
    let removed = layers.remove(idx);
    for l in layers.iter_mut() {
        if l.get("parent").and_then(Json::as_str) == Some(id) {
            l.set("parent", Json::Null);
        }
        let drop_matte = l
            .get("matte")
            .and_then(|m| m.get("source"))
            .and_then(Json::as_str)
            == Some(id);
        if drop_matte {
            l.set("matte", Json::Null);
        }
    }
    Ok(removed)
}

pub fn move_layer(comp: &mut Json, from: usize, to: usize) -> Result<()> {
    let layers = comp
        .get_mut("layers")
        .and_then(Json::as_arr_mut)
        .ok_or_else(|| LogicError::invalid("composition has no layers"))?;
    let n = layers.len();
    if from >= n || to >= n {
        return Err(LogicError::invalid(format!("layer indexes must be between 1 and {n}")));
    }
    let l = layers.remove(from);
    layers.insert(to, l);
    Ok(())
}

pub fn duplicate_layer(comp: &mut Json, id: &str) -> Result<Json> {
    let layers = comp
        .get_mut("layers")
        .and_then(Json::as_arr_mut)
        .ok_or_else(|| LogicError::invalid("composition has no layers"))?;
    let idx = layers
        .iter()
        .position(|l| l.get("id").and_then(Json::as_str) == Some(id))
        .ok_or_else(|| LogicError::not_found(format!("layer not found: {id}")))?;
    let mut copy = layers[idx].clone();
    copy.set("id", Json::str(unique_layer_id(layers)));
    let name = layers[idx].get("name").and_then(Json::as_str).unwrap_or("");
    copy.set("name", Json::str(format!("{name} copy")));
    copy.set("parent", Json::Null);
    copy.set("matte", Json::Null);
    layers.insert(idx + 1, copy.clone());
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comp() -> Json {
        let mut c = Json::obj();
        c.set("id", Json::str("main"))
            .set("name", Json::str("Main"))
            .set("width", Json::num(1920.0))
            .set("height", Json::num(1080.0))
            .set("fps", Json::num(30.0))
            .set("duration", Json::num(6.0))
            .set("layers", Json::Arr(vec![]));
        c
    }

    #[test]
    fn solid_and_shape() {
        let root = Json::obj();
        let c = comp();
        let mut spec = Json::obj();
        spec.set("type", Json::str("solid"))
            .set("width", Json::num(640.0))
            .set("height", Json::num(360.0))
            .set("color", Json::str("#112233"));
        let layer = make_layer(Path::new("."), &root, &c, &spec).unwrap();
        assert_eq!(layer.get("type").and_then(Json::as_str), Some("solid"));
        assert_eq!(
            layer
                .get("solid")
                .and_then(|s| s.get("color"))
                .and_then(Json::as_str),
            Some("#112233")
        );

        let mut spec = Json::obj();
        spec.set("type", Json::str("shape"))
            .set("shape", Json::str("star"))
            .set("width", Json::num(100.0))
            .set("height", Json::num(100.0));
        let layer = make_layer(Path::new("."), &root, &c, &spec).unwrap();
        assert_eq!(
            layer.get("shape").and_then(|s| s.get("kind")).and_then(Json::as_str),
            Some("star")
        );
    }

    #[test]
    fn keyframes_and_expressions() {
        let root = Json::obj();
        let c = comp();
        let mut spec = Json::obj();
        spec.set("type", Json::str("solid"));
        let mut kf = Json::obj();
        let mut k1 = Json::obj();
        k1.set("t", Json::num(0.0)).set("v", Json::num(0.0));
        let mut k2 = Json::obj();
        k2.set("t", Json::num(1.0)).set("v", Json::num(1.0));
        kf.set("opacity", Json::Arr(vec![k1, k2]));
        spec.set("keyframes", kf);
        let layer = make_layer(Path::new("."), &root, &c, &spec).unwrap();
        assert!(layer.get("keyframes").unwrap().get("transform.opacity").is_some());
    }
}
