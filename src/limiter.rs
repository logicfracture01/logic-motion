//! Resource budget for renders (counterpart of `limiter.js`).
//!
//! Budgets are plain numbers so they can come from the CLI, project.json,
//! environment variables or the API. Nothing here spawns processes; the
//! renderer reads the budget and obeys it.

use crate::json::Json;
use crate::util::{clamp, LogicError, Result};

/// Default resource limits. `None` means "derive from the machine".
#[derive(Clone, Copy, Debug)]
pub struct Defaults {
    pub concurrency: Option<f64>,
    pub cpu: Option<f64>,
    pub encoders: f64,
    pub gpu: f64,
    pub ram_mb: Option<f64>,
    pub frame_mb: f64,
    pub max_concurrency: f64,
}

pub const DEFAULTS: Defaults = Defaults {
    concurrency: None,
    cpu: None,
    encoders: 1.0,
    gpu: 0.0,
    ram_mb: None,
    frame_mb: 12.0,
    max_concurrency: 4.0,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Budget {
    pub cpu: f64,
    pub gpu: f64,
    pub ram_mb: f64,
    pub frame_mb: f64,
    pub encoders: f64,
    pub concurrency: f64,
    pub ram_slots: f64,
    pub derived_concurrency: f64,
    pub estimated_ram_mb: f64,
}

/// Overrides accepted by `parse_limit` and `budget_for`. It is a plain JSON
/// object so CLI flags, project settings and API arguments share one shape.
pub type Overrides = Json;

fn env_first(keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Ok(v) = std::env::var(key) {
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// `Number(value)` for a non-negative budget field. Missing values and null
/// yield `None`; empty strings also mean "not set".
fn number_or_null(value: Option<&Json>, what: &str) -> Result<Option<f64>> {
    let Some(value) = value else { return Ok(None) };
    let n = match value {
        Json::Null => return Ok(None),
        Json::Int(i) => *i as f64,
        Json::Num(n) => *n,
        Json::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Json::Str(s) => {
            if s.is_empty() {
                return Ok(None);
            }
            let trimmed = s.trim();
            if trimmed.is_empty() {
                0.0
            } else {
                trimmed.parse::<f64>().map_err(|_| {
                    LogicError::usage(format!("{what} must be a non-negative number"))
                })?
            }
        }
        Json::Arr(_) | Json::Obj(_) => {
            return Err(LogicError::usage(format!(
                "{what} must be a non-negative number"
            )))
        }
    };
    if !n.is_finite() || n < 0.0 {
        return Err(LogicError::usage(format!(
            "{what} must be a non-negative number"
        )));
    }
    Ok(Some(n))
}

fn env_number(keys: &[&str], what: &str) -> Result<Option<f64>> {
    match env_first(keys) {
        Some(raw) => {
            let trimmed = raw.trim();
            let n = if trimmed.is_empty() {
                0.0
            } else {
                trimmed.parse::<f64>().map_err(|_| {
                    LogicError::usage(format!("{what} must be a non-negative number"))
                })?
            };
            if !n.is_finite() || n < 0.0 {
                return Err(LogicError::usage(format!(
                    "{what} must be a non-negative number"
                )));
            }
            Ok(Some(n))
        }
        None => Ok(None),
    }
}

fn cpu_count() -> f64 {
    std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .unwrap_or(1.0)
        .max(1.0)
}

fn total_ram_mb() -> f64 {
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb) = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
                {
                    return (kb / 1024.0).floor().max(256.0);
                }
            }
        }
    }
    1024.0
}

/// Build an explicit budget from partial options + env + defaults.
/// Later sources win: explicit options > env > defaults.
pub fn budget_for(overrides: &Json) -> Result<Budget> {
    let get = |key: &str| overrides.get(key);
    let cpu = number_or_null(get("cpu"), "cpu")?
        .or(env_number(&["LOGIC_MOTION_CPU", "LM_CPU"], "cpu")?)
        .unwrap_or_else(cpu_count);
    let gpu = number_or_null(get("gpu"), "gpu")?
        .or(env_number(&["LOGIC_MOTION_GPU", "LM_GPU"], "gpu")?)
        .unwrap_or(DEFAULTS.gpu);
    let ram_mb = number_or_null(get("ramMb"), "ramMb")?
        .or(env_number(&["LOGIC_MOTION_RAM_MB", "LM_RAM_MB"], "ramMb")?)
        .or(DEFAULTS.ram_mb)
        .unwrap_or_else(total_ram_mb);
    let frame_mb = number_or_null(get("frameMb"), "frameMb")?
        .or(env_number(
            &["LOGIC_MOTION_FRAME_MB", "LM_FRAME_MB"],
            "frameMb",
        )?)
        .unwrap_or(DEFAULTS.frame_mb);
    let encoders = number_or_null(get("encoders"), "encoders")?
        .or(env_number(
            &["LOGIC_MOTION_ENCODERS", "LM_ENCODERS"],
            "encoders",
        )?)
        .unwrap_or(DEFAULTS.encoders);

    // Usable RAM for frames: keep 35% back for the OS, rsvg and ffmpeg.
    let usable_ram = (ram_mb * 0.65).floor().max(frame_mb);
    let ram_slots = (usable_ram / frame_mb).floor().max(1.0);
    let cpu_slots = cpu.max(1.0);

    let requested = number_or_null(get("concurrency"), "concurrency")?
        .or(env_number(
            &["LOGIC_MOTION_CONCURRENCY", "LM_CONCURRENCY"],
            "concurrency",
        )?)
        .or(DEFAULTS.concurrency);
    let derived = cpu_slots
        .min(ram_slots)
        .min(DEFAULTS.max_concurrency)
        .max(1.0);
    let concurrency = match requested {
        Some(n) => clamp(n, 1.0, cpu_slots),
        None => derived,
    };

    Ok(Budget {
        cpu,
        gpu,
        ram_mb,
        frame_mb,
        encoders: encoders.floor().max(1.0),
        concurrency,
        ram_slots,
        derived_concurrency: derived,
        estimated_ram_mb: concurrency * frame_mb,
    })
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// `\d+(?:\.\d+)?` exactly as the JS regex accepts it.
fn is_decimal(s: &str) -> bool {
    let mut parts = s.splitn(2, '.');
    let int = parts.next().unwrap_or("");
    if !all_digits(int) {
        return false;
    }
    match parts.next() {
        Some(frac) => all_digits(frac),
        None => true,
    }
}

/// Convert a JS-style camelCase key: `-` followed by a lowercase letter is
/// folded to upper case; other dashes stay.
fn camel_key(key: &str) -> String {
    let mut out = String::new();
    let mut chars = key.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '-' {
            if let Some(&next) = chars.peek() {
                if next.is_ascii_lowercase() {
                    chars.next();
                    out.push(next.to_ascii_uppercase());
                    continue;
                }
            }
            out.push('-');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Parse `--limit key=value,...` into an overrides object.
///
/// A bare number is shorthand for `concurrency`; `ram`/`ramMb` accept a `g`
/// or `GB` suffix. Other values must be integers.
pub fn parse_limit(value: &str) -> Result<Overrides> {
    let mut out = Json::obj();
    if value.is_empty() {
        return Ok(out);
    }
    for part in value.split(',') {
        let text = part.trim();
        if text.is_empty() {
            continue;
        }
        if all_digits(text) {
            out.set("concurrency", Json::num(text.parse::<f64>().unwrap_or(1.0)));
            continue;
        }

        let Some(sep) = text
            .char_indices()
            .find(|(_, c)| *c == '=' || *c == ':')
            .map(|(i, _)| i)
        else {
            return Err(LogicError::usage(format!(
                "--limit expects key=value, got \"{text}\""
            )));
        };
        let raw_key = text[..sep].trim();
        if raw_key.is_empty()
            || !raw_key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(LogicError::usage(format!(
                "--limit expects key=value, got \"{text}\""
            )));
        }
        let key = camel_key(raw_key);
        let allowed = [
            "cpu",
            "gpu",
            "ram",
            "ramMb",
            "concurrency",
            "encoders",
            "frameMb",
        ];
        if !allowed.contains(&key.as_str()) {
            return Err(LogicError::usage(format!(
                "unknown limit \"{}\" (use {})",
                raw_key,
                allowed.join(", ")
            )));
        }

        let raw = text[sep + 1..].trim();
        let target = if key == "ram" { "ramMb" } else { key.as_str() };
        let lower = raw.to_ascii_lowercase();
        let gb_number = if let Some(rest) = lower.strip_suffix("gb") {
            Some(rest)
        } else {
            lower.strip_suffix('g')
        };
        if let Some(number) = gb_number {
            let number = number.trim();
            if is_decimal(number) {
                let n: f64 = number.parse().map_err(|_| {
                    LogicError::usage(format!(
                        "limit {raw_key} must be a number (optionally with g/GB)"
                    ))
                })?;
                out.set(target, Json::num((n * 1024.0).round()));
                continue;
            }
        }

        if all_digits(raw) {
            out.set(target, Json::num(raw.parse::<f64>().unwrap_or(0.0)));
        } else {
            return Err(LogicError::usage(format!(
                "limit {raw_key} must be a number (optionally with g/GB)"
            )));
        }
    }
    Ok(out)
}

pub fn describe_budget(budget: &Budget) -> String {
    format!(
        "cpu {} · gpu {} · ram {}MiB ({}MiB planned) · concurrency {} · encoders {}",
        budget.cpu as i64,
        budget.gpu as i64,
        budget.ram_mb as i64,
        budget.estimated_ram_mb as i64,
        budget.concurrency as i64,
        budget.encoders as i64
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_js() {
        assert!(DEFAULTS.cpu.is_none());
        assert!(DEFAULTS.concurrency.is_none());
        assert!(DEFAULTS.ram_mb.is_none());
        assert_eq!(DEFAULTS.gpu, 0.0);
        assert_eq!(DEFAULTS.frame_mb, 12.0);
        assert_eq!(DEFAULTS.encoders, 1.0);
        assert_eq!(DEFAULTS.max_concurrency, 4.0);

        let mut j = Json::obj();
        j.set("cpu", Json::num(1.0))
            .set("ramMb", Json::num(1024.0))
            .set("frameMb", Json::num(16.0));
        let b = budget_for(&j).unwrap();
        assert!(describe_budget(&b).contains("concurrency"));
    }

    #[test]
    fn explicit_concurrency_is_capped_to_cpu() {
        let mut j = Json::obj();
        j.set("cpu", Json::num(2.0))
            .set("concurrency", Json::num(8.0));
        let b = budget_for(&j).unwrap();
        assert_eq!(b.concurrency, 2.0);
    }

    #[test]
    fn budget_derivation_matches_js() {
        let mut j = Json::obj();
        j.set("cpu", Json::num(2.0))
            .set("ramMb", Json::num(1024.0))
            .set("frameMb", Json::num(16.0));
        let b = budget_for(&j).unwrap();
        assert_eq!(b.cpu, 2.0);
        assert_eq!(b.ram_slots, 41.0);
        assert_eq!(b.derived_concurrency, 2.0);
        assert_eq!(b.concurrency, 2.0);
        assert_eq!(b.estimated_ram_mb, 32.0);
        assert_eq!(b.encoders, 1.0);
    }

    #[test]
    fn auto_concurrency_ceiling_is_four() {
        let mut j = Json::obj();
        j.set("cpu", Json::num(16.0))
            .set("ramMb", Json::num(8192.0))
            .set("frameMb", Json::num(16.0));
        let b = budget_for(&j).unwrap();
        assert_eq!(b.derived_concurrency, 4.0);
        assert_eq!(b.concurrency, 4.0);
    }

    #[test]
    fn explicit_concurrency_may_exceed_derived_but_not_cpu() {
        let mut j = Json::obj();
        j.set("cpu", Json::num(8.0))
            .set("ramMb", Json::num(512.0))
            .set("frameMb", Json::num(16.0))
            .set("concurrency", Json::num(6.0));
        let b = budget_for(&j).unwrap();
        assert!(b.derived_concurrency < 6.0);
        assert_eq!(b.concurrency, 6.0);
    }

    #[test]
    fn limit_parses_gigabytes_and_bare_number() {
        let j = parse_limit("ram=1g,concurrency=3").unwrap();
        assert_eq!(j.get("ramMb").and_then(Json::as_f64), Some(1024.0));
        assert_eq!(j.get("concurrency").and_then(Json::as_f64), Some(3.0));

        let j = parse_limit("2").unwrap();
        assert_eq!(j.get("concurrency").and_then(Json::as_f64), Some(2.0));

        let j = parse_limit("ram=1.5GB,ram=2g").unwrap();
        assert_eq!(j.get("ramMb").and_then(Json::as_f64), Some(2048.0));
    }

    #[test]
    fn limit_parses_colons_and_dashed_keys() {
        let j = parse_limit("frame-mb:8, cpu = 2").unwrap();
        assert_eq!(j.get("frameMb").and_then(Json::as_f64), Some(8.0));
        assert_eq!(j.get("cpu").and_then(Json::as_f64), Some(2.0));
    }

    #[test]
    fn limit_rejects_unknown_and_non_integers() {
        assert!(parse_limit("nope=1").is_err());
        assert!(parse_limit("cpu=2.5").is_err());
        assert!(parse_limit("ram=1.5").is_err());
        assert!(parse_limit("cpu").is_err());
        assert!(parse_limit("").unwrap().as_obj().unwrap().is_empty());
    }
}
