//! Font discovery and a project fontconfig (counterpart of `fonts.js`).

use std::fs;
use std::path::{Path, PathBuf};

use crate::project::Project;

pub fn font_dirs(project: Option<&Project>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |dir: PathBuf| {
        if !dirs.contains(&dir) && dir.exists() {
            dirs.push(dir);
        }
    };
    if let Ok(extra) = std::env::var("LOGIC_MOTION_FONTS") {
        for part in extra.split(':') {
            if !part.trim().is_empty() {
                add(PathBuf::from(part.trim()));
            }
        }
    }
    if let Some(project) = project {
        add(project.dir.join("fonts"));
        add(project.dir.join("assets").join("fonts"));
    }
    let prefix = std::env::var("PREFIX")
        .unwrap_or_else(|_| "/data/data/com.termux/files/usr".into());
    add(Path::new(&prefix).join("share").join("fonts"));
    add(PathBuf::from("/system/fonts"));
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        add(home.join(".fonts"));
        add(home.join(".local").join("share").join("fonts"));
    }
    dirs
}

fn find_conf_dir() -> Option<PathBuf> {
    let prefix = std::env::var("PREFIX")
        .unwrap_or_else(|_| "/data/data/com.termux/files/usr".into());
    let candidates = [
        Path::new(&prefix).join("etc").join("fonts").join("conf.d"),
        PathBuf::from("/etc/fonts/conf.d"),
        PathBuf::from("/usr/share/fontconfig/conf.avail"),
    ];
    candidates.into_iter().find(|d| d.exists())
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Build (and write) a fontconfig file that includes the project's font folders.
pub fn ensure_font_config(project: &Project) -> PathBuf {
    let dir = project.cache_dir().join("fontconfig");
    let _ = fs::create_dir_all(&dir);
    let conf = dir.join("fonts.conf");
    let cache = dir.join("cache");
    let _ = fs::create_dir_all(&cache);
    let dirs = font_dirs(Some(project));
    let conf_dir = find_conf_dir();
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n");
    for d in &dirs {
        xml.push_str(&format!("  <dir>{}</dir>\n", escape_xml(&d.to_string_lossy())));
    }
    xml.push_str(&format!(
        "  <cachedir>{}</cachedir>\n",
        escape_xml(&cache.to_string_lossy())
    ));
    if let Some(conf_dir) = conf_dir {
        xml.push_str(&format!(
            "  <include ignore_missing=\"yes\">{}</include>\n",
            escape_xml(&conf_dir.to_string_lossy())
        ));
    }
    xml.push_str("</fontconfig>\n");
    let current = fs::read_to_string(&conf).unwrap_or_default();
    if current != xml {
        let _ = fs::write(&conf, xml);
    }
    conf
}

fn is_font(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("ttf") | Some("otf") | Some("ttc")
    )
}

fn list_files(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth < 2 {
            out.extend(list_files(&path, depth + 1));
        } else if path.is_file() && is_font(&path) {
            out.push(path);
        }
    }
    out
}

fn be16(buf: &[u8], at: usize) -> Option<u16> {
    let b = buf.get(at..at + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn be32(buf: &[u8], at: usize) -> Option<u32> {
    let b = buf.get(at..at + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Read the family and style from a TTF/OTF/TTC.
pub fn read_font_name(file: &Path) -> Result<(String, String), String> {
    let buf = fs::read(file).map_err(|e| e.to_string())?;
    if buf.len() < 12 {
        return Err("not a font".into());
    }
    let mut base = 0usize;
    if &buf[0..4] == b"ttcf" {
        if buf.len() < 16 {
            return Err("bad TTC".into());
        }
        base = be32(&buf, 12).ok_or("bad TTC")? as usize;
    }
    let num_tables = be16(&buf, base + 4).ok_or("bad font")?;
    let mut name_offset: Option<usize> = None;
    for i in 0..num_tables as usize {
        let rec = base + 12 + i * 16;
        if rec + 16 > buf.len() {
            break;
        }
        if &buf[rec..rec + 4] == b"name" {
            name_offset = Some(be32(&buf, rec + 8).ok_or("bad name table")? as usize);
            break;
        }
    }
    let name_offset = name_offset.ok_or("no name table")?;
    let count = be16(&buf, name_offset + 2).ok_or("bad name table")?;
    let string_offset = be16(&buf, name_offset + 4).ok_or("bad name table")? as usize;
    let mut records: Vec<(u16, String, i32)> = Vec::new();
    for i in 0..count as usize {
        let rec = name_offset + 6 + i * 12;
        if rec + 12 > buf.len() {
            break;
        }
        let platform = be16(&buf, rec).unwrap_or(0);
        let language = be16(&buf, rec + 4).unwrap_or(0);
        let name_id = be16(&buf, rec + 6).unwrap_or(0);
        let length = be16(&buf, rec + 8).unwrap_or(0) as usize;
        let offset = be16(&buf, rec + 10).unwrap_or(0) as usize;
        if name_id != 1 && name_id != 2 {
            continue;
        }
        let start = name_offset + string_offset + offset;
        let Some(raw) = buf.get(start..start + length) else {
            continue;
        };
        let value = if platform == 3 || platform == 0 {
            let mut units = Vec::new();
            let mut j = 0;
            while j + 1 < raw.len() {
                units.push(u16::from_be_bytes([raw[j], raw[j + 1]]));
                j += 2;
            }
            String::from_utf16_lossy(&units)
        } else {
            String::from_utf8_lossy(raw).to_string()
        };
        let value = value.replace('\u{0000}', "").trim().to_string();
        if value.is_empty() {
            continue;
        }
        let score = if platform == 3 { 10 } else { 5 } + if language == 0x409 { 4 } else { 0 };
        records.push((name_id, value, score));
    }
    let best = |id: u16| -> Option<String> {
        let mut matches: Vec<&(u16, String, i32)> =
            records.iter().filter(|r| r.0 == id).collect();
        matches.sort_by(|a, b| b.2.cmp(&a.2));
        matches.first().map(|r| r.1.clone())
    };
    let family = best(1).unwrap_or_else(|| {
        file.file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    });
    let style = best(2).unwrap_or_else(|| "Regular".to_string());
    Ok((family, style))
}

pub struct FontRecord {
    pub family: String,
    pub style: String,
    pub file: PathBuf,
}

pub fn scan_fonts(project: Option<&Project>) -> Vec<FontRecord> {
    let mut seen: Vec<(String, String, PathBuf)> = Vec::new();
    for dir in font_dirs(project) {
        for file in list_files(&dir, 0) {
            let Ok((family, style)) = read_font_name(&file) else {
                continue;
            };
            let id = format!("{family}\u{0}{style}");
            if !seen.iter().any(|(f, s, _)| format!("{f}\u{0}{s}") == id) {
                seen.push((family, style, file));
            }
        }
    }
    let mut out: Vec<FontRecord> = seen
        .into_iter()
        .map(|(family, style, file)| FontRecord {
            family,
            style,
            file,
        })
        .collect();
    out.sort_by(|a, b| {
        a.family
            .to_lowercase()
            .cmp(&b.family.to_lowercase())
            .then(a.style.cmp(&b.style))
    });
    out
}

pub fn font_families(project: Option<&Project>) -> Vec<String> {
    let mut families: Vec<String> = scan_fonts(project)
        .into_iter()
        .map(|f| f.family)
        .collect();
    families.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    families.dedup();
    families
}
