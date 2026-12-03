//! Keyframes, expressions and animatable property paths.

use std::collections::HashMap;

use crate::easing::easing_for;
use crate::expr::{evaluate, round_value, Scope, Val};
use crate::json::Json;
use crate::path::get_path;
use crate::util::{clamp, round, LogicError, Result};

fn numeric(v: &Json) -> bool {
    match v {
        Json::Num(n) => n.is_finite(),
        Json::Int(_) => true,
        Json::Arr(a) => !a.is_empty() && a.iter().all(numeric),
        _ => false,
    }
}

/// Validate, normalise and sort keyframes (does not mutate the input).
pub fn normalize_keyframes(list: &[Json], where_: &str) -> Result<Vec<Json>> {
    if list.is_empty() {
        return Err(LogicError::invalid(format!(
            "{where_}: expected a non-empty array"
        )));
    }
    let mut out = Vec::new();
    for (i, k) in list.iter().enumerate() {
        let t = k
            .get("t")
            .and_then(Json::as_f64)
            .ok_or_else(|| LogicError::invalid(format!("{where_}[{i}]: t must be a number")))?;
        let v = k
            .get("v")
            .ok_or_else(|| LogicError::invalid(format!("{where_}[{i}]: v is required")))?;
        if !numeric(v) {
            return Err(LogicError::invalid(format!(
                "{where_}[{i}]: v must be a number or an array of numbers"
            )));
        }
        let mut kf = Json::obj();
        kf.set("t", Json::num(t)).set("v", v.clone());
        if let Some(ease) = k.get("ease") {
            easing_for(Some(ease))?;
            kf.set("ease", ease.clone());
        }
        out.push(kf);
    }
    out.sort_by(|a, b| {
        a.get("t")
            .and_then(Json::as_f64)
            .unwrap_or(0.0)
            .partial_cmp(&b.get("t").and_then(Json::as_f64).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for i in 1..out.len() {
        let a = out[i].get("t").and_then(Json::as_f64).unwrap_or(0.0);
        let b = out[i - 1].get("t").and_then(Json::as_f64).unwrap_or(0.0);
        if (a - b).abs() < 1e-9 {
            return Err(LogicError::invalid(format!(
                "{where_}: duplicate keyframe at t={a}"
            )));
        }
    }
    Ok(out)
}

fn lerp_json(a: &Json, b: &Json, t: f64, decimals: i32) -> Json {
    match (a, b) {
        (Json::Arr(x), Json::Arr(y)) => {
            let n = x.len().max(y.len());
            let mut out = Vec::new();
            for i in 0..n {
                let xx = x.get(i).or_else(|| x.last()).and_then(Json::as_f64).unwrap_or(0.0);
                let yy = y.get(i).or_else(|| y.last()).and_then(Json::as_f64).unwrap_or(0.0);
                out.push(Json::num(round_to(xx + (yy - xx) * t, decimals)));
            }
            Json::Arr(out)
        }
        _ => {
            let xx = a.as_f64().unwrap_or(0.0);
            let yy = b.as_f64().unwrap_or(0.0);
            Json::num(round_to(xx + (yy - xx) * t, decimals))
        }
    }
}

fn round_to(v: f64, n: i32) -> f64 {
    let f = 10f64.powi(n);
    (v * f).round() / f
}

/// Sample a keyframe list at time `t` (composition seconds).
pub fn sample_keyframes_json(list: &[Json], t: f64) -> Result<Json> {
    if list.is_empty() {
        return Err(LogicError::invalid("cannot sample an empty keyframe list"));
    }
    let time = |k: &Json| k.get("t").and_then(Json::as_f64).unwrap_or(0.0);
    if t <= time(&list[0]) {
        return Ok(list[0].get("v").cloned().unwrap_or(Json::Null));
    }
    let last = list.last().unwrap();
    if t >= time(last) {
        return Ok(last.get("v").cloned().unwrap_or(Json::Null));
    }
    let mut i = 0;
    while i < list.len() - 1 && t >= time(&list[i + 1]) {
        i += 1;
    }
    let a = &list[i];
    let b = &list[i + 1];
    let span = time(b) - time(a);
    if span <= 0.0 {
        return Ok(b.get("v").cloned().unwrap_or(Json::Null));
    }
    let u = (t - time(a)) / span;
    let easing = easing_for(a.get("ease"))?;
    let u = clamp(easing.eval(u), -2.0, 3.0);
    let va = a.get("v").cloned().unwrap_or(Json::Null);
    let vb = b.get("v").cloned().unwrap_or(Json::Null);
    Ok(lerp_json(&va, &vb, u, 5))
}

/// Evaluate one layer property at composition time `t`.
pub fn sample_property(
    layer: &Json,
    path: &str,
    t: f64,
    comp: &Json,
) -> Result<Option<Json>> {
    let base = get_path(layer, path).cloned();
    let mut value = base;
    if let Some(kfs) = layer
        .get("keyframes")
        .and_then(|k| k.get(path))
        .and_then(Json::as_arr)
    {
        if !kfs.is_empty() {
            value = Some(sample_keyframes_json(kfs, t)?);
        }
    }
    let Some(mut value) = value else {
        return Ok(None);
    };
    let expr = layer
        .get("expressions")
        .and_then(|e| e.get(path))
        .and_then(Json::as_str);
    if let Some(expr) = expr {
        let start = layer.get("start").and_then(Json::as_f64).unwrap_or(0.0);
        let mut vars = HashMap::new();
        vars.insert("t".into(), Val::Num(t));
        vars.insert("time".into(), Val::Num(t));
        vars.insert("lt".into(), Val::Num(t - start));
        vars.insert(
            "dur".into(),
            Val::Num(layer.get("duration").and_then(Json::as_f64).unwrap_or(0.0)),
        );
        vars.insert("start".into(), Val::Num(start));
        vars.insert(
            "speed".into(),
            Val::Num(layer.get("speed").and_then(Json::as_f64).unwrap_or(1.0)),
        );
        vars.insert(
            "fps".into(),
            Val::Num(comp.get("fps").and_then(Json::as_f64).unwrap_or(30.0)),
        );
        vars.insert(
            "w".into(),
            Val::Num(comp.get("width").and_then(Json::as_f64).unwrap_or(1920.0)),
        );
        vars.insert(
            "h".into(),
            Val::Num(comp.get("height").and_then(Json::as_f64).unwrap_or(1080.0)),
        );
        let mut scope = Scope {
            t,
            lt: t - start,
            comp,
            layer,
            value: Val::from_json(&value),
            vars,
        };
        let result = evaluate(expr, &mut scope).map_err(|e| {
            let name = layer.get("name").and_then(Json::as_str).unwrap_or("layer");
            LogicError::invalid(format!(
                "expression failed on layer \"{name}\" at t={}: {}",
                round(t),
                e.message
            ))
        })?;
        value = round_value(&result);
    }
    Ok(Some(value))
}

pub const ALIASES: &[(&str, &str)] = &[
    ("position", "transform.position"),
    ("anchor", "transform.anchor"),
    ("scale", "transform.scale"),
    ("rotation", "transform.rotation"),
    ("opacity", "transform.opacity"),
    ("volume", "audio.volume"),
    ("size", "text.size"),
    ("radius", "shape.radius"),
    ("width", "shape.width"),
    ("height", "shape.height"),
    ("color", "text.color"),
    ("z", "transform.z"),
    ("zoom", "camera.zoom"),
    ("focus", "camera.focus"),
    ("aperture", "camera.aperture"),
];

pub fn canonical_path(path: &str) -> String {
    ALIASES
        .iter()
        .find(|(a, _)| *a == path)
        .map(|(_, b)| (*b).to_string())
        .unwrap_or_else(|| path.to_string())
}

/// All animatable property paths for a layer, mirroring `anim.js`.
pub fn animatable_paths(layer: &Json) -> Vec<String> {
    let mut list = vec![
        "transform.position",
        "transform.anchor",
        "transform.scale",
        "transform.rotation",
        "transform.opacity",
        "transform.z",
    ]
    .into_iter()
    .map(str::to_string)
    .collect::<Vec<_>>();
    let ty = layer.get("type").and_then(Json::as_str).unwrap_or("");
    match ty {
        "shape" => {
            for p in ["shape.width", "shape.height", "shape.radius", "shape.strokeWidth"] {
                list.push(p.into());
            }
            if layer.get("shape").and_then(|s| s.get("trim")).is_some() {
                for p in ["shape.trim.start", "shape.trim.end", "shape.trim.offset"] {
                    list.push(p.into());
                }
            }
            if layer.get("shape").and_then(|s| s.get("repeat")).is_some() {
                list.push("shape.repeat.opacity".into());
            }
        }
        "solid" => {
            for p in ["solid.width", "solid.height", "solid.radius"] {
                list.push(p.into());
            }
        }
        "text" => {
            for p in ["text.size", "text.letterSpacing", "text.lineHeight", "text.maxWidth", "text.pathOffset"] {
                list.push(p.into());
            }
            if let Some(animators) = layer
                .get("text")
                .and_then(|t| t.get("animators"))
                .and_then(Json::as_arr)
            {
                for i in 0..animators.len() {
                    for prop in [
                        "range.start",
                        "range.end",
                        "range.offset",
                        "properties.position",
                        "properties.scale",
                        "properties.rotation",
                        "properties.opacity",
                        "properties.tracking",
                        "properties.blur",
                    ] {
                        list.push(format!("text.animators[{i}].{prop}"));
                    }
                }
            }
        }
        "camera" => {
            for p in ["camera.zoom", "camera.focus", "camera.aperture"] {
                list.push(p.into());
            }
        }
        "particles" => {
            for p in [
                "particles.count",
                "particles.life",
                "particles.size",
                "particles.sizeVariance",
                "particles.opacity",
                "particles.spread",
                "particles.jitter",
                "particles.rotation",
            ] {
                list.push(p.into());
            }
        }
        "audio" => list.push("audio.volume".into()),
        "video" | "image" => {
            list.push("media.width".into());
            list.push("media.height".into());
        }
        _ => {}
    }
    if let Some(masks) = layer.get("masks").and_then(Json::as_arr) {
        for (i, m) in masks.iter().enumerate() {
            list.push(format!("masks[{i}].feather"));
            list.push(format!("masks[{i}].opacity"));
            if m.get("width").is_some() {
                list.push(format!("masks[{i}].width"));
                list.push(format!("masks[{i}].height"));
            }
        }
    }
    if let Some(effects) = layer.get("effects").and_then(Json::as_arr) {
        for (i, fx) in effects.iter().enumerate() {
            if let Some(obj) = fx.as_obj() {
                for (k, v) in obj {
                    if v.as_f64().is_some() {
                        list.push(format!("effects[{i}].{k}"));
                    }
                }
            }
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kf(t: f64, v: f64, ease: Option<&str>) -> Json {
        let mut k = Json::obj();
        k.set("t", Json::num(t)).set("v", Json::num(v));
        if let Some(e) = ease {
            k.set("ease", Json::str(e));
        }
        k
    }

    #[test]
    fn keyframe_sampling() {
        let list = vec![kf(0.0, 0.0, None), kf(1.0, 10.0, Some("linear"))];
        assert_eq!(sample_keyframes_json(&list, 0.5).unwrap().as_f64(), Some(5.0));
        assert_eq!(sample_keyframes_json(&list, -1.0).unwrap().as_f64(), Some(0.0));
        assert_eq!(sample_keyframes_json(&list, 2.0).unwrap().as_f64(), Some(10.0));
    }

    #[test]
    fn arrays_interpolate() {
        let mut a = Json::obj();
        a.set("t", Json::num(0.0)).set("v", Json::Arr(vec![Json::num(0.0), Json::num(10.0)]));
        let mut b = Json::obj();
        b.set("t", Json::num(2.0)).set("v", Json::Arr(vec![Json::num(10.0), Json::num(0.0)]));
        let v = sample_keyframes_json(&[a, b], 1.0).unwrap();
        let v = v.as_arr().unwrap();
        assert_eq!(v[0].as_f64(), Some(5.0));
        assert_eq!(v[1].as_f64(), Some(5.0));
    }

    #[test]
    fn expression_property() {
        let mut layer = Json::obj();
        layer
            .set("type", Json::str("shape"))
            .set("start", Json::num(0.0))
            .set("duration", Json::num(2.0))
            .set("transform", {
                let mut t = Json::obj();
                t.set("opacity", Json::num(0.0));
                t
            });
        let mut expr = Json::obj();
        expr.set("transform.opacity", Json::str("clamp(t/0.5, 0, 1)"));
        layer.set("expressions", expr);
        let mut comp = Json::obj();
        comp.set("fps", Json::num(30.0))
            .set("width", Json::num(100.0))
            .set("height", Json::num(100.0))
            .set("layers", Json::Arr(vec![layer.clone()]));
        let v = sample_property(&layer, "transform.opacity", 0.25, &comp)
            .unwrap()
            .unwrap();
        assert_eq!(v.as_f64(), Some(0.5));
    }
}
