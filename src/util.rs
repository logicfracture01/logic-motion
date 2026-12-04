//! Shared helpers: errors, ids, time formatting, deterministic rounding.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::json::{parse, Json};

#[derive(Clone, Debug)]
pub struct LogicError {
    pub code: &'static str,
    pub message: String,
}

impl LogicError {
    pub fn new(code: &'static str, msg: impl Into<String>) -> Self {
        LogicError {
            code,
            message: msg.into(),
        }
    }
    pub fn usage(msg: impl Into<String>) -> Self {
        Self::new("E_USAGE", msg)
    }
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self::new("E_INVALID", msg)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new("E_NOT_FOUND", msg)
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new("E_CONFLICT", msg)
    }
    pub fn io(msg: impl Into<String>) -> Self {
        Self::new("E_IO", msg)
    }
}

impl fmt::Display for LogicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for LogicError {}

pub type Result<T> = std::result::Result<T, LogicError>;

/// Round to 6 decimal places, matching the JS implementation's display precision.
pub fn round_n(x: f64, n: i32) -> f64 {
    let f = 10f64.powi(n);
    let r = (x * f).round() / f;
    if r == 0.0 { 0.0 } else { r }
}

pub fn round(x: f64) -> f64 {
    let r = (x * 1_000_000.0).round() / 1_000_000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// Clamp a value into `[lo, hi]`.
pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    hi.min(lo.max(v))
}

/// Round to the nearest even integer, as the JS renderer does for dimensions.
pub fn even(n: f64) -> i64 {
    let v = (n / 2.0).round() * 2.0;
    v as i64
}

/// True when a command is on PATH.
pub fn has_binary(name: &str) -> bool {
    if name.contains('/') {
        return std::path::Path::new(name).exists();
    }
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(name);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

pub fn short_id() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = now ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    let alphabet = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = String::new();
    for _ in 0..10 {
        out.push(alphabet[(x % 36) as usize] as char);
        x /= 36;
    }
    out
}

/// Current time as ISO-8601 UTC (`2026-12-02T15:04:05.000Z`).
pub fn iso_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    iso_from_secs(secs)
}

pub fn iso_from_secs(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's civil_from_days algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Seconds preserved from an ISO-8601 timestamp, tolerating a trailing Z.
pub fn parse_iso_secs(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let y = num(0, 4)?;
    let mo = num(5, 7)?;
    let d = num(8, 10)?;
    let h = num(11, 13)?;
    let mi = num(14, 16)?;
    let se = num(17, 19)?;
    Some(days_from_civil(y, mo as u32, d as u32) * 86_400 + h * 3600 + mi * 60 + se)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parse a duration like `12`, `1.5`, `2s`, `1m30s`, `250ms`, `00:01:02.500`, or `1:02`.
pub fn parse_time(input: &str) -> Result<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(LogicError::invalid("empty time value"));
    }
    let (sign, mut s) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, trimmed),
    };
    s = s.trim();
    if s.contains(':') {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() > 3 {
            return Err(LogicError::invalid(format!("invalid time: {input}")));
        }
        let mut nums = Vec::with_capacity(3);
        for p in parts {
            let v: f64 = p
                .trim()
                .parse()
                .map_err(|_| LogicError::invalid(format!("invalid time: {input}")))?;
            if !v.is_finite() || v < 0.0 {
                return Err(LogicError::invalid(format!("invalid time: {input}")));
            }
            nums.push(v);
        }
        while nums.len() < 3 {
            nums.insert(0, 0.0);
        }
        return Ok(sign * (nums[0] * 3600.0 + nums[1] * 60.0 + nums[2]));
    }
    if let Some(total) = parse_time_units(s) {
        return Ok(sign * total);
    }
    let v: f64 = s
        .parse()
        .map_err(|_| LogicError::invalid(format!("invalid time: {input}")))?;
    if !v.is_finite() {
        return Err(LogicError::invalid(format!("invalid time: {input}")));
    }
    Ok(sign * v)
}

/// Sum time tokens such as `1m30s` or `250ms`; `None` when the text is not
/// entirely made of number+unit tokens.
fn parse_time_units(s: &str) -> Option<f64> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut total = 0.0;
    let mut tokens = 0;
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
        if i == start {
            return None;
        }
        let value: f64 = s[start..i].parse().ok()?;
        if i >= bytes.len() {
            return None;
        }
        let unit = bytes[i].to_ascii_lowercase();
        if unit == b'm' && i + 1 < bytes.len() && bytes[i + 1].to_ascii_lowercase() == b's' {
            total += value / 1000.0;
            i += 2;
        } else {
            total += match unit {
                b'h' => value * 3600.0,
                b'm' => value * 60.0,
                b's' => value,
                _ => return None,
            };
            i += 1;
        }
        tokens += 1;
    }
    if tokens == 0 {
        None
    } else {
        Some(total)
    }
}

/// Format seconds as `HH:MM:SS.mmm` (the JS `formatTime`).
pub fn fmt_time(sec: f64) -> String {
    if !sec.is_finite() {
        return "??:??:??.???".to_string();
    }
    let neg = sec < 0.0;
    let sec = sec.abs();
    let h = (sec / 3600.0).floor() as i64;
    let m = ((sec % 3600.0) / 60.0).floor() as i64;
    let s = (sec % 60.0).floor() as i64;
    let ms = ((sec - sec.floor()) * 1000.0).round() as i64;
    format!(
        "{}{:02}:{:02}:{:02}.{:03}",
        if neg { "-" } else { "" },
        h,
        m,
        s,
        ms
    )
}

/// Compact duration: `1:23` or `1:02:03` (the JS `formatDuration`).
pub fn format_duration(sec: f64) -> String {
    if !sec.is_finite() {
        return "--:--".to_string();
    }
    let neg = sec < 0.0;
    let sec = sec.abs();
    let h = (sec / 3600.0).floor() as i64;
    let m = ((sec % 3600.0) / 60.0).floor() as i64;
    let s = (sec % 60.0).floor() as i64;
    let body = if h > 0 {
        format!("{}:{:02}:{:02}", h, m, s)
    } else {
        format!("{}:{:02}", m, s)
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// Human-readable byte count (the JS `bytes`).
pub fn human_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Parse a value from the CLI: booleans, null, JSON, numbers or comma lists.
pub fn parse_value(input: &Json) -> Json {
    let s = match input {
        Json::Str(s) => s.trim().to_string(),
        _ => return input.clone(),
    };
    if s.eq_ignore_ascii_case("true") {
        return Json::Bool(true);
    }
    if s.eq_ignore_ascii_case("false") {
        return Json::Bool(false);
    }
    if s == "null" {
        return Json::Null;
    }
    if s.starts_with('[') || s.starts_with('{') {
        if let Ok(parsed) = parse(&s) {
            return parsed;
        }
        return Json::str(s);
    }
    if looks_number(&s) {
        return Json::num(s.parse().unwrap_or(0.0));
    }
    let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
    if parts.len() > 1 && parts.iter().all(|p| looks_number(p)) {
        return Json::Arr(
            parts
                .iter()
                .map(|p| Json::num(p.parse().unwrap_or(0.0)))
                .collect(),
        );
    }
    Json::str(s)
}

fn looks_number(s: &str) -> bool {
    let mut digits = 0;
    let mut dots = 0;
    for (i, ch) in s.chars().enumerate() {
        match ch {
            '-' if i == 0 => {}
            '.' => dots += 1,
            c if c.is_ascii_digit() => digits += 1,
            _ => return false,
        }
    }
    digits > 0 && dots <= 1
}

/// Parse a `WxH` frame size.
pub fn parse_dims(value: &str) -> Result<(f64, f64)> {
    let mut parts = value.split(['x', 'X', ':', '×']);
    let w = parts.next().unwrap_or("").trim();
    let h = parts.next().unwrap_or("").trim();
    if parts.next().is_some() {
        return Err(LogicError::invalid(format!(
            "invalid size \"{value}\" (expected WxH, e.g. 1920x1080)"
        )));
    }
    let width: f64 = w
        .parse()
        .map_err(|_| LogicError::invalid(format!("invalid size \"{value}\" (expected WxH)")))?;
    let height: f64 = h
        .parse()
        .map_err(|_| LogicError::invalid(format!("invalid size \"{value}\" (expected WxH)")))?;
    if width < 2.0 || height < 2.0 {
        return Err(LogicError::invalid("size must be at least 2x2"));
    }
    Ok((width, height))
}

/// Parse a human size (`512M`, `2G`, `1048576`) into bytes.
pub fn parse_size(s: &str) -> Result<u64> {
    let s = s.trim();
    if s.is_empty() {
        return Err(LogicError::invalid("empty size value"));
    }
    let lower = s.to_ascii_lowercase();
    let (num, mult) = match lower.chars().last().unwrap() {
        'k' => (&lower[..lower.len() - 1], 1024u64),
        'm' => (&lower[..lower.len() - 1], 1024 * 1024),
        'g' => (&lower[..lower.len() - 1], 1024 * 1024 * 1024),
        _ => (&lower[..], 1),
    };
    let v: f64 = num
        .parse()
        .map_err(|_| LogicError::invalid(format!("bad size \"{}\"", s)))?;
    if v <= 0.0 || !v.is_finite() {
        return Err(LogicError::invalid(format!("bad size \"{}\"", s)));
    }
    Ok((v * mult as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_roundtrip() {
        assert_eq!(iso_from_secs(0), "1970-01-01T00:00:00.000Z");
        let now = iso_now();
        let secs = parse_iso_secs(&now).unwrap();
        assert!((SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
            - secs)
            .abs()
            <= 2);
        assert_eq!(
            iso_from_secs(parse_iso_secs("2026-12-02T15:04:05.000Z").unwrap()),
            "2026-12-02T15:04:05.000Z"
        );
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("1:30").unwrap(), 90.0);
        assert_eq!(parse_time("00:01:02.5").unwrap(), 62.5);
        assert_eq!(parse_time("2.25").unwrap(), 2.25);
        assert_eq!(parse_time("2s").unwrap(), 2.0);
        assert_eq!(parse_time("1m30s").unwrap(), 90.0);
        assert_eq!(parse_time("250ms").unwrap(), 0.25);
        assert_eq!(parse_time("-1.5").unwrap(), -1.5);
        assert!(parse_time("x").is_err());
        assert!(parse_time("2x").is_err());
        assert_eq!(fmt_time(62.5), "00:01:02.500");
        assert_eq!(fmt_time(-2.25), "-00:00:02.250");
        assert_eq!(format_duration(65.0), "1:05");
        assert_eq!(format_duration(3725.0), "1:02:05");
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(2048), "2.0 KB");
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("512M").unwrap(), 512 * 1024 * 1024);
        assert_eq!(parse_size("1.5g").unwrap(), 1610612736);
        assert!(parse_size("0").is_err());
    }
}
