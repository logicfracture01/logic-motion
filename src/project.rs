//! Project file model: create/load/save, composition and layer lookup, validation.

use std::fs;
use std::path::{Path, PathBuf};

use crate::color::norm_fill;
use crate::json::{parse, Json};
use crate::util::{LogicError, Result};

pub const VERSION: i64 = 1;
pub const PROJECT_FILE: &str = "project.json";
pub const STATE_DIR: &str = ".logic-motion";

pub const LAYER_TYPES: &[&str] = &[
    "solid", "shape", "text", "image", "video", "precomp", "audio", "null", "adjustment",
    "camera", "particles",
];
pub const SHAPE_KINDS: &[&str] = &["rect", "ellipse", "polygon", "star", "line", "path"];
pub const MASK_KINDS: &[&str] = &["rect", "ellipse", "path"];
pub const MASK_MODES: &[&str] = &["add", "subtract", "intersect"];
pub const FITS: &[&str] = &["contain", "cover", "fill", "none"];
pub const PARTICLE_SHAPES: &[&str] = &["circle", "ellipse", "rect", "star"];
pub const TEXT_RANGE_UNITS: &[&str] = &["characters", "words", "lines"];
pub const BLENDS: &[&str] = &[
    "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge",
    "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation",
    "color", "luminosity",
];
pub const TEXT_ALIGNS: &[&str] = &["left", "center", "right"];
pub const TEXT_BASELINES: &[&str] = &["top", "middle", "bottom"];
pub const FONT_WEIGHTS: &[&str] = &[
    "normal", "bold", "100", "200", "300", "400", "500", "600", "700", "800", "900",
];

#[derive(Clone, Debug, Default)]
pub struct CreateOptions {
    pub name: Option<String>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub fps: Option<f64>,
    pub duration: Option<f64>,
    pub background: Option<Json>,
    pub comp_id: Option<String>,
    pub comp_name: Option<String>,
}

pub fn default_comp(id: &str, name: &str) -> Json {
    let mut c = Json::obj();
    c.set("id", Json::str(id))
        .set("name", Json::str(if name == "untitled" { "Main" } else { name }))
        .set("width", Json::num(1920.0))
        .set("height", Json::num(1080.0))
        .set("fps", Json::num(30.0))
        .set("duration", Json::num(10.0))
        .set("background", Json::str("#0b0b12"))
        .set("layers", Json::Arr(vec![]));
    c
}

pub fn default_project(name: &str) -> Json {
    let now = crate::util::iso_now();
    let mut settings = Json::obj();
    settings.set("jobs", Json::Int(0)).set("cache", Json::str(STATE_DIR));
    let mut p = Json::obj();
    p.set("version", Json::Int(VERSION))
        .set("name", Json::str(name))
        .set("created", Json::str(now.clone()))
        .set("modified", Json::str(now))
        .set("settings", settings)
        .set("comps", Json::Arr(vec![default_comp("main", name)]));
    p
}

#[derive(Clone, Debug)]
pub struct Project {
    pub file: PathBuf,
    pub dir: PathBuf,
    pub data: Json,
}

impl Project {
    pub fn create(dir: &Path, options: &CreateOptions) -> Result<Project> {
        fs::create_dir_all(dir).map_err(|e| LogicError::io(format!("cannot create directory: {e}")))?;
        let file = dir.join(PROJECT_FILE);
        if file.exists() {
            return Err(LogicError::new(
                "E_CONFLICT",
                format!("a project already exists: {}", file.display()),
            ));
        }
        let name = options
            .name
            .clone()
            .or_else(|| dir.file_name().map(|s| s.to_string_lossy().to_string()))
            .unwrap_or_else(|| "untitled".into());
        let mut data = default_project(&name);
        let comp = data
            .get_mut("comps")
            .and_then(Json::as_arr_mut)
            .and_then(|a| a.get_mut(0))
            .unwrap();
        if let Some(w) = options.width {
            comp.set("width", Json::num(w));
        }
        if let Some(h) = options.height {
            comp.set("height", Json::num(h));
        }
        if let Some(f) = options.fps {
            comp.set("fps", Json::num(f));
        }
        if let Some(d) = options.duration {
            comp.set("duration", Json::num(d));
        }
        if let Some(bg) = &options.background {
            comp.set("background", norm_fill(Some(bg), "#0b0b12")?);
        }
        if let Some(id) = &options.comp_id {
            comp.set("id", Json::str(id.clone()));
        }
        if let Some(cn) = &options.comp_name {
            comp.set("name", Json::str(cn.clone()));
        }
        let mut project = Project {
            file,
            dir: dir.to_path_buf(),
            data,
        };
        project.save()?;
        Ok(project)
    }

    pub fn load(file: &Path) -> Result<Project> {
        if !file.exists() {
            return Err(LogicError::not_found("no project here. Run: lm init [dir]"));
        }
        let raw = fs::read_to_string(file)
            .map_err(|e| LogicError::io(format!("cannot read project: {e}")))?;
        let data = parse(&raw).map_err(|e| {
            LogicError::invalid(format!(
                "{} is not valid JSON: {e}",
                file.file_name().unwrap_or_default().to_string_lossy()
            ))
        })?;
        validate_project(&data)?;
        let dir = file.parent().unwrap_or(Path::new(".")).to_path_buf();
        Ok(Project {
            file: file.to_path_buf(),
            dir,
            data,
        })
    }

    pub fn save(&mut self) -> Result<()> {
        if let Some(modified) = self.data.get_mut("modified") {
            *modified = Json::str(crate::util::iso_now());
        }
        validate_project(&self.data)?;
        let text = format!("{}\n", self.data.pretty());
        let tmp = self.file.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| LogicError::io(format!("cannot write project: {e}")))?;
        fs::rename(&tmp, &self.file)
            .map_err(|e| LogicError::io(format!("cannot replace project: {e}")))?;
        Ok(())
    }

    pub fn comps(&self) -> &Vec<Json> {
        self.data
            .get("comps")
            .and_then(Json::as_arr)
            .expect("validated project has comps")
    }

    pub fn comp(&self, id_or_name: &str) -> Result<&Json> {
        resolve_comp(&self.data, id_or_name)
    }

    pub fn comp_mut(&mut self, id_or_name: &str) -> Result<&mut Json> {
        let key = id_or_name.strip_prefix('#').unwrap_or(id_or_name);
        let comps = self
            .data
            .get_mut("comps")
            .and_then(Json::as_arr_mut)
            .ok_or_else(|| LogicError::invalid("project has no comps"))?;
        let idx = comps
            .iter()
            .position(|c| c.get("id").and_then(Json::as_str) == Some(key))
            .or_else(|| {
                comps
                    .iter()
                    .position(|c| c.get("name").and_then(Json::as_str) == Some(key))
            })
            .ok_or_else(|| LogicError::not_found(format!("composition not found: {id_or_name}")))?;
        Ok(&mut comps[idx])
    }

    pub fn resolve(&self, p: &str) -> PathBuf {
        let path = Path::new(p);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.dir.join(path)
        }
    }

    pub fn relativize(&self, p: &Path) -> String {
        let abs = if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(p)
        };
        match pathdiff(&self.dir, &abs) {
            Some(rel) => rel.to_string_lossy().to_string(),
            None => abs.to_string_lossy().to_string(),
        }
    }

    pub fn cache_dir(&self) -> PathBuf {
        let cache = self
            .data
            .get("settings")
            .and_then(|s| s.get("cache"))
            .and_then(Json::as_str)
            .unwrap_or(STATE_DIR);
        self.dir.join(cache)
    }

    pub fn settings(&mut self) -> &mut Json {
        if self.data.get("settings").is_none() {
            let mut s = Json::obj();
            s.set("jobs", Json::Int(0)).set("cache", Json::str(STATE_DIR));
            self.data.set("settings", s);
        }
        self.data.get_mut("settings").unwrap()
    }

    pub fn history_dir(&self) -> PathBuf {
        self.cache_dir().join("undo")
    }

    pub fn snapshot(&mut self, label: &str) -> Result<String> {
        let dir = self.history_dir();
        fs::create_dir_all(&dir)
            .map_err(|e| LogicError::io(format!("cannot create undo dir: {e}")))?;
        let mut files = json_files(&dir);
        let n = files.len() + 1;
        let safe: String = label
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .take(40)
            .collect();
        let safe = if safe.is_empty() { "edit".to_string() } else { safe };
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let name = format!("{n:04}-{millis}-{safe}.json");
        fs::write(dir.join(&name), self.data.pretty())
            .map_err(|e| LogicError::io(format!("cannot write snapshot: {e}")))?;
        files = json_files(&dir);
        while files.len() > 100 {
            let old = files.remove(0);
            let _ = fs::remove_file(dir.join(old));
        }
        Ok(name)
    }

    pub fn undo(&mut self) -> Result<String> {
        let dir = self.history_dir();
        let files = json_files(&dir);
        let last = files
            .last()
            .cloned()
            .ok_or_else(|| LogicError::new("E_CONFLICT", "nothing to undo"))?;
        let raw = fs::read_to_string(dir.join(&last))
            .map_err(|e| LogicError::io(format!("cannot read snapshot: {e}")))?;
        let data = parse(&raw).map_err(|e| LogicError::invalid(format!("bad snapshot: {e}")))?;
        validate_project(&data)?;
        fs::remove_file(dir.join(&last))
            .map_err(|e| LogicError::io(format!("cannot remove snapshot: {e}")))?;
        self.data = data;
        self.save()?;
        Ok(last)
    }
}

fn json_files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".json") {
                out.push(name);
            }
        }
    }
    out.sort();
    out
}

fn pathdiff(base: &Path, path: &Path) -> Option<PathBuf> {
    let base = base.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    path.strip_prefix(&base).ok().map(|p| p.to_path_buf())
}

pub fn resolve_comp<'a>(data: &'a Json, id_or_name: &str) -> Result<&'a Json> {
    let comps = data
        .get("comps")
        .and_then(Json::as_arr)
        .filter(|c| !c.is_empty())
        .ok_or_else(|| LogicError::invalid("project has no compositions"))?;
    if id_or_name.is_empty() {
        return Ok(&comps[0]);
    }
    let raw = id_or_name.strip_prefix('#').unwrap_or(id_or_name);
    comps
        .iter()
        .find(|c| c.get("id").and_then(Json::as_str) == Some(raw))
        .or_else(|| {
            comps.iter().find(|c| {
                c.get("name")
                    .and_then(Json::as_str)
                    .map(|n| n.eq_ignore_ascii_case(raw))
                    .unwrap_or(false)
            })
        })
        .ok_or_else(|| {
            let ids: Vec<&str> = comps
                .iter()
                .filter_map(|c| c.get("id").and_then(Json::as_str))
                .collect();
            LogicError::not_found(format!(
                "no composition \"{id_or_name}\". Compositions: {}",
                ids.join(", ")
            ))
        })
}

pub fn resolve_layer<'a>(comp: &'a Json, id_or_name: &str) -> Result<&'a Json> {
    let layers = comp
        .get("layers")
        .and_then(Json::as_arr)
        .filter(|l| !l.is_empty())
        .ok_or_else(|| {
            let id = comp.get("id").and_then(Json::as_str).unwrap_or("");
            LogicError::invalid(format!("composition \"{id}\" has no layers"))
        })?;
    let raw = id_or_name.strip_prefix('#').unwrap_or(id_or_name);
    if let Some(l) = layers
        .iter()
        .find(|l| l.get("id").and_then(Json::as_str) == Some(raw))
    {
        return Ok(l);
    }
    if let Some(l) = layers.iter().find(|l| {
        l.get("name")
            .and_then(Json::as_str)
            .map(|n| n.eq_ignore_ascii_case(raw))
            .unwrap_or(false)
    }) {
        return Ok(l);
    }
    if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(index) = raw.parse::<usize>() {
            if index >= 1 && index <= layers.len() {
                return Ok(&layers[index - 1]);
            }
        }
    }
    let listed: Vec<String> = layers
        .iter()
        .enumerate()
        .map(|(i, l)| format!("{}:{}", i + 1, l.get("id").and_then(Json::as_str).unwrap_or("")))
        .collect();
    Err(LogicError::not_found(format!(
        "no layer \"{id_or_name}\". Layers: {}",
        listed.join(", ")
    )))
}

pub fn layer_index(comp: &Json, layer: &Json) -> Option<usize> {
    let id = layer.get("id")?;
    comp.get("layers")?
        .as_arr()?
        .iter()
        .position(|l| l.get("id") == Some(id))
}

pub fn comp_duration(comp: &Json) -> f64 {
    let declared = comp.get("duration").and_then(Json::as_f64).unwrap_or(0.0);
    let last = comp
        .get("layers")
        .and_then(Json::as_arr)
        .map(|ls| {
            ls.iter()
                .filter_map(|l| {
                    let start = l.get("start").and_then(Json::as_f64).unwrap_or(0.0);
                    let dur = l.get("duration").and_then(Json::as_f64).unwrap_or(0.0);
                    if l.get("type").and_then(Json::as_str) == Some("audio") && dur == 0.0 {
                        None
                    } else {
                        Some(start + dur)
                    }
                })
                .fold(0.0f64, f64::max)
        })
        .unwrap_or(0.0);
    declared.max(last)
}

pub fn layer_end(layer: &Json) -> f64 {
    let start = layer.get("start").and_then(Json::as_f64).unwrap_or(0.0);
    let dur = layer.get("duration").and_then(Json::as_f64).unwrap_or(0.0);
    start + dur
}

pub fn has_visual(layer: &Json) -> bool {
    !matches!(
        layer.get("type").and_then(Json::as_str),
        Some("audio") | Some("null")
    )
}

pub fn validate_project(data: &Json) -> Result<()> {
    if !matches!(data, Json::Obj(_)) {
        return Err(LogicError::invalid("project must be a JSON object"));
    }
    let version = data
        .get("version")
        .and_then(Json::as_i64)
        .ok_or_else(|| LogicError::invalid("project.version must be a number"))?;
    if version != VERSION {
        return Err(LogicError::invalid(format!(
            "unsupported project version {version} (this build reads version {VERSION})"
        )));
    }
    if let Some(name) = data.get("name") {
        if name.as_str().is_none() {
            return Err(LogicError::invalid("project.name must be a string"));
        }
    }
    let comps = data
        .get("comps")
        .and_then(Json::as_arr)
        .ok_or_else(|| LogicError::invalid("project.comps must be an array"))?;
    if comps.is_empty() {
        return Err(LogicError::invalid("project needs at least one composition"));
    }
    let mut ids = std::collections::HashSet::new();
    for comp in comps {
        let id = comp
            .get("id")
            .and_then(Json::as_str)
            .ok_or_else(|| LogicError::invalid("composition.id must be a string"))?;
        if !ids.insert(id.to_string()) {
            return Err(LogicError::invalid(format!("duplicate composition id: {id}")));
        }
        validate_comp(comp)?;
    }
    Ok(())
}

fn positive(comp: &Json, key: &str) -> Result<f64> {
    let v = comp
        .get(key)
        .and_then(Json::as_f64)
        .ok_or_else(|| LogicError::invalid(format!("composition.{key} must be a number")))?;
    if v <= 0.0 || !v.is_finite() {
        return Err(LogicError::invalid(format!("composition.{key} must be positive")));
    }
    Ok(v)
}

fn validate_comp(comp: &Json) -> Result<()> {
    for key in ["width", "height", "fps", "duration"] {
        positive(comp, key)?;
    }
    if comp
        .get("name")
        .map(|v| v.as_str().is_none())
        .unwrap_or(false)
    {
        return Err(LogicError::invalid("composition.name must be a string"));
    }
    let width = comp.get("width").and_then(Json::as_f64).unwrap_or(0.0);
    let height = comp.get("height").and_then(Json::as_f64).unwrap_or(0.0);
    if width < 2.0 || height < 2.0 {
        return Err(LogicError::invalid("size must be at least 2x2"));
    }
    if let Some(bg) = comp.get("background") {
        crate::color::norm_fill(Some(bg), "#000000")?;
    }
    if let Some(effects) = comp.get("effects") {
        let list = effects
            .as_arr()
            .ok_or_else(|| LogicError::invalid("composition.effects must be an array"))?;
        for fx in list {
            let ty = fx.get("type").and_then(Json::as_str).unwrap_or("");
            if crate::effects::effect_def(ty).is_none() {
                return Err(LogicError::invalid(format!("unknown effect \"{ty}\"")));
            }
        }
    }
    for key in ["vignette", "grain"] {
        if let Some(v) = comp.get(key) {
            if !matches!(v, Json::Bool(_) | Json::Obj(_) | Json::Null) {
                return Err(LogicError::invalid(format!(
                    "composition.{key} must be true/false or an object"
                )));
            }
        }
    }
    if let Some(v) = comp.get("posterizeTime") {
        if !v.is_null() && !(v.as_f64().unwrap_or(0.0) > 0.0) {
            return Err(LogicError::invalid("composition.posterizeTime must be > 0 or null"));
        }
    }
    if let Some(markers) = comp.get("markers") {
        let list = markers
            .as_arr()
            .ok_or_else(|| LogicError::invalid("composition.markers must be an array"))?;
        crate::layers::normalize_markers(list, "composition.markers")?;
    }
    let layers = comp
        .get("layers")
        .and_then(Json::as_arr)
        .ok_or_else(|| LogicError::invalid("composition.layers must be an array"))?;
    let mut ids = std::collections::HashSet::new();
    for layer in layers {
        let id = layer
            .get("id")
            .and_then(Json::as_str)
            .ok_or_else(|| LogicError::invalid("layer.id must be a string"))?;
        if !ids.insert(id.to_string()) {
            return Err(LogicError::invalid(format!("duplicate layer id: {id}")));
        }
        let ty = layer
            .get("type")
            .and_then(Json::as_str)
            .ok_or_else(|| LogicError::invalid("layer.type must be a string"))?;
        if !LAYER_TYPES.contains(&ty) {
            return Err(LogicError::invalid(format!("unknown type \"{ty}\"")));
        }
        if let Some(start) = layer.get("start") {
            if start.as_f64().is_none() {
                return Err(LogicError::invalid("layer.start must be a number"));
            }
        }
        if let Some(dur) = layer.get("duration") {
            if dur.as_f64().is_none() {
                return Err(LogicError::invalid("layer.duration must be a number"));
            }
        }
        if let Some(blend) = layer.get("blend").and_then(Json::as_str) {
            if !BLENDS.contains(&blend) {
                return Err(LogicError::invalid(format!("unknown blend mode: {blend}")));
            }
        }
    }
    // Precomp references are resolved during scene building; validation here
    // only checks the local shape so a project can be edited incrementally.
    for layer in layers {
        if layer.get("type").and_then(Json::as_str) == Some("precomp") {
            if layer
                .get("precomp")
                .and_then(|p| p.get("comp"))
                .and_then(Json::as_str)
                .is_none()
            {
                return Err(LogicError::invalid("precomp layer needs precomp.comp"));
            }
        }
    }
    // parent, matte and duck references must resolve inside this comp.
    let ids: std::collections::HashSet<&str> = layers
        .iter()
        .filter_map(|l| l.get("id").and_then(Json::as_str))
        .collect();
    for layer in layers {
        let id = layer.get("id").and_then(Json::as_str).unwrap_or("");
        if let Some(parent) = layer.get("parent").filter(|p| !p.is_null()) {
            let parent = parent
                .as_str()
                .ok_or_else(|| LogicError::invalid("layer parent must be a layer id or null"))?;
            if !ids.contains(parent) {
                return Err(LogicError::invalid(format!(
                    "layer {id}: parent \"{parent}\" does not exist"
                )));
            }
        }
        if let Some(matte) = layer.get("matte").filter(|m| !m.is_null()) {
            let source = matte
                .get("source")
                .and_then(Json::as_str)
                .ok_or_else(|| LogicError::invalid("matte needs a source layer id"))?;
            if !ids.contains(source) {
                return Err(LogicError::invalid(format!(
                    "layer {id}: matte source \"{source}\" does not exist"
                )));
            }
            if source == id {
                return Err(LogicError::invalid(format!("layer {id}: cannot use itself as a matte")));
            }
            let mode = matte.get("mode").and_then(Json::as_str).unwrap_or("alpha");
            if mode != "alpha" && mode != "luma" {
                return Err(LogicError::invalid("matte mode must be \"alpha\" or \"luma\""));
            }
        }
        if let Some(duck) = layer.get("audio").and_then(|a| a.get("duck")) {
            let source = duck.get("source").and_then(Json::as_str).unwrap_or("");
            let found = layers.iter().find(|l| {
                l.get("id").and_then(Json::as_str) == Some(source)
                    || l.get("name").and_then(Json::as_str) == Some(source)
            });
            let Some(found) = found else {
                return Err(LogicError::invalid(format!(
                    "layer {id}: ducking source \"{source}\" does not exist"
                )));
            };
            if found.get("id").and_then(Json::as_str) == Some(id) {
                return Err(LogicError::invalid(format!("layer {id}: cannot duck itself")));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn temp(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("lmrs-{name}-{}", crate::util::short_id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn create_and_load() {
        let dir = temp("create");
        let opts = CreateOptions {
            name: Some("Demo".into()),
            width: Some(640.0),
            height: Some(360.0),
            fps: Some(12.0),
            duration: Some(2.0),
            ..Default::default()
        };
        let mut p = Project::create(&dir, &opts).unwrap();
        assert_eq!(p.comp("main").unwrap().get("width").unwrap().as_f64(), Some(640.0));
        p.save().unwrap();
        let loaded = Project::load(&dir.join(PROJECT_FILE)).unwrap();
        assert_eq!(loaded.data.get("name").unwrap().as_str(), Some("Demo"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_id_name_and_index() {
        let mut comp = default_comp("main", "Main");
        comp.set(
            "layers",
            Json::Arr(vec![{
                let mut l = Json::obj();
                l.set("id", Json::str("l_abc")).set("name", Json::str("Title"));
                l
            }]),
        );
        let mut root = Json::obj();
        root.set("comps", Json::Arr(vec![comp]));
        let c = resolve_comp(&root, "Main").unwrap();
        assert_eq!(resolve_layer(c, "l_abc").unwrap().get("name").unwrap().as_str(), Some("Title"));
        assert_eq!(resolve_layer(c, "Title").unwrap().get("id").unwrap().as_str(), Some("l_abc"));
        assert_eq!(resolve_layer(c, "1").unwrap().get("id").unwrap().as_str(), Some("l_abc"));
    }

    #[test]
    fn rejects_duplicate_ids() {
        let mut data = default_project("x");
        let comp = data.get_mut("comps").unwrap().as_arr_mut().unwrap().get_mut(0).unwrap();
        comp.set(
            "layers",
            Json::Arr(vec![
                {
                    let mut l = Json::obj();
                    l.set("id", Json::str("same")).set("type", Json::str("null"));
                    l
                },
                {
                    let mut l = Json::obj();
                    l.set("id", Json::str("same")).set("type", Json::str("null"));
                    l
                },
            ]),
        );
        assert!(validate_project(&data).is_err());
    }
}
