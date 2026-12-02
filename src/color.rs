//! Colour and fill normalisation, matching `src/util.js`.

use crate::json::Json;
use crate::util::{clamp, LogicError, Result};

fn named(input: &str) -> Option<&'static str> {
    Some(match input.to_ascii_lowercase().as_str() {
        "transparent" => "#00000000",
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "yellow" => "#ffff00",
        "cyan" => "#00ffff",
        "magenta" => "#ff00ff",
        "gray" | "grey" => "#808080",
        "orange" => "#ffa500",
        "purple" => "#800080",
        "pink" => "#ffc0cb",
        _ => return None,
    })
}

fn valid_hex(s: &str) -> bool {
    s.len() >= 4 && s.len() <= 9 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Normalise a colour to `#rrggbb` / `#rrggbbaa`; named CSS colours pass through.
pub fn norm_color(input: Option<&Json>, fallback: &str) -> Result<String> {
    let raw = match input {
        None | Some(Json::Null) => return Ok(fallback.to_string()),
        Some(Json::Str(s)) if s.is_empty() => return Ok(fallback.to_string()),
        Some(Json::Str(s)) => s.trim().to_string(),
        Some(other) => return Err(LogicError::invalid(format!("invalid colour: {}", other.stringify()))),
    };
    let s = match named(&raw) {
        Some(v) => v.to_string(),
        None => raw,
    };
    if valid_hex(&s) {
        let h = &s[1..];
        if h.len() == 3 || h.len() == 4 {
            let expanded: String = h.chars().flat_map(|c| [c, c]).collect();
            return Ok(format!("#{}", expanded.to_ascii_lowercase()));
        }
        if h.len() == 6 || h.len() == 8 {
            return Ok(format!("#{}", h.to_ascii_lowercase()));
        }
    }
    if s.chars().all(|c| c.is_ascii_alphabetic()) {
        return Ok(s.to_ascii_lowercase());
    }
    Err(LogicError::invalid(format!("invalid colour: {s}")))
}

/// A fill is a colour string, `none`, or `{type, angle, stops}`.
pub fn norm_fill(input: Option<&Json>, fallback: &str) -> Result<Json> {
    let v = match input {
        None | Some(Json::Null) => return Ok(Json::str(fallback)),
        Some(v) => v,
    };
    if let Some(s) = v.as_str() {
        let low = s.trim().to_ascii_lowercase();
        if ["none", "transparent", "inherit"].contains(&low.as_str()) {
            return Ok(Json::str(low));
        }
        return Ok(Json::str(norm_color(Some(&Json::str(s)), fallback)?));
    }
    if let Some(obj) = v.as_obj() {
        let ty = obj
            .iter()
            .find(|(k, _)| k == "type")
            .and_then(|(_, v)| v.as_str())
            .unwrap_or("linear");
        if !["solid", "linear", "radial"].contains(&ty) {
            return Err(LogicError::invalid(format!("invalid gradient type: {ty}")));
        }
        if ty == "solid" {
            return Ok(Json::str(norm_color(obj_get(obj, "color"), fallback)?));
        }
        let stops = match obj_get(obj, "stops").and_then(|s| s.as_arr()) {
            Some(s) => s,
            None => return Err(LogicError::invalid("a gradient needs at least two stops")),
        };
        if stops.len() < 2 {
            return Err(LogicError::invalid("a gradient needs at least two stops"));
        }
        let angle = obj_get(obj, "angle").and_then(Json::as_f64).unwrap_or(90.0);
        let n = stops.len();
        let mut out = Vec::new();
        for (i, stop) in stops.iter().enumerate() {
            let so = stop
                .as_obj()
                .ok_or_else(|| LogicError::invalid("gradient stop must be an object"))?;
            let at = obj_get(so, "at")
                .and_then(Json::as_f64)
                .unwrap_or(i as f64 / (n - 1) as f64);
            let color = norm_color(obj_get(so, "color"), "#000000")?;
            let opacity = obj_get(so, "opacity").and_then(Json::as_f64).unwrap_or(1.0);
            let mut j = Json::obj();
            j.set("at", Json::num(clamp(at, 0.0, 1.0)))
                .set("color", Json::str(color))
                .set("opacity", Json::num(clamp(opacity, 0.0, 1.0)));
            out.push(j);
        }
        let mut j = Json::obj();
        j.set("type", Json::str(ty))
            .set("angle", Json::num(angle))
            .set("stops", Json::Arr(out));
        return Ok(j);
    }
    Ok(Json::str(norm_color(Some(v), fallback)?))
}

pub fn obj_get<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Parse `linear:#f06,#0cf` / `radial:#fff,#000@1`.
pub fn parse_fill_shorthand(input: &str) -> Result<Json> {
    let lower = input.to_ascii_lowercase();
    let prefix = if lower.starts_with("linear:") {
        "linear"
    } else if lower.starts_with("radial:") {
        "radial"
    } else {
        return Ok(Json::str(norm_color(Some(&Json::str(input)), "#000000")?));
    };
    let rest = &input[prefix.len() + 1..];
    let toks: Vec<&str> = rest.split(',').collect();
    let n = toks.len();
    let mut stops = Vec::new();
    for (i, tok) in toks.iter().enumerate() {
        let mut bits = tok.trim().split('@');
        let color = norm_color(Some(&Json::str(bits.next().unwrap_or(""))), "#000000")?;
        let at = bits
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(i as f64 / n.max(1) as f64);
        let mut s = Json::obj();
        s.set("color", Json::str(color)).set("at", Json::num(at));
        stops.push(s);
    }
    let mut j = Json::obj();
    j.set("type", Json::str(prefix))
        .set("angle", Json::num(90.0))
        .set("stops", Json::Arr(stops));
    Ok(j)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Json {
        Json::str(v)
    }

    #[test]
    fn colours() {
        assert_eq!(norm_color(Some(&s("#f06")), "#000000").unwrap(), "#ff0066");
        assert_eq!(norm_color(Some(&s("Red")), "#000000").unwrap(), "#ff0000");
        assert_eq!(norm_color(Some(&s("none")), "#000000").unwrap(), "none");
        assert!(norm_color(Some(&s("not-a-colour!")), "#000000").is_err());
    }

    #[test]
    fn gradient() {
        let g = parse_fill_shorthand("linear:#f00,#00f").unwrap();
        let g = g.as_obj().unwrap();
        assert_eq!(obj_get(g, "type").unwrap().as_str(), Some("linear"));
        assert_eq!(obj_get(g, "stops").unwrap().as_arr().unwrap().len(), 2);
    }
}
