//! Resource budget for renders (counterpart of `limiter.js`).

use crate::json::Json;
use crate::util::{clamp, LogicError, Result};

#[derive(Clone, Debug)]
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

fn number_or_null(value: Option<&Json>, what: &str) -> Result<Option<f64>> {
    let Some(value) = value else { return Ok(None) };
    if value.is_null() {
        return Ok(None);
    }
    if let Some(s) = value.as_str() {
        if s.is_empty() {
            return Ok(None);
        }
    }
    let Some(n) = value.as_f64() else {
        return Err(LogicError::usage(format!(
            "{what} must be a non-negative number"
        )));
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
            let n = raw.parse::<f64>().map_err(|_| {
                LogicError::usage(format!("{what} must be a non-negative number"))
            })?;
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
                if let Some(kb) = rest.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())
                {
                    return (kb / 1024.0).floor().max(256.0);
                }
            }
        }
    }
    1024.0
}

pub fn budget_for(overrides: &Json) -> Result<Budget> {
    let get = |key: &str| overrides.get(key);
    let cpu = number_or_null(get("cpu"), "cpu")?
        .or(env_number(&["LOGIC_MOTION_CPU", "LM_CPU"], "cpu")?)
        .unwrap_or_else(cpu_count);
    let gpu = number_or_null(get("gpu"), "gpu")?
        .or(env_number(&["LOGIC_MOTION_GPU", "LM_GPU"], "gpu")?)
        .unwrap_or(0.0);
    let ram_mb = number_or_null(get("ramMb"), "ramMb")?
        .or(env_number(&["LOGIC_MOTION_RAM_MB", "LM_RAM_MB"], "ramMb")?)
        .unwrap_or_else(total_ram_mb);
    let frame_mb = number_or_null(get("frameMb"), "frameMb")?
        .or(env_number(&["LOGIC_MOTION_FRAME_MB", "LM_FRAME_MB"], "frameMb")?)
        .unwrap_or(12.0);
    let encoders = number_or_null(get("encoders"), "encoders")?
        .or(env_number(
            &["LOGIC_MOTION_ENCODERS", "LM_ENCODERS"],
            "encoders",
        )?)
        .unwrap_or(1.0);

    let usable_ram = (ram_mb * 0.65).floor().max(frame_mb);
    let ram_slots = (usable_ram / frame_mb).floor().max(1.0);
    let cpu_slots = cpu.max(1.0);
    let requested = number_or_null(get("concurrency"), "concurrency")?
        .or(env_number(
            &["LOGIC_MOTION_CONCURRENCY", "LM_CONCURRENCY"],
            "concurrency",
        )?);
    let derived = cpu_slots.min(ram_slots).min(4.0).max(1.0);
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

/// Parse `--limit key=value,...` into an overrides object.
pub fn parse_limit(value: &str) -> Result<Json> {
    let mut out = Json::obj();
    if value.is_empty() {
        return Ok(out);
    }
    for part in value.split(',') {
        let text = part.trim();
        if text.is_empty() {
            continue;
        }
        if text.chars().all(|c| c.is_ascii_digit()) {
            out.set("concurrency", Json::num(text.parse().unwrap_or(1.0)));
            continue;
        }
        let Some((key, raw)) = text.split_once('=').or_else(|| text.split_once(':')) else {
            return Err(LogicError::usage(format!(
                "--limit expects key=value, got \"{text}\""
            )));
        };
        let key = key.trim();
        let camel = {
            let mut s = String::new();
            let mut upper = false;
            for ch in key.chars() {
                if ch == '-' {
                    upper = true;
                } else if upper {
                    s.extend(ch.to_uppercase());
                    upper = false;
                } else {
                    s.push(ch);
                }
            }
            s
        };
        let key = camel.as_str();
        let allowed = ["cpu", "gpu", "ram", "ramMb", "concurrency", "encoders", "frameMb"];
        if !allowed.contains(&key) {
            return Err(LogicError::usage(format!(
                "unknown limit \"{}\" (use {})",
                key,
                allowed.join(", ")
            )));
        }
        let raw = raw.trim();
        let target = if key == "ram" { "ramMb" } else { key };
        if raw.to_ascii_lowercase().ends_with("gb") {
            let n: f64 = raw[..raw.len() - 2].trim().parse().map_err(|_| {
                LogicError::usage(format!("limit {key} must be a number (optionally with g/GB)"))
            })?;
            out.set(target, Json::num((n * 1024.0).round()));
        } else if let Ok(n) = raw.parse::<f64>() {
            out.set(target, Json::num(n));
        } else {
            return Err(LogicError::usage(format!(
                "limit {key} must be a number (optionally with g/GB)"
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
    fn explicit_concurrency_is_capped() {
        let mut j = Json::obj();
        j.set("cpu", Json::num(2.0))
            .set("concurrency", Json::num(8.0));
        let b = budget_for(&j).unwrap();
        assert_eq!(b.concurrency, 2.0);
    }

    #[test]
    fn limit_parses_gigabytes() {
        let j = parse_limit("ram=2GB,concurrency=3").unwrap();
        assert_eq!(j.get("ramMb").and_then(Json::as_f64), Some(2048.0));
        assert_eq!(j.get("concurrency").and_then(Json::as_f64), Some(3.0));
    }
}
