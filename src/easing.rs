//! Easing curves and deterministic randomness, matching `src/util.js`.

use crate::json::Json;
use crate::util::{clamp, LogicError, Result};

#[derive(Clone, Copy, Debug)]
pub enum Easing {
    Linear,
    Hold,
    Bezier(f64, f64, f64, f64),
}

impl Easing {
    pub fn eval(self, x: f64) -> f64 {
        match self {
            Easing::Linear => x,
            Easing::Hold => 0.0,
            Easing::Bezier(x1, y1, x2, y2) => bezier(x1, y1, x2, y2)(x),
        }
    }
}

fn bezier(x1: f64, y1: f64, x2: f64, y2: f64) -> impl Fn(f64) -> f64 {
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;
    let sample_x = move |t: f64| ((ax * t + bx) * t + cx) * t;
    let sample_y = move |t: f64| ((ay * t + by) * t + cy) * t;
    let sample_dx = move |t: f64| (3.0 * ax * t + 2.0 * bx) * t + cx;
    move |x: f64| {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let mut t = x;
        let mut solved = false;
        for _ in 0..8 {
            let dx = sample_x(t) - x;
            if dx.abs() < 1e-7 {
                return sample_y(t);
            }
            let d = sample_dx(t);
            if d.abs() < 1e-7 {
                break;
            }
            t -= dx / d;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        t = x;
        for _ in 0..30 {
            let v = sample_x(t);
            if (v - x).abs() < 1e-7 {
                solved = true;
                break;
            }
            if v < x {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) / 2.0;
        }
        let _ = solved;
        sample_y(t)
    }
}

fn named(ease: &str) -> Option<[f64; 4]> {
    let key: String = ease
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .collect();
    let spec = match key.as_str() {
        "linear" => [0.0, 0.0, 1.0, 1.0],
        "ease" => [0.25, 0.1, 0.25, 1.0],
        "easein" | "in" => [0.42, 0.0, 1.0, 1.0],
        "easeout" | "out" => [0.0, 0.0, 0.58, 1.0],
        "easeinout" | "inout" | "smooth" => [0.42, 0.0, 0.58, 1.0],
        "expoout" => [0.16, 1.0, 0.3, 1.0],
        "expoin" => [0.7, 0.0, 0.84, 0.0],
        "backout" | "bounce" => [0.34, 1.56, 0.64, 1.0],
        "backin" => [0.36, 0.0, 0.66, -0.56],
        _ => {
            match key.strip_prefix("ease") {
                Some(stripped) if !stripped.is_empty() => return named(stripped),
                _ => return None,
            }
        }
    };
    Some(spec)
}

/// Build an easing from a name, `hold`, or `[x1,y1,x2,y2]`.
pub fn easing_for(ease: Option<&Json>) -> Result<Easing> {
    let ease = match ease {
        None | Some(Json::Null) => return Ok(Easing::Linear),
        Some(v) => v,
    };
    if let Some(s) = ease.as_str() {
        let key = s.to_ascii_lowercase();
        if matches!(key.as_str(), "hold" | "step" | "none") {
            return Ok(Easing::Hold);
        }
        if let Some([x1, y1, x2, y2]) = named(s) {
            if x1 == 0.0 && y1 == 0.0 && x2 == 1.0 && y2 == 1.0 {
                return Ok(Easing::Linear);
            }
            return Ok(Easing::Bezier(clamp(x1, 0.0, 1.0), y1, clamp(x2, 0.0, 1.0), y2));
        }
        return Err(LogicError::invalid(format!(
            "unknown easing \"{s}\". Try linear, easeIn, easeOut, easeInOut, expoOut, backOut, hold, or [x1,y1,x2,y2]"
        )));
    }
    if let Some(arr) = ease.as_arr() {
        if arr.len() != 4 {
            return Err(LogicError::invalid("bezier easing needs four numbers: [x1,y1,x2,y2]"));
        }
        let mut n = [0.0; 4];
        for (i, v) in arr.iter().enumerate() {
            n[i] = v
                .as_f64()
                .ok_or_else(|| LogicError::invalid("bezier easing needs four numbers: [x1,y1,x2,y2]"))?;
        }
        return Ok(Easing::Bezier(
            clamp(n[0], 0.0, 1.0),
            n[1],
            clamp(n[2], 0.0, 1.0),
            n[3],
        ));
    }
    Err(LogicError::invalid("invalid easing"))
}

pub fn mulberry32(seed: u32) -> impl FnMut() -> f64 {
    let mut a = seed;
    move || {
        a = a.wrapping_add(0x6d2b_79f5);
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61))) ^ t;
        ((t ^ (t >> 14)) as f64) / 4_294_967_296.0
    }
}

pub fn hash_string(s: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for c in s.chars() {
        h ^= c as u32;
        h = h.wrapping_mul(16_777_619);
    }
    h
}

pub fn hash_seed(seed: Option<&Json>) -> u32 {
    match seed {
        Some(Json::Int(i)) => *i as u32,
        Some(Json::Num(n)) if n.is_finite() => *n as i64 as u32,
        Some(Json::Str(s)) => hash_string(s),
        Some(other) => hash_string(&other.stringify()),
        None => hash_string("logic-motion"),
    }
}

pub fn noise_1d(x: f64, seed: u32) -> f64 {
    let xi = x.floor();
    let xf = x - xi;
    let mut rand = mulberry32(
        seed.wrapping_add((xi as i64 as u32).wrapping_mul(374_761_393)),
    );
    let a = rand() * 2.0 - 1.0;
    let b = rand() * 2.0 - 1.0;
    let s = xf * xf * (3.0 - 2.0 * xf);
    a + (b - a) * s
}

pub fn random_seeded(seed: u32, index: i64) -> f64 {
    let mut rand = mulberry32(
        seed.wrapping_add((index as u32).wrapping_mul(1_013_904_223)),
    );
    rand()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_and_hold() {
        assert_eq!(easing_for(None).unwrap().eval(0.3), 0.3);
        assert_eq!(easing_for(Some(&Json::str("hold"))).unwrap().eval(0.3), 0.0);
    }

    #[test]
    fn bezier_is_bounded() {
        let e = easing_for(Some(&Json::str("easeInOut"))).unwrap();
        assert!((e.eval(0.0) - 0.0).abs() < 1e-6);
        assert!((e.eval(1.0) - 1.0).abs() < 1e-6);
        assert!(e.eval(0.5) > 0.4 && e.eval(0.5) < 0.6);
    }

    #[test]
    fn seeded_is_stable() {
        let a = random_seeded(42, 3);
        let b = random_seeded(42, 3);
        assert_eq!(a, b);
        assert!((0.0..1.0).contains(&a));
    }
}
