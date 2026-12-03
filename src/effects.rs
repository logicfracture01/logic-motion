//! Effect catalogue and colour matrices.

use crate::json::Json;
use crate::util::{clamp, LogicError, Result};

pub const IDENTITY: [f64; 20] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    1.0, 0.0,
];

pub fn multiply(a: &[f64; 20], b: &[f64; 20]) -> [f64; 20] {
    let mut out = [0.0; 20];
    for r in 0..4 {
        for col in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[r * 5 + k] * b[k * 5 + col];
            }
            out[r * 5 + col] = sum;
        }
        let mut sum = a[r * 5 + 4];
        for k in 0..4 {
            sum += a[r * 5 + k] * b[k * 5 + 4];
        }
        out[r * 5 + 4] = sum;
    }
    out
}

pub fn saturate_matrix(s: f64) -> [f64; 20] {
    [
        0.213 + 0.787 * s,
        0.715 - 0.715 * s,
        0.072 - 0.072 * s,
        0.0,
        0.0,
        0.213 - 0.213 * s,
        0.715 + 0.285 * s,
        0.072 - 0.072 * s,
        0.0,
        0.0,
        0.213 - 0.213 * s,
        0.715 - 0.715 * s,
        0.072 + 0.928 * s,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
    ]
}

pub fn hue_rotate_matrix(deg: f64) -> [f64; 20] {
    let rad = deg * std::f64::consts::PI / 180.0;
    let (cos, sin) = (rad.cos(), rad.sin());
    [
        0.213 + cos * 0.787 - sin * 0.213,
        0.715 - cos * 0.715 - sin * 0.715,
        0.072 - cos * 0.072 + sin * 0.928,
        0.0,
        0.0,
        0.213 - cos * 0.213 + sin * 0.143,
        0.715 + cos * 0.285 + sin * 0.14,
        0.072 - cos * 0.072 - sin * 0.283,
        0.0,
        0.0,
        0.213 - cos * 0.213 - sin * 0.787,
        0.715 - cos * 0.715 + sin * 0.715,
        0.072 + cos * 0.928 + sin * 0.072,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
    ]
}

pub fn brightness_contrast_matrix(brightness: f64, contrast: f64) -> [f64; 20] {
    let slope = brightness * contrast;
    let offset = 0.5 * (1.0 - contrast);
    [
        slope, 0.0, 0.0, 0.0, offset, 0.0, slope, 0.0, 0.0, offset, 0.0, 0.0, slope, 0.0,
        offset, 0.0, 0.0, 0.0, 1.0, 0.0,
    ]
}

pub fn hex_rgb(color: &str) -> [f64; 3] {
    let s = color.strip_prefix('#').unwrap_or(color);
    if s.len() < 6 || !s[..6].chars().all(|c| c.is_ascii_hexdigit()) {
        return [1.0, 1.0, 1.0];
    }
    [
        u8::from_str_radix(&s[0..2], 16).unwrap_or(255) as f64 / 255.0,
        u8::from_str_radix(&s[2..4], 16).unwrap_or(255) as f64 / 255.0,
        u8::from_str_radix(&s[4..6], 16).unwrap_or(255) as f64 / 255.0,
    ]
}

pub fn tint_matrix(color: &str, amount: f64) -> [f64; 20] {
    let rgb = hex_rgb(color);
    let a = clamp(amount, 0.0, 1.0);
    [
        1.0 - a + a * rgb[0],
        a * rgb[1],
        a * rgb[2],
        0.0,
        0.0,
        a * rgb[0],
        1.0 - a + a * rgb[1],
        a * rgb[2],
        0.0,
        0.0,
        a * rgb[0],
        a * rgb[1],
        1.0 - a + a * rgb[2],
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
    ]
}

pub fn sepia_matrix(amount: f64) -> [f64; 20] {
    let a = clamp(amount, 0.0, 1.0);
    let b = [
        0.393, 0.769, 0.189, 0.0, 0.0, 0.349, 0.686, 0.168, 0.0, 0.0, 0.272, 0.534, 0.131, 0.0,
        0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
    ];
    let mut out = IDENTITY;
    for i in 0..20 {
        out[i] += (b[i] - out[i]) * a;
    }
    out
}

pub fn invert_matrix(amount: f64) -> [f64; 20] {
    let a = clamp(amount, 0.0, 1.0);
    [
        1.0 - 2.0 * a,
        0.0,
        0.0,
        0.0,
        a,
        0.0,
        1.0 - 2.0 * a,
        0.0,
        0.0,
        a,
        0.0,
        0.0,
        1.0 - 2.0 * a,
        0.0,
        a,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
    ]
}

pub fn blend_matrix(a: &[f64; 20], b: &[f64; 20], t: f64) -> [f64; 20] {
    let mut out = [0.0; 20];
    for i in 0..20 {
        out[i] = a[i] + (b[i] - a[i]) * t;
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
pub enum EffectKind {
    Color,
    Filter,
}

pub struct EffectDef {
    pub kind: EffectKind,
    pub params: &'static [(&'static str, ParamDefault)],
}

#[derive(Clone, Copy)]
pub enum ParamDefault {
    Num(f64),
    Str(&'static str),
}

pub static EFFECTS: &[(&str, EffectDef)] = &[
    (
        "blur",
        EffectDef {
            kind: EffectKind::Filter,
            params: &[("amount", ParamDefault::Num(12.0))],
        },
    ),
    (
        "shadow",
        EffectDef {
            kind: EffectKind::Filter,
            params: &[
                ("dx", ParamDefault::Num(8.0)),
                ("dy", ParamDefault::Num(8.0)),
                ("blur", ParamDefault::Num(8.0)),
                ("color", ParamDefault::Str("#000000")),
                ("opacity", ParamDefault::Num(0.55)),
            ],
        },
    ),
    (
        "glow",
        EffectDef {
            kind: EffectKind::Filter,
            params: &[
                ("radius", ParamDefault::Num(14.0)),
                ("color", ParamDefault::Str("#66ccff")),
                ("opacity", ParamDefault::Num(0.9)),
            ],
        },
    ),
    (
        "brightness",
        EffectDef {
            kind: EffectKind::Color,
            params: &[("amount", ParamDefault::Num(1.15))],
        },
    ),
    (
        "contrast",
        EffectDef {
            kind: EffectKind::Color,
            params: &[("amount", ParamDefault::Num(1.2))],
        },
    ),
    (
        "saturation",
        EffectDef {
            kind: EffectKind::Color,
            params: &[("amount", ParamDefault::Num(1.4))],
        },
    ),
    (
        "hue",
        EffectDef {
            kind: EffectKind::Color,
            params: &[("degrees", ParamDefault::Num(30.0))],
        },
    ),
    (
        "grayscale",
        EffectDef {
            kind: EffectKind::Color,
            params: &[("amount", ParamDefault::Num(1.0))],
        },
    ),
    (
        "sepia",
        EffectDef {
            kind: EffectKind::Color,
            params: &[("amount", ParamDefault::Num(1.0))],
        },
    ),
    (
        "invert",
        EffectDef {
            kind: EffectKind::Color,
            params: &[("amount", ParamDefault::Num(1.0))],
        },
    ),
    (
        "tint",
        EffectDef {
            kind: EffectKind::Color,
            params: &[
                ("color", ParamDefault::Str("#ff0066")),
                ("amount", ParamDefault::Num(0.4)),
            ],
        },
    ),
    (
        "grain",
        EffectDef {
            kind: EffectKind::Filter,
            params: &[
                ("amount", ParamDefault::Num(0.25)),
                ("seed", ParamDefault::Num(7.0)),
            ],
        },
    ),
    (
        "outline",
        EffectDef {
            kind: EffectKind::Filter,
            params: &[
                ("width", ParamDefault::Num(3.0)),
                ("color", ParamDefault::Str("#ffffff")),
                ("opacity", ParamDefault::Num(1.0)),
            ],
        },
    ),
    (
        "innerShadow",
        EffectDef {
            kind: EffectKind::Filter,
            params: &[
                ("dx", ParamDefault::Num(4.0)),
                ("dy", ParamDefault::Num(4.0)),
                ("blur", ParamDefault::Num(5.0)),
                ("color", ParamDefault::Str("#000000")),
                ("opacity", ParamDefault::Num(0.6)),
            ],
        },
    ),
    (
        "posterize",
        EffectDef {
            kind: EffectKind::Filter,
            params: &[("levels", ParamDefault::Num(6.0))],
        },
    ),
];

pub fn effect_def(name: &str) -> Option<&'static EffectDef> {
    EFFECTS.iter().find(|(n, _)| *n == name).map(|(_, d)| d)
}

pub fn effect_names() -> Vec<&'static str> {
    EFFECTS.iter().map(|(n, _)| *n).collect()
}

/// Defaults merged with the supplied fields, as JSON.
pub fn effect_defaults(name: &str) -> Result<Json> {
    let def = effect_def(name)
        .ok_or_else(|| LogicError::invalid(format!("unknown effect \"{name}\". Known: {}", effect_names().join(", "))))?;
    let mut out = Json::obj();
    out.set("type", Json::str(name));
    for (key, val) in def.params {
        out.set(
            key,
            match val {
                ParamDefault::Num(n) => Json::num(*n),
                ParamDefault::Str(s) => Json::str(*s),
            },
        );
    }
    Ok(out)
}

pub fn params_for(name: &str, fx: &Json) -> Result<Json> {
    let mut out = effect_defaults(name)?;
    if let Some(obj) = fx.as_obj() {
        for (k, v) in obj {
            out.set(k, v.clone());
        }
    }
    Ok(out)
}

pub fn apply_color_effect(matrix: [f64; 20], effect: &str, p: &Json) -> [f64; 20] {
    let num = |k: &str| p.get(k).and_then(Json::as_f64);
    match effect {
        "saturation" => multiply(&matrix, &saturate_matrix(num("amount").unwrap_or(1.4))),
        "hue" => multiply(&matrix, &hue_rotate_matrix(num("degrees").unwrap_or(30.0))),
        "grayscale" => multiply(
            &matrix,
            &blend_matrix(&IDENTITY, &saturate_matrix(0.0), clamp(num("amount").unwrap_or(1.0), 0.0, 1.0)),
        ),
        "sepia" => multiply(&matrix, &sepia_matrix(num("amount").unwrap_or(1.0))),
        "invert" => multiply(&matrix, &invert_matrix(num("amount").unwrap_or(1.0))),
        "tint" => multiply(
            &matrix,
            &tint_matrix(
                p.get("color").and_then(Json::as_str).unwrap_or("#ff0066"),
                num("amount").unwrap_or(0.4),
            ),
        ),
        _ => matrix,
    }
}

pub fn build_color_matrix(effects: &[Json]) -> [f64; 20] {
    let mut matrix = IDENTITY;
    let mut brightness = 1.0;
    let mut contrast = 1.0;
    for fx in effects {
        let ty = fx.get("type").and_then(Json::as_str).unwrap_or("");
        match ty {
            "brightness" => brightness *= fx.get("amount").and_then(Json::as_f64).unwrap_or(1.0),
            "contrast" => contrast *= fx.get("amount").and_then(Json::as_f64).unwrap_or(1.0),
            _ => matrix = apply_color_effect(matrix, ty, fx),
        }
    }
    if brightness != 1.0 || contrast != 1.0 {
        matrix = multiply(&matrix, &brightness_contrast_matrix(brightness, contrast));
    }
    matrix
}

pub fn is_identity(m: &[f64; 20]) -> bool {
    IDENTITY.iter().zip(m).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greyscale_is_luma() {
        let m = saturate_matrix(0.0);
        assert!((m[0] - 0.213).abs() < 1e-9);
        assert!((m[1] - 0.715).abs() < 1e-9);
        assert!((m[2] - 0.072).abs() < 1e-9);
    }

    #[test]
    fn identity_folds() {
        let mut fx = Json::obj();
        fx.set("type", Json::str("brightness")).set("amount", Json::num(1.0));
        assert!(is_identity(&build_color_matrix(&[fx])));
    }
}
