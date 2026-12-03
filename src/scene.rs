//! SVG scene builder — the Rust counterpart of `src/scene.js`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::anim::sample_property;
use crate::color::norm_fill;
use crate::easing::{easing_for, random_seeded};
use crate::effects::{
    build_color_matrix, effect_defaults, effect_def, hex_rgb, is_identity, EffectKind,
};
use crate::json::Json;
use crate::project::{resolve_comp, Project};
use crate::util::{clamp, round_n, LogicError, Result};

static NULL_JSON: Json = Json::Null;

fn jget<'a>(v: &'a Json, key: &str) -> &'a Json {
    v.get(key).unwrap_or(&NULL_JSON)
}

fn jnum(v: &Json, default: f64) -> f64 {
    v.as_f64().unwrap_or(default)
}

fn jstr(v: &Json, default: &str) -> String {
    v.as_str().map(|s| s.to_string()).unwrap_or_else(|| default.to_string())
}

fn jbool(v: &Json, default: bool) -> bool {
    v.as_bool().unwrap_or(default)
}

fn truthy(v: &Json) -> bool {
    match v {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Num(n) => *n != 0.0,
        Json::Int(i) => *i != 0,
        Json::Str(s) => !s.is_empty(),
        Json::Arr(a) => !a.is_empty(),
        Json::Obj(_) => true,
    }
}

fn fmt_num(n: f64) -> String {
    if n == 0.0 {
        "0".to_string()
    } else {
        format!("{n}")
    }
}

fn r(n: f64, digits: i32) -> String {
    fmt_num(round_n(n, digits))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/* ---------------- 2D matrices ---------------- */

const IDENTITY6: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn mul6(m1: &[f64; 6], m2: &[f64; 6]) -> [f64; 6] {
    [
        m1[0] * m2[0] + m1[2] * m2[1],
        m1[1] * m2[0] + m1[3] * m2[1],
        m1[0] * m2[2] + m1[2] * m2[3],
        m1[1] * m2[2] + m1[3] * m2[3],
        m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
        m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
    ]
}

fn matrix_for(position: [f64; 2], scale: [f64; 2], rotation: f64) -> [f64; 6] {
    let rad = rotation * std::f64::consts::PI / 180.0;
    let (sin, cos) = rad.sin_cos();
    [
        scale[0] * cos,
        scale[0] * sin,
        -scale[1] * sin,
        scale[1] * cos,
        position[0],
        position[1],
    ]
}

fn matrix_attr(m: &[f64; 6]) -> String {
    let parts: Vec<String> = m.iter().map(|n| r(*n, 5)).collect();
    format!("matrix({})", parts.join(" "))
}

/* ---------------- assets ---------------- */

#[derive(Clone, Debug, Default)]
pub struct SceneAsset {
    pub kind: String,
    pub path: Option<PathBuf>,
    pub dir: Option<PathBuf>,
    pub count: i64,
}

pub type Assets = HashMap<String, SceneAsset>;

pub fn asset_key(comp: &Json, layer: &Json) -> String {
    format!(
        "{}:{}",
        jstr(jget(comp, "id"), ""),
        jstr(jget(layer, "id"), "")
    )
}

pub fn frame_file(asset: &SceneAsset, index: i64) -> PathBuf {
    if asset.kind == "single" {
        return asset.path.clone().unwrap_or_default();
    }
    let i = index.max(0).min((asset.count - 1).max(0));
    asset
        .dir
        .clone()
        .unwrap_or_default()
        .join(format!("f{i:06}.png"))
}

/* ---------------- scene ---------------- */

#[derive(Clone, Copy, Debug)]
struct Camera {
    x: f64,
    y: f64,
    z: f64,
    zoom: f64,
    focus: f64,
    aperture: f64,
    roll: f64,
}

#[derive(Clone, Copy, Debug)]
struct MotionBlur {
    shutter: f64,
    samples: i64,
}

struct Ctx {
    depth: usize,
    stack: Vec<String>,
    camera: Option<Camera>,
    world_cache: HashMap<String, [f64; 6]>,
    depth_cache: HashMap<String, f64>,
}

pub struct Scene {
    data: Json,
    assets: Assets,
    root: PathBuf,
    frame_index: i64,
    fps: f64,
    uid: u64,
    defs: Vec<String>,
    alpha_matte_filter: Option<String>,
}

impl Scene {
    pub fn new(project: &Project, assets: Assets, frame_index: i64, fps: f64) -> Scene {
        Scene {
            data: project.data.clone(),
            assets,
            root: project.dir.clone(),
            frame_index,
            fps,
            uid: 0,
            defs: Vec::new(),
            alpha_matte_filter: None,
        }
    }

    fn next_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}{}", self.uid);
        self.uid += 1;
        id
    }

    fn layer_time(&self, layer: &Json, t: f64, comp: &Json) -> f64 {
        let fps = jnum(jget(layer, "posterizeTime"), 0.0);
        let fps = if fps > 0.0 {
            fps
        } else {
            jnum(jget(comp, "posterizeTime"), 0.0)
        };
        if !(fps > 0.0) {
            return t;
        }
        (t * fps + 1e-6).floor() / fps
    }

    fn sample(&self, layer: &Json, path: &str, t: f64, comp: &Json) -> Result<Option<Json>> {
        let time = self.layer_time(layer, t, comp);
        sample_property(layer, path, time, comp)
    }

    fn sample_num(&self, layer: &Json, path: &str, t: f64, comp: &Json) -> Result<Option<f64>> {
        Ok(self.sample(layer, path, t, comp)?.and_then(|v| v.as_f64()))
    }

    fn sample_vec2(
        &self,
        layer: &Json,
        path: &str,
        t: f64,
        comp: &Json,
        fallback: [f64; 2],
    ) -> Result<[f64; 2]> {
        let v = self.sample(layer, path, t, comp)?;
        Ok(v.as_ref()
            .and_then(|v| v.as_arr())
            .map(|a| {
                [
                    a.first().and_then(Json::as_f64).unwrap_or(fallback[0]),
                    a.get(1).and_then(Json::as_f64).unwrap_or(fallback[1]),
                ]
            })
            .unwrap_or(fallback))
    }

    /* ---------------- depth / world ---------------- */

    fn depth_for(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        depth_cache: &mut HashMap<String, f64>,
        computing: &mut HashSet<String>,
    ) -> Result<f64> {
        let id = jstr(jget(layer, "id"), "");
        if let Some(z) = depth_cache.get(&id) {
            return Ok(*z);
        }
        if computing.contains(&id) {
            return Err(LogicError::invalid(format!("parent cycle at layer {id}")));
        }
        computing.insert(id.clone());
        let own = self
            .sample_num(layer, "transform.z", t, comp)?
            .unwrap_or(0.0);
        let parent_id = jget(layer, "parent").as_str().unwrap_or("");
        let parent = comp
            .get("layers")
            .and_then(Json::as_arr)
            .and_then(|ls| {
                ls.iter().find(|l| {
                    l.get("id").and_then(Json::as_str) == Some(parent_id) && !parent_id.is_empty()
                })
            })
            .cloned();
        let z = match parent {
            Some(p) => own + self.depth_for(comp, &p, t, depth_cache, computing)?,
            None => own,
        };
        computing.remove(&id);
        depth_cache.insert(id, z);
        Ok(z)
    }

    fn world_for(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        ctx: &mut Ctx,
    ) -> Result<[f64; 6]> {
        let base = self.local_world(comp, layer, t, &mut ctx.world_cache, &mut HashSet::new())?;
        if let Some(camera) = ctx.camera {
            let depth = self.depth_for(comp, layer, t, &mut ctx.depth_cache, &mut HashSet::new())?;
            Ok(mul6(&self.camera_matrix(&camera, depth, comp), &base))
        } else {
            Ok(base)
        }
    }

    fn local_world(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        world_cache: &mut HashMap<String, [f64; 6]>,
        computing: &mut HashSet<String>,
    ) -> Result<[f64; 6]> {
        let id = jstr(jget(layer, "id"), "");
        if let Some(m) = world_cache.get(&id) {
            return Ok(*m);
        }
        if computing.contains(&id) {
            return Err(LogicError::invalid(format!("parent cycle at layer {id}")));
        }
        computing.insert(id.clone());
        let position = self.sample_vec2(layer, "transform.position", t, comp, [0.0, 0.0])?;
        let scale = self.sample_vec2(layer, "transform.scale", t, comp, [1.0, 1.0])?;
        let rotation = self
            .sample_num(layer, "transform.rotation", t, comp)?
            .unwrap_or(0.0);
        let local = matrix_for(position, scale, rotation);
        let parent_id = jget(layer, "parent").as_str().unwrap_or("");
        let parent = comp
            .get("layers")
            .and_then(Json::as_arr)
            .and_then(|ls| {
                ls.iter().find(|l| {
                    l.get("id").and_then(Json::as_str) == Some(parent_id) && !parent_id.is_empty()
                })
            })
            .cloned();
        let world = match parent {
            Some(p) => {
                let parent_world = self.local_world(comp, &p, t, world_cache, computing)?;
                mul6(&parent_world, &local)
            }
            None => local,
        };
        computing.remove(&id);
        world_cache.insert(id, world);
        Ok(world)
    }

    fn default_camera(comp: &Json) -> Camera {
        let w = jnum(jget(comp, "width"), 0.0);
        let h = jnum(jget(comp, "height"), 0.0);
        Camera {
            x: w / 2.0,
            y: h / 2.0,
            z: 1000.0,
            zoom: 1000.0,
            focus: 1000.0,
            aperture: 0.0,
            roll: 0.0,
        }
    }

    fn camera_for(&self, comp: &Json, t: f64) -> Result<Option<Camera>> {
        let Some(layers) = comp.get("layers").and_then(Json::as_arr) else {
            return Ok(None);
        };
        let found = layers.iter().find(|l| {
            l.get("type").and_then(Json::as_str) == Some("camera")
                && l.get("enabled").and_then(Json::as_bool).unwrap_or(true)
                && t >= jnum(jget(l, "start"), 0.0) - 1e-9
                && t <= jnum(jget(l, "start"), 0.0) + jnum(jget(l, "duration"), 0.0) + 1e-9
        });
        let Some(layer) = found else {
            return Ok(None);
        };
        let w = jnum(jget(comp, "width"), 0.0);
        let h = jnum(jget(comp, "height"), 0.0);
        let position = self.sample_vec2(layer, "transform.position", t, comp, [w / 2.0, h / 2.0])?;
        let z = self.sample_num(layer, "transform.z", t, comp)?.unwrap_or(1000.0);
        let zoom = self.sample_num(layer, "camera.zoom", t, comp)?.unwrap_or(1000.0);
        let focus = self.sample_num(layer, "camera.focus", t, comp)?.unwrap_or(1000.0);
        let aperture = self.sample_num(layer, "camera.aperture", t, comp)?.unwrap_or(0.0);
        let roll = self.sample_num(layer, "transform.rotation", t, comp)?.unwrap_or(0.0);
        Ok(Some(Camera {
            x: position[0],
            y: position[1],
            z: if z.is_finite() { z } else { 1000.0 },
            zoom: if zoom > 0.0 { zoom } else { 1000.0 },
            focus: if focus > 0.0 { focus } else { 1000.0 },
            aperture: if aperture > 0.0 { aperture } else { 0.0 },
            roll,
        }))
    }

    fn camera_matrix(&self, camera: &Camera, depth: f64, comp: &Json) -> [f64; 6] {
        let d = (camera.z - depth).max(1.0);
        let s = camera.zoom / d;
        let rad = camera.roll * std::f64::consts::PI / 180.0;
        let (sin, cos) = rad.sin_cos();
        [
            s * cos,
            s * sin,
            -s * sin,
            s * cos,
            jnum(jget(comp, "width"), 0.0) / 2.0 + (-s * cos * camera.x + s * sin * camera.y),
            jnum(jget(comp, "height"), 0.0) / 2.0 + (-s * sin * camera.x - s * cos * camera.y),
        ]
    }

    fn motion_blur_for(layer: &Json) -> Option<MotionBlur> {
        let m = layer.get("motionBlur")?;
        if m.as_bool() == Some(true) {
            return Some(MotionBlur {
                shutter: 0.5,
                samples: 5,
            });
        }
        if m.as_bool() == Some(false) || m.get("enabled").and_then(Json::as_bool) == Some(false) {
            return None;
        }
        let samples = (jnum(jget(m, "samples"), 5.0).round()) as i64;
        if !(samples >= 2) || samples > 16 {
            return None;
        }
        Some(MotionBlur {
            shutter: jnum(jget(m, "shutter"), 0.5),
            samples,
        })
    }

    fn is_visual(layer: &Json) -> bool {
        !matches!(
            jget(layer, "type").as_str(),
            Some("audio") | Some("camera") | Some("null") | Some("adjustment")
        )
    }

    /* ---------------- build ---------------- */

    pub fn build(&mut self, comp: &Json, t: f64, depth: usize, stack: &[String]) -> Result<String> {
        let comp_id = jstr(jget(comp, "id"), "");
        if depth > 8 {
            return Err(LogicError::invalid("composition nesting is too deep"));
        }
        if stack.contains(&comp_id) {
            let mut chain: Vec<String> = stack.to_vec();
            chain.push(comp_id.clone());
            return Err(LogicError::invalid(format!(
                "composition cycle: {}",
                chain.join(" -> ")
            )));
        }

        let w = jnum(jget(comp, "width"), 1920.0);
        let h = jnum(jget(comp, "height"), 1080.0);
        let mut body: Vec<String> = Vec::new();

        let bg = comp
            .get("background")
            .cloned()
            .unwrap_or(Json::str("#000000"));
        let bg_id = self.paint(&bg, &format!("{comp_id}_bg"))?;
        body.push(format!(
            "<rect width=\"{}\" height=\"{}\" fill=\"{}\" />",
            r(w, 3),
            r(h, 3),
            bg_id
        ));

        let layers_list: Vec<Json> = comp
            .get("layers")
            .and_then(Json::as_arr)
            .cloned()
            .unwrap_or_default();

        let mut matte_sources: HashSet<String> = HashSet::new();
        for l in &layers_list {
            if jget(l, "enabled").as_bool() != Some(false) {
                if let Some(src) = l.get("matte").and_then(|m| m.get("source")).and_then(Json::as_str) {
                    matte_sources.insert(src.to_string());
                }
            }
        }

        let any_solo = layers_list
            .iter()
            .any(|l| jget(l, "solo").as_bool() == Some(true) && Self::is_visual(l));

        let mut depth_cache = HashMap::new();
        let mut any_depth = false;
        for l in &layers_list {
            if jget(l, "type").as_str() == Some("camera") {
                continue;
            }
            let z = self.depth_for(
                comp,
                l,
                t,
                &mut depth_cache,
                &mut HashSet::new(),
            )?;
            if z != 0.0 {
                any_depth = true;
            }
        }
        let mut camera = self.camera_for(comp, t)?;
        if camera.is_none() && any_depth {
            camera = Some(Self::default_camera(comp));
        }

        let mut layers: Vec<(usize, Json)> = layers_list.into_iter().enumerate().collect();
        if camera.is_some() {
            let mut sortable: Vec<(f64, usize, Json)> = Vec::new();
            for (i, l) in layers {
                let z = self.depth_for(comp, &l, t, &mut depth_cache, &mut HashSet::new())?;
                sortable.push((z, i, l));
            }
            sortable.sort_by(|a, b| {
                a.0.partial_cmp(&b.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.1.cmp(&b.1))
            });
            layers = sortable.into_iter().map(|(_, i, l)| (i, l)).collect();
        }

        let mut ctx = Ctx {
            depth,
            stack: stack.to_vec(),
            camera,
            world_cache: HashMap::new(),
            depth_cache,
        };

        let mut stack_svg: Vec<String> = Vec::new();
        for (_, layer) in &layers {
            if jget(layer, "enabled").as_bool() == Some(false) {
                continue;
            }
            let ty = jstr(jget(layer, "type"), "");
            if ty == "audio" || ty == "camera" {
                continue;
            }
            let id = jstr(jget(layer, "id"), "");
            if matte_sources.contains(&id) {
                continue;
            }
            if jget(layer, "guide").as_bool() == Some(true) {
                continue;
            }
            if any_solo && jget(layer, "solo").as_bool() != Some(true) {
                continue;
            }

            if ty == "adjustment" {
                let start = jnum(jget(layer, "start"), 0.0);
                let end = start + jnum(jget(layer, "duration"), 0.0);
                if t < start - 1e-9 || t > end + 1e-9 {
                    continue;
                }
                let filter = self.layer_filter(layer, t, comp)?;
                let opacity = clamp(
                    self.sample_num(layer, "transform.opacity", t, comp)?
                        .unwrap_or(1.0),
                    0.0,
                    1.0,
                );
                if let Some(filter) = filter {
                    if opacity > 0.0005 {
                        let base = stack_svg.join("\n");
                        if opacity >= 0.999 {
                            stack_svg.clear();
                            stack_svg.push(format!("<g filter=\"url(#{filter})\">{base}</g>"));
                        } else {
                            stack_svg.clear();
                            stack_svg.push(base.clone());
                            stack_svg.push(format!(
                                "<g opacity=\"{}\" filter=\"url(#{filter})\">{base}</g>",
                                r(opacity, 4)
                            ));
                        }
                    }
                }
                continue;
            }

            let svg = self.layer(comp, layer, t, &mut ctx, false)?;
            if !svg.is_empty() {
                stack_svg.push(svg);
            }
        }

        body.push(stack_svg.join("\n"));
        let mut content = body.join("\n");

        if let Some(effects) = comp.get("effects").and_then(Json::as_arr) {
            if !effects.is_empty() {
                if let Some(filter) =
                    self.effect_filter(effects, t, comp, None, "compfx")?
                {
                    content = format!("<g filter=\"url(#{filter})\">{content}</g>");
                }
            }
        }

        let mut overlays: Vec<String> = Vec::new();
        if let Some(vignette) = comp.get("vignette").filter(|v| truthy(v)) {
            {
                let v = if vignette.as_bool() == Some(true) {
                    Json::obj()
                } else {
                    vignette.clone()
                };
                let amount = clamp(jnum(jget(&v, "amount"), 0.6), 0.0, 1.0);
                if amount > 0.0 {
                    let id = self.next_id("vig");
                    let color = jstr(jget(&v, "color"), "#000000");
                    let start = jnum(jget(&v, "start"), 0.45);
                    self.defs.push(format!(
                        "<radialGradient id=\"{id}\" cx=\"50%\" cy=\"50%\" r=\"72%\">\
                         <stop offset=\"{}%\" stop-color=\"{color}\" stop-opacity=\"0\"/>\
                         <stop offset=\"100%\" stop-color=\"{color}\" stop-opacity=\"{}\"/>\
                         </radialGradient>",
                        (start * 100.0).round() as i64,
                        r(amount, 4)
                    ));
                    overlays.push(format!(
                        "<rect width=\"{}\" height=\"{}\" fill=\"url(#{id})\" />",
                        r(w, 3),
                        r(h, 3)
                    ));
                }
            }
        }
        if let Some(grain) = comp.get("grain").filter(|v| truthy(v)) {
            {
                let g = if grain.as_bool() == Some(true) {
                    Json::obj()
                } else {
                    grain.clone()
                };
                let amount = clamp(jnum(jget(&g, "amount"), 0.12), 0.0, 1.0);
                if amount > 0.0 {
                    let id = self.next_id("grain");
                    let seed = jnum(jget(&g, "seed"), 7.0).floor() as i64;
                    let scale = jnum(jget(&g, "scale"), 0.9);
                    self.defs.push(format!(
                        "<filter id=\"{id}\" x=\"0\" y=\"0\" width=\"100%\" height=\"100%\">\
                         <feTurbulence type=\"fractalNoise\" baseFrequency=\"{}\" numOctaves=\"2\" seed=\"{seed}\" result=\"n\"/>\
                         <feColorMatrix in=\"n\" type=\"saturate\" values=\"0\" result=\"g\"/>\
                         <feComponentTransfer in=\"g\"><feFuncR type=\"linear\" slope=\"0.5\"/><feFuncG type=\"linear\" slope=\"0.5\"/><feFuncB type=\"linear\" slope=\"0.5\"/></feComponentTransfer>\
                         </filter>",
                        fmt_num(scale)
                    ));
                    overlays.push(format!(
                        "<rect width=\"{}\" height=\"{}\" filter=\"url(#{id})\" opacity=\"{}\" style=\"mix-blend-mode:overlay\" />",
                        r(w, 3),
                        r(h, 3),
                        r(amount, 4)
                    ));
                }
            }
        }
        if !overlays.is_empty() {
            content.push_str(&format!("\n<g>{}</g>", overlays.join("\n")));
        }
        Ok(content)
    }

    /* ---------------- layers ---------------- */

    fn layer(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        ctx: &mut Ctx,
        skip_matte: bool,
    ) -> Result<String> {
        let start = jnum(jget(layer, "start"), 0.0);
        let end = start + jnum(jget(layer, "duration"), 0.0);
        if t < start - 1e-9 || t > end + 1e-9 {
            return Ok(String::new());
        }
        if jget(layer, "enabled").as_bool() == Some(false)
            || jget(layer, "guide").as_bool() == Some(true)
        {
            return Ok(String::new());
        }
        if !Self::is_visual(layer) && jget(layer, "type").as_str() != Some("camera") {
            return Ok(String::new());
        }

        if let Some(motion) = Self::motion_blur_for(layer) {
            if self.fps != 0.0 {
                let count = (motion.samples as f64).round().max(2.0) as i64;
                let span = (motion.shutter / self.fps) * jnum(jget(layer, "speed"), 1.0);
                let mut parts = Vec::new();
                for i in 0..count {
                    let offset = if count == 1 {
                        0.0
                    } else {
                        (i as f64 / (count - 1) as f64 - 0.5) * span
                    };
                    let ti = clamp(t + offset, start, end);
                    let mut sub = Ctx {
                        depth: ctx.depth,
                        stack: ctx.stack.clone(),
                        camera: if ctx.camera.is_some() {
                            self.camera_for(comp, ti)?
                        } else {
                            None
                        },
                        world_cache: HashMap::new(),
                        depth_cache: HashMap::new(),
                    };
                    parts.push(self.layer_once(comp, layer, ti, &mut sub, skip_matte)?);
                }
                return Ok(format!(
                    "<g opacity=\"{}\">{}</g>",
                    r(1.0 / count as f64, 4),
                    parts.join("")
                ));
            }
        }
        self.layer_once(comp, layer, t, ctx, skip_matte)
    }

    fn layer_once(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        ctx: &mut Ctx,
        skip_matte: bool,
    ) -> Result<String> {
        let time = self.layer_time(layer, t, comp);
        let anchor = self.sample_vec2(layer, "transform.anchor", time, comp, [0.0, 0.0])?;
        let opacity = clamp(
            self.sample_num(layer, "transform.opacity", time, comp)?
                .unwrap_or(1.0),
            0.0,
            1.0,
        );
        if opacity <= 0.0001 {
            return Ok(String::new());
        }
        let content = self.content(comp, layer, time, anchor, ctx.depth, &ctx.stack)?;
        if content.is_empty() {
            return Ok(String::new());
        }

        let world = self.world_for(comp, layer, time, ctx)?;
        let filter = self.layer_filter(layer, time, comp)?;
        let (main_mask, intersects) = self.layer_masks(layer, time, comp)?;

        let mut inner = content;
        for id in intersects {
            inner = format!("<g mask=\"url(#{id})\">{inner}</g>");
        }
        if let Some(filter) = filter {
            inner = format!("<g filter=\"url(#{filter})\">{inner}</g>");
        }

        if let Some(camera) = ctx.camera {
            if camera.aperture > 0.0 {
                let depth = self.depth_for(
                    comp,
                    layer,
                    time,
                    &mut ctx.depth_cache,
                    &mut HashSet::new(),
                )?;
                let blur = (camera.aperture * ((camera.z - depth) - camera.focus).abs() / 1000.0)
                    .min(64.0);
                if blur > 0.1 {
                    let id = self.next_id("dof");
                    self.defs.push(format!(
                        "<filter id=\"{id}\" x=\"-30%\" y=\"-30%\" width=\"160%\" height=\"160%\"><feGaussianBlur stdDeviation=\"{}\"/></filter>",
                        r(blur, 3)
                    ));
                    inner = format!("<g filter=\"url(#{id})\">{inner}</g>");
                }
            }
        }

        if let Some(mask) = main_mask {
            inner = format!("<g mask=\"url(#{mask})\">{inner}</g>");
        }
        inner = format!("<g transform=\"{}\">{inner}</g>", matrix_attr(&world));

        let blend = match jget(layer, "blend").as_str() {
            Some(b) if b != "normal" && !b.is_empty() => {
                format!(" style=\"mix-blend-mode:{b}\"")
            }
            _ => String::new(),
        };
        let mut out = format!("<g opacity=\"{}\"{blend}>{inner}</g>", r(opacity, 4));

        if let Some(source_id) = layer
            .get("matte")
            .and_then(|m| m.get("source"))
            .and_then(Json::as_str)
        {
            if !skip_matte {
                let source = comp
                    .get("layers")
                    .and_then(Json::as_arr)
                    .and_then(|ls| ls.iter().find(|l| l.get("id").and_then(Json::as_str) == Some(source_id)))
                    .cloned();
                if let Some(source) = source {
                    let mut matte_ctx = Ctx {
                        depth: ctx.depth,
                        stack: ctx.stack.clone(),
                        camera: ctx.camera,
                        world_cache: HashMap::new(),
                        depth_cache: ctx.depth_cache.clone(),
                    };
                    let matte_svg = self.layer(comp, &source, time, &mut matte_ctx, true)?;
                    let mask_id = self.next_id("matte");
                    let mut matte_content = matte_svg;
                    let mode = layer
                        .get("matte")
                        .and_then(|m| m.get("mode"))
                        .and_then(Json::as_str)
                        .unwrap_or("alpha");
                    if mode == "alpha" {
                        let alpha = self.alpha_filter();
                        matte_content = format!("<g filter=\"url(#{alpha})\">{matte_content}</g>");
                    }
                    self.defs.push(format!(
                        "<mask id=\"{mask_id}\" maskUnits=\"userSpaceOnUse\" x=\"0\" y=\"0\" width=\"{}\" height=\"{}\">{matte_content}</mask>",
                        r(jnum(jget(comp, "width"), 0.0), 3),
                        r(jnum(jget(comp, "height"), 0.0), 3)
                    ));
                    out = format!("<g mask=\"url(#{mask_id})\">{out}</g>");
                }
            }
        }
        Ok(out)
    }

    fn alpha_filter(&mut self) -> String {
        if let Some(id) = &self.alpha_matte_filter {
            return id.clone();
        }
        let id = self.next_id("alphamatte");
        self.defs.push(format!(
            "<filter id=\"{id}\" x=\"-20%\" y=\"-20%\" width=\"140%\" height=\"140%\">\
             <feColorMatrix type=\"matrix\" values=\"0 0 0 1 0  0 0 0 1 0  0 0 0 1 0  0 0 0 1 0\"/>\
             </filter>"
        ));
        self.alpha_matte_filter = Some(id.clone());
        id
    }

    fn content(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
        depth: usize,
        stack: &[String],
    ) -> Result<String> {
        match jstr(jget(layer, "type"), "").as_str() {
            "solid" => self.solid(comp, layer, t, anchor),
            "shape" => self.shape(comp, layer, t, anchor),
            "text" => self.text(comp, layer, t, anchor),
            "image" => self.image(comp, layer, t, anchor),
            "video" => self.video(comp, layer, t, anchor),
            "precomp" => self.precomp(comp, layer, t, anchor, depth, stack),
            "particles" => self.particles(comp, layer, t, anchor),
            _ => Ok(String::new()),
        }
    }

    fn paint(&mut self, value: &Json, prefix: &str) -> Result<String> {
        if let Some(s) = value.as_str() {
            return Ok(s.to_string());
        }
        let fill = norm_fill(Some(value), "#000000")?;
        if let Some(s) = fill.as_str() {
            return Ok(s.to_string());
        }
        let id = self.next_id(prefix);
        let ty = jstr(jget(&fill, "type"), "linear");
        let stops = fill
            .get("stops")
            .and_then(Json::as_arr)
            .cloned()
            .unwrap_or_default();
        let stop_svg: String = stops
            .iter()
            .map(|s| {
                format!(
                    "<stop offset=\"{}\" stop-color=\"{}\" stop-opacity=\"{}\"/>",
                    r(jnum(jget(s, "at"), 0.0), 4),
                    esc(&jstr(jget(s, "color"), "#000000")),
                    fmt_num(jnum(jget(s, "opacity"), 1.0))
                )
            })
            .collect();
        if ty == "radial" {
            self.defs.push(format!(
                "<radialGradient id=\"{id}\" cx=\"50%\" cy=\"50%\" r=\"60%\">{stop_svg}</radialGradient>"
            ));
        } else {
            let rad = jnum(jget(&fill, "angle"), 90.0) * std::f64::consts::PI / 180.0;
            let dx = rad.cos() / 2.0;
            let dy = rad.sin() / 2.0;
            self.defs.push(format!(
                "<linearGradient id=\"{id}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">{stop_svg}</linearGradient>",
                r(0.5 - dx, 4),
                r(0.5 - dy, 4),
                r(0.5 + dx, 4),
                r(0.5 + dy, 4)
            ));
        }
        Ok(format!("url(#{id})"))
    }

    fn solid(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
    ) -> Result<String> {
        let solid = jget(layer, "solid");
        let w = self
            .sample_num(layer, "solid.width", t, comp)?
            .unwrap_or_else(|| jnum(jget(solid, "width"), 0.0));
        let h = self
            .sample_num(layer, "solid.height", t, comp)?
            .unwrap_or_else(|| jnum(jget(solid, "height"), 0.0));
        let radius = self
            .sample_num(layer, "solid.radius", t, comp)?
            .unwrap_or_else(|| jnum(jget(solid, "radius"), 0.0));
        let color = solid.get("color").cloned().unwrap_or(Json::str("#000000"));
        let fill = self.paint(&color, "solid")?;
        let x = -anchor[0];
        let y = -anchor[1];
        Ok(format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{fill}\" />",
            r(x, 3),
            r(y, 3),
            r(w, 3),
            r(h, 3),
            r(radius, 3)
        ))
    }

    fn shape(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
    ) -> Result<String> {
        let sh = jget(layer, "shape").clone();
        let w = self
            .sample_num(layer, "shape.width", t, comp)?
            .unwrap_or_else(|| jnum(jget(&sh, "width"), 0.0));
        let h = self
            .sample_num(layer, "shape.height", t, comp)?
            .unwrap_or_else(|| jnum(jget(&sh, "height"), 0.0));
        let radius = self
            .sample_num(layer, "shape.radius", t, comp)?
            .unwrap_or_else(|| jnum(jget(&sh, "radius"), 0.0));
        let stroke_width = self
            .sample_num(layer, "shape.strokeWidth", t, comp)?
            .unwrap_or_else(|| jnum(jget(&sh, "strokeWidth"), 0.0));
        let offset = sh.get("offset").and_then(Json::as_arr);
        let x = -anchor[0] + offset.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(0.0);
        let y = -anchor[1] + offset.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(0.0);
        let fill = self.paint(jget(&sh, "fill"), "shapefill")?;
        let stroke = sh
            .get("stroke")
            .and_then(Json::as_str)
            .unwrap_or("none")
            .to_string();

        let mut dash = if let Some(d) = sh.get("dash").filter(|d| truthy(d)) {
            let text = d.as_str().map(|s| s.to_string()).unwrap_or_else(|| d.stringify());
            format!(" stroke-dasharray=\"{}\"", esc(&text))
        } else {
            String::new()
        };
        if let Some(trim) = sh.get("trim").filter(|t| truthy(t)) {
            {
                let start = self
                    .sample_num(layer, "shape.trim.start", t, comp)?
                    .unwrap_or_else(|| jnum(jget(trim, "start"), 0.0));
                let finish = self
                    .sample_num(layer, "shape.trim.end", t, comp)?
                    .unwrap_or_else(|| jnum(jget(trim, "end"), 100.0));
                let offset = self
                    .sample_num(layer, "shape.trim.offset", t, comp)?
                    .unwrap_or_else(|| jnum(jget(trim, "offset"), 0.0));
                let span = clamp(finish - start, 0.0, 100.0);
                dash = format!(
                    " pathLength=\"100\" stroke-dasharray=\"{} 100\" stroke-dashoffset=\"{}\"",
                    r(span, 4),
                    r(-start + offset, 4)
                );
            }
        }
        let stroke_attrs = if stroke_width > 0.0 && stroke != "none" {
            format!(
                " stroke=\"{}\" stroke-width=\"{}\"{dash} stroke-linecap=\"{}\"",
                esc(&stroke),
                r(stroke_width, 3),
                esc(&jstr(jget(&sh, "linecap"), "round"))
            )
        } else {
            String::new()
        };

        let kind = jstr(jget(&sh, "kind"), "");
        let sides = jnum(jget(&sh, "sides"), 0.0).max(3.0);
        let mut element = String::new();
        match kind.as_str() {
            "rect" => {
                element = format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{fill}\"{stroke_attrs} />",
                    r(x, 3),
                    r(y, 3),
                    r(w, 3),
                    r(h, 3),
                    r(radius, 3)
                );
            }
            "ellipse" => {
                element = format!(
                    "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" fill=\"{fill}\"{stroke_attrs} />",
                    r(x + w / 2.0, 3),
                    r(y + h / 2.0, 3),
                    r(w / 2.0, 3),
                    r(h / 2.0, 3)
                );
            }
            "polygon" | "star" => {
                let points = sh
                    .get("points")
                    .and_then(Json::as_arr)
                    .map(|a| parse_points(a))
                    .unwrap_or_else(|| {
                        if kind == "star" {
                            star_points(w, h, sides, jnum(jget(&sh, "innerRadius"), 0.5))
                        } else {
                            regular_polygon(w, h, sides)
                        }
                    });
                element = format!(
                    "<polygon points=\"{}\" fill=\"{fill}\"{stroke_attrs} />",
                    offset_points(&points, x, y)
                );
            }
            "line" => {
                let points = sh
                    .get("points")
                    .and_then(Json::as_arr)
                    .map(|a| parse_points(a))
                    .unwrap_or_else(|| vec![[0.0, h / 2.0], [w, h / 2.0]]);
                let a = points.first().copied().unwrap_or([0.0, 0.0]);
                let b = points.get(1).copied().unwrap_or([w, h / 2.0]);
                element = format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"{dash} stroke-linecap=\"{}\" />",
                    r(x + a[0], 3),
                    r(y + a[1], 3),
                    r(x + b[0], 3),
                    r(y + b[1], 3),
                    esc(if stroke == "none" { &fill } else { &stroke }),
                    r(stroke_width.max(1.0), 3),
                    esc(&jstr(jget(&sh, "linecap"), "round"))
                );
            }
            "path" => {
                let k = w / 100.0;
                let ky = h / 100.0;
                let d = sh.get("path").and_then(Json::as_str).unwrap_or("");
                element = format!(
                    "<g transform=\"translate({},{}) scale({},{})\"><path d=\"{}\" fill=\"{fill}\"{stroke_attrs} /></g>",
                    r(x, 3),
                    r(y, 3),
                    r(k, 6),
                    r(ky, 6),
                    esc(d)
                );
            }
            _ => {}
        }
        if element.is_empty() {
            return Ok(String::new());
        }
        self.repeat_shape(layer, &sh, &element, t, comp, x + w / 2.0, y + h / 2.0)
    }

    fn repeat_shape(
        &mut self,
        layer: &Json,
        sh: &Json,
        element: &str,
        t: f64,
        comp: &Json,
        cx: f64,
        cy: f64,
    ) -> Result<String> {
        let Some(repeat) = sh.get("repeat").filter(|r| truthy(r)) else {
            return Ok(element.to_string());
        };
        let count = clamp(
            jnum(
                repeat.get("count").unwrap_or(&Json::Null),
                1.0,
            )
            .round(),
            1.0,
            200.0,
        ) as i64;
        if count <= 1 {
            return Ok(element.to_string());
        }
        let roffset = repeat.get("offset").and_then(Json::as_arr);
        let dx = roffset.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(0.0);
        let dy = roffset.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(0.0);
        let rscale = repeat.get("scale").and_then(Json::as_arr);
        let sx1 = rscale.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(1.0);
        let sy1 = rscale.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(1.0);
        let rrot = jnum(jget(repeat, "rotation"), 0.0);
        let base_opacity = self
            .sample_num(layer, "shape.repeat.opacity", t, comp)?
            .unwrap_or_else(|| jnum(jget(repeat, "opacity"), 1.0));
        let mut parts = Vec::new();
        for i in 0..count {
            let fi = i as f64;
            let dx = dx * fi;
            let dy = dy * fi;
            let rot = rrot * fi;
            let sx = 1.0 + (sx1 - 1.0) * fi;
            let sy = 1.0 + (sy1 - 1.0) * fi;
            let opacity = clamp(base_opacity, 0.0, 1.0).powi(i as i32);
            let transform = format!(
                "translate({},{}) rotate({}) scale({},{}) translate({},{})",
                r(cx + dx, 3),
                r(cy + dy, 3),
                r(rot, 3),
                r(sx, 4),
                r(sy, 4),
                r(-cx, 3),
                r(-cy, 3)
            );
            parts.push(format!(
                "<g transform=\"{transform}\" opacity=\"{}\">{element}</g>",
                r(opacity, 4)
            ));
        }
        Ok(parts.join(""))
    }

    /* ---------------- text ---------------- */

    fn text(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
    ) -> Result<String> {
        let text = jget(layer, "text").clone();
        let size = self
            .sample_num(layer, "text.size", t, comp)?
            .unwrap_or_else(|| jnum(jget(&text, "size"), 48.0));
        let tracking = self
            .sample_num(layer, "text.letterSpacing", t, comp)?
            .unwrap_or_else(|| jnum(jget(&text, "letterSpacing"), 0.0));
        let line_height = self
            .sample_num(layer, "text.lineHeight", t, comp)?
            .unwrap_or_else(|| jnum(jget(&text, "lineHeight"), 1.2));
        let max_width = if text.get("maxWidth").map(|v| !v.is_null()).unwrap_or(false) {
            Some(
                self.sample_num(layer, "text.maxWidth", t, comp)?
                    .unwrap_or_else(|| jnum(jget(&text, "maxWidth"), 0.0)),
            )
        } else {
            None
        };

        if text.get("path").and_then(Json::as_str).is_some_and(|p| !p.is_empty()) {
            return self.text_on_path(layer, &text, t, comp, size, tracking);
        }
        if text
            .get("animators")
            .and_then(Json::as_arr)
            .map(|a| !a.is_empty())
            .unwrap_or(false)
        {
            return self.animated_text(
                layer, &text, t, comp, anchor, size, tracking, line_height, max_width,
            );
        }

        let value = text.get("value").map(value_str).unwrap_or_default();
        let weight = jstr(jget(&text, "weight"), "normal");
        let lines = wrap_text(&value, max_width, size, &weight, tracking);
        let block_h = (lines.len() as f64 - 1.0) * size * line_height;
        let x = -anchor[0];
        let y = -anchor[1];
        let start_y = match jget(&text, "baseline").as_str() {
            Some("top") => size / 2.0,
            Some("bottom") => -block_h - size / 2.0,
            _ => -block_h / 2.0,
        };
        let anchor_attr = text_anchor(&text);
        let filter_attr = self.text_shadow_filter(&text);
        let stroke_attrs = text_stroke_attrs(&text);
        let tspans: String = lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let txt = esc(line);
                let txt = if txt.is_empty() { " ".to_string() } else { txt };
                if i == 0 {
                    format!("<tspan x=\"{}\" y=\"{}\">{txt}</tspan>", r(x, 3), r(y + start_y, 3))
                } else {
                    format!("<tspan x=\"{}\" dy=\"{}\">{txt}</tspan>", r(x, 3), r(size * line_height, 3))
                }
            })
            .collect();
        Ok(format!(
            "<text font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" fill=\"{}\" text-anchor=\"{anchor_attr}\" dominant-baseline=\"central\" letter-spacing=\"{}\"{stroke_attrs}{filter_attr}>{tspans}</text>",
            esc(&jstr(jget(&text, "font"), "Inter")),
            r(size, 3),
            esc(&weight),
            esc(&jstr(jget(&text, "style"), "normal")),
            esc(&jstr(jget(&text, "color"), "#ffffff")),
            r(tracking, 3)
        ))
    }

    fn text_shadow_filter(&mut self, text: &Json) -> String {
        let Some(shadow) = text.get("shadow").filter(|s| truthy(s)) else {
            return String::new();
        };
        let s = if shadow.as_bool() == Some(true) {
            Json::obj()
        } else {
            shadow.clone()
        };
        let id = self.next_id("textshadow");
        self.defs.push(format!(
            "<filter id=\"{id}\" x=\"-40%\" y=\"-40%\" width=\"180%\" height=\"180%\">\
             <feDropShadow dx=\"{}\" dy=\"{}\" stdDeviation=\"{}\" flood-color=\"{}\" flood-opacity=\"{}\"/>\
             </filter>",
            fmt_num(jnum(jget(&s, "dx"), 0.0)),
            fmt_num(jnum(jget(&s, "dy"), 0.0)),
            fmt_num(jnum(jget(&s, "blur"), 0.0)),
            esc(&jstr(jget(&s, "color"), "#000000")),
            fmt_num(jnum(jget(&s, "opacity"), 1.0))
        ));
        format!(" filter=\"url(#{id})\"")
    }

    fn text_on_path(
        &mut self,
        layer: &Json,
        text: &Json,
        t: f64,
        comp: &Json,
        size: f64,
        tracking: f64,
    ) -> Result<String> {
        let id = self.next_id("textpath");
        let d = jstr(jget(text, "path"), "");
        self.defs
            .push(format!("<path id=\"{id}\" d=\"{}\" fill=\"none\"/>", esc(&d)));
        let offset = self
            .sample_num(layer, "text.pathOffset", t, comp)?
            .unwrap_or_else(|| jnum(jget(text, "pathOffset"), 0.0));
        let anchor_attr = text_anchor(text);
        let filter_attr = self.text_shadow_filter(text);
        let stroke_attrs = text_stroke_attrs(text);
        let content = esc(&value_str(jget(text, "value")).replace('\n', " "));
        Ok(format!(
            "<text font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" fill=\"{}\" text-anchor=\"{anchor_attr}\" dominant-baseline=\"central\" letter-spacing=\"{}\"{stroke_attrs}{filter_attr}>\
             <textPath href=\"#{id}\" startOffset=\"{}%\">{content}</textPath></text>",
            esc(&jstr(jget(text, "font"), "Inter")),
            r(size, 3),
            esc(&jstr(jget(text, "weight"), "normal")),
            esc(&jstr(jget(text, "style"), "normal")),
            esc(&jstr(jget(text, "color"), "#ffffff")),
            r(tracking, 3),
            r(clamp(offset, -200.0, 200.0), 4)
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn animated_text(
        &mut self,
        layer: &Json,
        text: &Json,
        t: f64,
        comp: &Json,
        anchor: [f64; 2],
        size: f64,
        tracking: f64,
        line_height: f64,
        max_width: Option<f64>,
    ) -> Result<String> {
        let value = text.get("value").map(value_str).unwrap_or_default();
        let weight = jstr(jget(text, "weight"), "normal");
        let lines = wrap_text(&value, max_width, size, &weight, tracking);
        let mut records: Vec<Record> = Vec::new();
        let mut index = 0usize;
        for (li, line) in lines.iter().enumerate() {
            let chars: Vec<char> = line.chars().collect();
            let advances: Vec<f64> = chars
                .iter()
                .map(|ch| estimate_width(&ch.to_string(), size, &weight, 0.0) + tracking)
                .collect();
            let width: f64 = advances.iter().sum();
            let mut start = -anchor[0];
            match jget(text, "align").as_str() {
                Some("center") => start -= width / 2.0,
                Some("right") => start -= width,
                _ => {}
            }
            let mut cursor = 0.0;
            for (ci, ch) in chars.iter().enumerate() {
                records.push(Record {
                    ch: ch.to_string(),
                    line: li,
                    x: start + cursor,
                    advance: advances[ci],
                    index,
                });
                index += 1;
                cursor += advances[ci];
            }
        }

        let block_h = (lines.len() as f64 - 1.0) * size * line_height;
        let start_y = match jget(text, "baseline").as_str() {
            Some("top") => size / 2.0,
            Some("bottom") => -block_h - size / 2.0,
            _ => -block_h / 2.0,
        };
        let y0 = -anchor[1] + start_y;

        let raw_animators = text
            .get("animators")
            .and_then(Json::as_arr)
            .cloned()
            .unwrap_or_default();
        let mut animators: Vec<Json> = Vec::new();
        for (i, animator) in raw_animators.iter().enumerate() {
            let mut properties = animator
                .get("properties")
                .cloned()
                .unwrap_or_else(Json::obj);
            for key in ["position", "scale", "rotation", "opacity", "tracking", "blur"] {
                if let Some(v) =
                    self.sample(layer, &format!("text.animators[{i}].properties.{key}"), t, comp)?
                {
                    properties.set(key, v);
                }
            }
            let mut range = animator.get("range").cloned().unwrap_or_else(Json::obj);
            for key in ["start", "end", "offset"] {
                let fallback = jnum(jget(&range, key), 0.0);
                let sampled = self
                    .sample_num(layer, &format!("text.animators[{i}].range.{key}"), t, comp)?
                    .unwrap_or(fallback);
                range.set(key, Json::num(sampled));
            }
            let mut a = animator.clone();
            a.set("properties", properties);
            a.set("range", range);
            animators.push(a);
        }

        let group_for = |based_on: &str| -> (Vec<usize>, usize) {
            let groups: Vec<usize> = match based_on {
                "lines" => records.iter().map(|r| r.line).collect(),
                "words" => {
                    let mut groups = Vec::new();
                    let mut word: i64 = -1;
                    let mut last_space = true;
                    for rec in &records {
                        let space = rec.ch.chars().all(char::is_whitespace);
                        if !space && last_space {
                            word += 1;
                        }
                        groups.push(word.max(0) as usize);
                        last_space = space;
                    }
                    groups
                }
                _ => records.iter().map(|r| r.index).collect(),
            };
            let total = groups.iter().map(|g| g + 1).max().unwrap_or(1).max(1);
            (groups, total)
        };

        let mut weights: Vec<Vec<f64>> = Vec::new();
        for animator in &animators {
            let based_on = animator
                .get("basedOn")
                .and_then(Json::as_str)
                .unwrap_or("characters");
            let (groups, total) = group_for(based_on);
            let range = jget(animator, "range");
            let ease = easing_for(range.get("ease"))?;
            let hold = ease_is_hold(range.get("ease"));
            let start = jnum(jget(range, "start"), 0.0);
            let offset = jnum(jget(range, "offset"), 0.0);
            let end = jnum(jget(range, "end"), 100.0);
            let a = start + offset;
            let b = end;
            let mut ws = Vec::new();
            for g in groups {
                let p = ((g as f64 + 0.5) / total as f64) * 100.0;
                if (b - a).abs() < 1e-9 {
                    ws.push(if p >= a { 1.0 } else { 0.0 });
                    continue;
                }
                let u = clamp((p - a) / (b - a), 0.0, 1.0);
                if hold {
                    ws.push(if u >= 0.5 { 1.0 } else { 0.0 });
                } else {
                    ws.push(clamp(ease.eval(u), 0.0, 1.0));
                }
            }
            weights.push(ws);
        }

        let filter_attr = self.text_shadow_filter(text);
        let stroke_attrs = text_stroke_attrs(text);
        let mut parts = vec![format!(
            "<g font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" font-style=\"{}\" dominant-baseline=\"central\"{stroke_attrs}{filter_attr}>",
            esc(&jstr(jget(text, "font"), "Inter")),
            r(size, 3),
            esc(&weight),
            esc(&jstr(jget(text, "style"), "normal"))
        )];

        for (ri, rec) in records.iter().enumerate() {
            let mut state = CharState::default();
            for (ai, animator) in animators.iter().enumerate() {
                let w = weights[ai][ri];
                if w <= 0.0 {
                    continue;
                }
                let p = jget(animator, "properties");
                let pos = p.get("position").and_then(Json::as_arr);
                let scale = p.get("scale").and_then(Json::as_arr);
                state.dx += pos.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(0.0) * w;
                state.dy += pos.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(0.0) * w;
                state.sx *= 1.0
                    + (scale.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(1.0) - 1.0)
                        * w;
                state.sy *= 1.0
                    + (scale.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(1.0) - 1.0)
                        * w;
                state.rotation += jnum(jget(p, "rotation"), 0.0) * w;
                state.opacity *= 1.0 + (jnum(jget(p, "opacity"), 1.0) - 1.0) * w;
                state.tracking += jnum(jget(p, "tracking"), 0.0) * w;
                state.blur += jnum(jget(p, "blur"), 0.0) * w;
                if let Some(color) = p.get("color").and_then(Json::as_str) {
                    state.color = Some(color.to_string());
                    state.color_w = state.color_w.max(w);
                }
            }
            if rec.ch == " " && state.dx.abs() < 1e-9 && state.dy.abs() < 1e-9 {
                continue;
            }

            let x = rec.x + state.dx;
            let y = y0 + rec.line as f64 * size * line_height + state.dy;
            let cx = x + rec.advance / 2.0;
            let cy = y;
            let mut transforms: Vec<String> = Vec::new();
            if state.rotation.abs() > 1e-6
                || (state.sx - 1.0).abs() > 1e-6
                || (state.sy - 1.0).abs() > 1e-6
            {
                transforms.push(format!(
                    "translate({},{}) rotate({}) scale({},{}) translate({},{})",
                    r(cx, 3),
                    r(cy, 3),
                    r(state.rotation, 3),
                    r(state.sx, 4),
                    r(state.sy, 4),
                    r(-cx, 3),
                    r(-cy, 3)
                ));
            }
            let mut fill = jstr(jget(text, "color"), "#ffffff");
            if let Some(color) = &state.color {
                fill = mix_color(&fill, color, state.color_w);
            }
            let mut blur_attr = String::new();
            if state.blur > 0.05 {
                let id = self.next_id("textblur");
                self.defs.push(format!(
                    "<filter id=\"{id}\" x=\"-40%\" y=\"-40%\" width=\"180%\" height=\"180%\"><feGaussianBlur stdDeviation=\"{}\"/></filter>",
                    r(state.blur, 3)
                ));
                blur_attr = format!(" filter=\"url(#{id})\"");
            }
            let mut attrs = vec![
                format!("x=\"{}\"", r(x, 3)),
                format!("y=\"{}\"", r(y, 3)),
                format!("fill=\"{}\"", esc(&fill)),
                format!("opacity=\"{}\"", r(clamp(state.opacity, 0.0, 1.0), 4)),
            ];
            if !transforms.is_empty() {
                attrs.push(format!("transform=\"{}\"", transforms.join(" ")));
            }
            if !blur_attr.is_empty() {
                attrs.push(blur_attr.trim().to_string());
            }
            parts.push(format!(
                "<text {}>{}</text>",
                attrs.join(" "),
                esc(&rec.ch)
            ));
        }
        parts.push("</g>".to_string());
        Ok(parts.join(""))
    }

    /* ---------------- media ---------------- */

    fn media_fill(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
        href: &str,
    ) -> Result<String> {
        let media = jget(layer, "media");
        let w = self
            .sample_num(layer, "media.width", t, comp)?
            .unwrap_or_else(|| jnum(jget(media, "width"), 0.0));
        let h = self
            .sample_num(layer, "media.height", t, comp)?
            .unwrap_or_else(|| jnum(jget(media, "height"), 0.0));
        let x = -anchor[0];
        let y = -anchor[1];
        let fit = jstr(jget(media, "fit"), "contain");
        if fit == "none" {
            let nw = jnum(jget(media, "sourceWidth"), w);
            let nh = jnum(jget(media, "sourceHeight"), h);
            return Ok(format!(
                "<image href=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" />",
                esc(href),
                r(x, 3),
                r(y, 3),
                r(nw, 3),
                r(nh, 3)
            ));
        }
        let par = match fit.as_str() {
            "cover" => "xMidYMid slice",
            "fill" => "none",
            _ => "xMidYMid meet",
        };
        Ok(format!(
            "<image href=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"{par}\" />",
            esc(href),
            r(x, 3),
            r(y, 3),
            r(w, 3),
            r(h, 3)
        ))
    }

    fn image(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
    ) -> Result<String> {
        let media = jget(layer, "media");
        let src = jstr(jget(media, "src"), "");
        let abs = self.root.join(&src);
        if !abs.exists() {
            return Err(LogicError::invalid(format!(
                "image not found: {src} (layer \"{}\")",
                jstr(jget(layer, "name"), "")
            )));
        }
        let href = data_uri(&abs)?;
        self.media_fill(comp, layer, t, anchor, &href)
    }

    fn video(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
    ) -> Result<String> {
        let key = asset_key(comp, layer);
        let asset = self.assets.get(&key).cloned().ok_or_else(|| {
            LogicError::invalid(format!(
                "video layer \"{}\" has no prepared frames",
                jstr(jget(layer, "name"), "")
            ))
        })?;
        let local = t - jnum(jget(layer, "start"), 0.0);
        let fps = if self.fps != 0.0 {
            self.fps
        } else {
            jnum(jget(comp, "fps"), 30.0)
        };
        let index = (local * fps + 1e-6).floor() as i64;
        let file = frame_file(&asset, index);
        if !file.exists() {
            return Err(LogicError::invalid(format!(
                "missing video frame: {}",
                file.display()
            )));
        }
        let href = data_uri(&file)?;
        self.media_fill(comp, layer, t, anchor, &href)
    }

    fn precomp(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
        depth: usize,
        stack: &[String],
    ) -> Result<String> {
        let name = layer
            .get("precomp")
            .and_then(|p| p.get("comp"))
            .and_then(Json::as_str)
            .unwrap_or("");
        let sub = resolve_comp(&self.data, name)?.clone();
        let sub_t = jnum(jget(layer, "in"), 0.0)
            + (t - jnum(jget(layer, "start"), 0.0)) * jnum(jget(layer, "speed"), 1.0);
        let clamped = clamp(sub_t, 0.0, jnum(jget(&sub, "duration"), 0.0));
        let mut next_stack: Vec<String> = stack.to_vec();
        next_stack.push(jstr(jget(comp, "id"), ""));
        let body = self.build(&sub, clamped, depth + 1, &next_stack)?;
        let x = -anchor[0];
        let y = -anchor[1];
        Ok(format!(
            "<g transform=\"translate({},{})\">{body}</g>",
            r(x, 3),
            r(y, 3)
        ))
    }

    fn particles(
        &mut self,
        comp: &Json,
        layer: &Json,
        t: f64,
        anchor: [f64; 2],
    ) -> Result<String> {
        let p = jget(layer, "particles").clone();
        if p.is_null() {
            return Ok(String::new());
        }
        let num = |key: &str| -> f64 {
            jnum(jget(&p, key), 0.0)
        };
        let count = clamp(num("count").round(), 1.0, 1000.0) as i64;
        let life = num("life").max(0.001);
        let base_size = num("size").max(0.01);
        let variance = clamp(num("sizeVariance"), 0.0, 1.0);
        let base_opacity = clamp(num("opacity"), 0.0, 1.0);
        let spread = num("spread") * std::f64::consts::PI / 180.0;
        let jitter = num("jitter");
        let gravity = p.get("gravity").and_then(Json::as_arr);
        let emitter = p.get("emitter").and_then(Json::as_arr);
        let velocity = p.get("velocity").and_then(Json::as_arr);
        let vx = velocity.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(0.0);
        let vy = velocity.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(0.0);
        let base_angle = vy.atan2(vx);
        let speed = vx.hypot(vy);
        let colors: Vec<String> = p
            .get("colors")
            .and_then(Json::as_arr)
            .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect())
            .filter(|v: &Vec<String>| !v.is_empty())
            .unwrap_or_else(|| vec!["#66ccff".to_string()]);
        let shape = jstr(jget(&p, "shape"), "circle");
        let spin = num("rotation");
        let ox = -anchor[0];
        let oy = -anchor[1];
        let clock = (t - jnum(jget(layer, "start"), 0.0)).max(0.0);
        let seed = jnum(jget(&p, "seed"), 1.0);
        let mut out = Vec::new();
        for i in 0..count {
            let rnd = |k: i64| random_seeded(seed as u32 + (i * 131) as u32, k);
            let phase = rnd(1) * life;
            let age = (clock + phase) % life;
            let angle = base_angle + (rnd(2) - 0.5) * 2.0 * spread;
            let v = speed * (0.55 + 0.9 * rnd(3));
            let gx = gravity.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(0.0);
            let gy = gravity.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(0.0);
            let ex = emitter.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(0.0);
            let ey = emitter.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(0.0);
            let px = ox + ex + angle.cos() * v * age + 0.5 * gx * age * age + (rnd(4) - 0.5) * jitter;
            let py = oy + ey + angle.sin() * v * age + 0.5 * gy * age * age + (rnd(5) - 0.5) * jitter;
            let size = base_size * (1.0 - variance / 2.0 + variance * rnd(6));
            let fade = (age / (life * 0.12)).min(1.0) * ((life - age) / (life * 0.2)).min(1.0);
            let opacity = base_opacity * clamp(fade, 0.0, 1.0);
            if opacity <= 0.002 {
                continue;
            }
            let color = &colors[((rnd(7) * colors.len() as f64) as usize) % colors.len()];
            let rot = spin * (age / life) + rnd(8) * 360.0;
            let el = match shape.as_str() {
                "rect" => format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
                    r(-size / 2.0, 3),
                    r(-size / 2.0, 3),
                    r(size, 3),
                    r(size, 3),
                    esc(color)
                ),
                "ellipse" => format!(
                    "<ellipse rx=\"{}\" ry=\"{}\" fill=\"{}\"/>",
                    r(size, 3),
                    r(size * 0.6, 3),
                    esc(color)
                ),
                "star" => {
                    let sides = jnum(jget(&p, "sides"), 5.0).max(3.0);
                    let pts = star_points(size, size, sides, jnum(jget(&p, "innerRadius"), 0.45));
                    format!(
                        "<polygon points=\"{}\" fill=\"{}\"/>",
                        offset_points(&pts, -size / 2.0, -size / 2.0),
                        esc(color)
                    )
                }
                _ => format!("<circle r=\"{}\" fill=\"{}\"/>", r(size / 2.0, 3), esc(color)),
            };
            let rotate = if rot.abs() > 1e-6 {
                format!(" rotate({})", r(rot, 3))
            } else {
                String::new()
            };
            out.push(format!(
                "<g transform=\"translate({},{}){rotate}\" opacity=\"{}\">{el}</g>",
                r(px, 3),
                r(py, 3),
                r(opacity, 4)
            ));
        }
        Ok(out.join(""))
    }

    /* ---------------- effects ---------------- */

    fn effect_filter(
        &mut self,
        effects: &[Json],
        t: f64,
        comp: &Json,
        layer: Option<&Json>,
        prefix: &str,
    ) -> Result<Option<String>> {
        let mut active: Vec<Json> = Vec::new();
        for (i, fx) in effects.iter().enumerate() {
            let ty = fx.get("type").and_then(Json::as_str).unwrap_or("");
            if ty.is_empty() || effect_def(ty).is_none() {
                continue;
            }
            let mut copy = effect_defaults(ty)?;
            if let Some(obj) = fx.as_obj() {
                for (k, v) in obj {
                    copy.set(k, v.clone());
                }
            }
            if let Some(layer) = layer {
                let keys: Vec<String> = copy
                    .as_obj()
                    .map(|o| o.iter().map(|(k, _)| k.clone()).collect())
                    .unwrap_or_default();
                for key in keys {
                    if key == "type" {
                        continue;
                    }
                    if copy.get(&key).and_then(Json::as_f64).is_none() {
                        continue;
                    }
                    if let Some(v) =
                        self.sample_num(layer, &format!("effects[{i}].{key}"), t, comp)?
                    {
                        copy.set(&key, Json::num(v));
                    }
                }
            }
            active.push(copy);
        }
        if active.is_empty() {
            return Ok(None);
        }

        let mut color_effects = Vec::new();
        let mut spatial = Vec::new();
        for fx in &active {
            let ty = fx.get("type").and_then(Json::as_str).unwrap_or("");
            match effect_def(ty).map(|d| d.kind) {
                Some(EffectKind::Color) => color_effects.push(fx.clone()),
                Some(EffectKind::Filter) => spatial.push(fx.clone()),
                None => {}
            }
        }

        if spatial.is_empty() {
            let matrix = build_color_matrix(&color_effects);
            if is_identity(&matrix) {
                return Ok(None);
            }
            let id = self.next_id(prefix);
            let values: Vec<String> = matrix.iter().map(|n| fmt_num(*n)).collect();
            self.defs.push(format!(
                "<filter id=\"{id}\" x=\"-50%\" y=\"-50%\" width=\"200%\" height=\"200%\"><feColorMatrix type=\"matrix\" values=\"{}\"/></filter>",
                values.join(" ")
            ));
            return Ok(Some(id));
        }

        let id = self.next_id(prefix);
        let mut prims: Vec<String> = Vec::new();
        let mut input = "SourceGraphic".to_string();
        let mut n = 0;
        let matrix = build_color_matrix(&color_effects);
        if !is_identity(&matrix) {
            let out = format!("{prefix}c{n}");
            n += 1;
            let values: Vec<String> = matrix.iter().map(|n| fmt_num(*n)).collect();
            prims.push(format!(
                "<feColorMatrix in=\"{input}\" type=\"matrix\" values=\"{}\" result=\"{out}\"/>",
                values.join(" ")
            ));
            input = out;
        }
        for fx in &spatial {
            let out = format!("{prefix}p{n}");
            n += 1;
            let ty = fx.get("type").and_then(Json::as_str).unwrap_or("");
            match ty {
                "blur" => {
                    prims.push(format!(
                        "<feGaussianBlur in=\"{input}\" stdDeviation=\"{}\" result=\"{out}\"/>",
                        fmt_num(jnum(jget(fx, "amount"), 0.0).max(0.0))
                    ));
                    input = out;
                }
                "shadow" => {
                    prims.push(format!(
                        "<feDropShadow in=\"{input}\" dx=\"{}\" dy=\"{}\" stdDeviation=\"{}\" flood-color=\"{}\" flood-opacity=\"{}\" result=\"{out}\"/>",
                        fmt_num(jnum(jget(fx, "dx"), 0.0)),
                        fmt_num(jnum(jget(fx, "dy"), 0.0)),
                        fmt_num(jnum(jget(fx, "blur"), 0.0).max(0.0)),
                        esc(&jstr(jget(fx, "color"), "#000000")),
                        fmt_num(clamp(jnum(jget(fx, "opacity"), 1.0), 0.0, 1.0))
                    ));
                    input = out;
                }
                "glow" => {
                    let blur = format!("{out}_b");
                    let flood = format!("{out}_f");
                    let comp2 = format!("{out}_c");
                    prims.push(format!(
                        "<feGaussianBlur in=\"{input}\" stdDeviation=\"{}\" result=\"{blur}\"/>",
                        fmt_num(jnum(jget(fx, "radius"), 0.0).max(0.0))
                    ));
                    prims.push(format!(
                        "<feFlood flood-color=\"{}\" flood-opacity=\"{}\" result=\"{flood}\"/>",
                        esc(&jstr(jget(fx, "color"), "#66ccff")),
                        fmt_num(clamp(jnum(jget(fx, "opacity"), 1.0), 0.0, 1.0))
                    ));
                    prims.push(format!(
                        "<feComposite in=\"{flood}\" in2=\"{blur}\" operator=\"in\" result=\"{comp2}\"/>"
                    ));
                    prims.push(format!(
                        "<feMerge result=\"{out}\"><feMergeNode in=\"{comp2}\"/><feMergeNode in=\"{input}\"/></feMerge>"
                    ));
                    input = out;
                }
                "grain" => {
                    let noise = format!("{out}_n");
                    let gray = format!("{out}_g");
                    let alpha = format!("{out}_a");
                    prims.push(format!(
                        "<feTurbulence type=\"fractalNoise\" baseFrequency=\"0.9\" numOctaves=\"2\" seed=\"{}\" result=\"{noise}\"/>",
                        jnum(jget(fx, "seed"), 1.0).floor() as i64
                    ));
                    prims.push(format!(
                        "<feColorMatrix in=\"{noise}\" type=\"saturate\" values=\"0\" result=\"{gray}\"/>"
                    ));
                    prims.push(format!(
                        "<feComponentTransfer in=\"{gray}\" result=\"{alpha}\"><feFuncA type=\"linear\" slope=\"{}\"/></feComponentTransfer>",
                        fmt_num(clamp(jnum(jget(fx, "amount"), 0.0), 0.0, 1.0))
                    ));
                    prims.push(format!(
                        "<feBlend in=\"{input}\" in2=\"{alpha}\" mode=\"overlay\" result=\"{out}\"/>"
                    ));
                    input = out;
                }
                "outline" => {
                    let grow = format!("{out}_g");
                    let flood = format!("{out}_f");
                    let merged = format!("{out}_m");
                    let width = jnum(jget(fx, "width"), 3.0).max(0.0);
                    prims.push(format!(
                        "<feMorphology in=\"{input}\" operator=\"dilate\" radius=\"{}\" result=\"{grow}\"/>",
                        fmt_num(width)
                    ));
                    prims.push(format!(
                        "<feFlood flood-color=\"{}\" flood-opacity=\"{}\" result=\"{flood}\"/>",
                        esc(&jstr(jget(fx, "color"), "#ffffff")),
                        fmt_num(clamp(jnum(jget(fx, "opacity"), 1.0), 0.0, 1.0))
                    ));
                    prims.push(format!(
                        "<feComposite in=\"{flood}\" in2=\"{grow}\" operator=\"in\" result=\"{out}_s\"/>"
                    ));
                    prims.push(format!(
                        "<feMerge result=\"{merged}\"><feMergeNode in=\"{out}_s\"/><feMergeNode in=\"{input}\"/></feMerge>"
                    ));
                    input = merged;
                }
                "innerShadow" => {
                    let inv = format!("{out}_i");
                    let blur = format!("{out}_b");
                    let flood = format!("{out}_f");
                    let comp2 = format!("{out}_c");
                    prims.push(format!(
                        "<feComponentTransfer in=\"{input}\" result=\"{inv}\"><feFuncA type=\"table\" tableValues=\"1 0\"/></feComponentTransfer>"
                    ));
                    prims.push(format!(
                        "<feGaussianBlur in=\"{inv}\" stdDeviation=\"{}\" result=\"{blur}\"/>",
                        fmt_num(jnum(jget(fx, "blur"), 5.0).max(0.0))
                    ));
                    prims.push(format!(
                        "<feOffset in=\"{blur}\" dx=\"{}\" dy=\"{}\" result=\"{out}_o\"/>",
                        fmt_num(jnum(jget(fx, "dx"), 4.0)),
                        fmt_num(jnum(jget(fx, "dy"), 4.0))
                    ));
                    prims.push(format!(
                        "<feFlood flood-color=\"{}\" flood-opacity=\"{}\" result=\"{flood}\"/>",
                        esc(&jstr(jget(fx, "color"), "#000000")),
                        fmt_num(clamp(jnum(jget(fx, "opacity"), 0.6), 0.0, 1.0))
                    ));
                    prims.push(format!(
                        "<feComposite in=\"{flood}\" in2=\"{out}_o\" operator=\"in\" result=\"{comp2}\"/>"
                    ));
                    prims.push(format!(
                        "<feMerge result=\"{out}\"><feMergeNode in=\"{input}\"/><feMergeNode in=\"{comp2}\"/></feMerge>"
                    ));
                    input = out;
                }
                "posterize" => {
                    let levels = jnum(jget(fx, "levels"), 6.0).round().max(2.0) as i64;
                    let step = 1.0 / (levels - 1) as f64;
                    let table: Vec<String> = (0..levels)
                        .map(|i| r(i as f64 * step, 5))
                        .collect();
                    prims.push(format!(
                        "<feComponentTransfer in=\"{input}\" result=\"{out}\"><feFuncR type=\"discrete\" tableValues=\"{}\"/><feFuncG type=\"discrete\" tableValues=\"{}\"/><feFuncB type=\"discrete\" tableValues=\"{}\"/></feComponentTransfer>",
                        table.join(" "),
                        table.join(" "),
                        table.join(" ")
                    ));
                    input = out;
                }
                _ => {}
            }
        }
        self.defs.push(format!(
            "<filter id=\"{id}\" x=\"-50%\" y=\"-50%\" width=\"200%\" height=\"200%\">{}</filter>",
            prims.join("")
        ));
        Ok(Some(id))
    }

    fn layer_filter(&mut self, layer: &Json, t: f64, comp: &Json) -> Result<Option<String>> {
        let Some(effects) = layer.get("effects").and_then(Json::as_arr) else {
            return Ok(None);
        };
        if effects.is_empty() {
            return Ok(None);
        }
        self.effect_filter(effects, t, comp, Some(layer), "fx")
    }

    /* ---------------- masks ---------------- */

    fn layer_masks(
        &mut self,
        layer: &Json,
        t: f64,
        comp: &Json,
    ) -> Result<(Option<String>, Vec<String>)> {
        let Some(masks) = layer.get("masks").and_then(Json::as_arr) else {
            return Ok((None, Vec::new()));
        };
        if masks.is_empty() {
            return Ok((None, Vec::new()));
        }
        let w = jnum(jget(comp, "width"), 0.0);
        let h = jnum(jget(comp, "height"), 0.0);
        let bx = (-w, -h, w * 3.0, h * 3.0);
        let mut main_shapes: Vec<String> = Vec::new();
        let mut intersects: Vec<String> = Vec::new();

        for (i, mask) in masks.iter().enumerate() {
            let inverted = jget(mask, "inverted").as_bool() == Some(true);
            let mode = jstr(jget(mask, "mode"), "add");
            if mode == "intersect" || inverted {
                let color = if inverted { "#000000" } else { "#ffffff" };
                let mut shape = self.mask_group(layer, mask, i, t, comp, color)?;
                let id = self.next_id("mask");
                let bg = if inverted { "#ffffff" } else { "#000000" };
                self.defs.push(format!(
                    "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\">\
                     <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{bg}\"/>{shape}</mask>",
                    r(bx.0, 3),
                    r(bx.1, 3),
                    r(bx.2, 3),
                    r(bx.3, 3),
                    r(bx.0, 3),
                    r(bx.1, 3),
                    r(bx.2, 3),
                    r(bx.3, 3)
                ));
                intersects.push(id);
                shape.clear();
            } else {
                main_shapes.push(self.mask_group(
                    layer,
                    mask,
                    i,
                    t,
                    comp,
                    if mode == "subtract" { "#000000" } else { "#ffffff" },
                )?);
            }
        }

        let mut main_mask = None;
        if !main_shapes.is_empty() {
            let id = self.next_id("mask");
            self.defs.push(format!(
                "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\">\
                 <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#000000\"/>{}</mask>",
                r(bx.0, 3),
                r(bx.1, 3),
                r(bx.2, 3),
                r(bx.3, 3),
                r(bx.0, 3),
                r(bx.1, 3),
                r(bx.2, 3),
                r(bx.3, 3),
                main_shapes.join("")
            ));
            main_mask = Some(id);
        }
        Ok((main_mask, intersects))
    }

    fn mask_group(
        &mut self,
        layer: &Json,
        mask: &Json,
        index: usize,
        t: f64,
        comp: &Json,
        color: &str,
    ) -> Result<String> {
        let feather = self
            .sample_num(layer, &format!("masks[{index}].feather"), t, comp)?
            .unwrap_or_else(|| jnum(jget(mask, "feather"), 0.0));
        let opacity = clamp(
            self.sample_num(layer, &format!("masks[{index}].opacity"), t, comp)?
                .unwrap_or_else(|| jnum(jget(mask, "opacity"), 1.0)),
            0.0,
            1.0,
        );
        let mut shape = self.mask_shape(layer, mask, index, t, comp, color)?;
        if feather > 0.0 {
            let fid = self.next_id("maskblur");
            self.defs.push(format!(
                "<filter id=\"{fid}\" x=\"-30%\" y=\"-30%\" width=\"160%\" height=\"160%\"><feGaussianBlur stdDeviation=\"{}\"/></filter>",
                fmt_num(feather)
            ));
            shape = format!("<g filter=\"url(#{fid})\">{shape}</g>");
        }
        Ok(format!("<g opacity=\"{}\">{shape}</g>", r(opacity, 4)))
    }

    fn mask_shape(
        &mut self,
        layer: &Json,
        mask: &Json,
        index: usize,
        t: f64,
        comp: &Json,
        color: &str,
    ) -> Result<String> {
        let w = self
            .sample_num(layer, &format!("masks[{index}].width"), t, comp)?
            .unwrap_or_else(|| jnum(jget(mask, "width"), 0.0));
        let h = self
            .sample_num(layer, &format!("masks[{index}].height"), t, comp)?
            .unwrap_or_else(|| jnum(jget(mask, "height"), 0.0));
        let offset = mask.get("offset").and_then(Json::as_arr);
        let x = -w / 2.0 + offset.and_then(|a| a.first()).and_then(Json::as_f64).unwrap_or(0.0);
        let y = -h / 2.0 + offset.and_then(|a| a.get(1)).and_then(Json::as_f64).unwrap_or(0.0);
        let kind = jstr(jget(mask, "kind"), "");
        Ok(match kind.as_str() {
            "rect" => format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\"/>",
                r(x, 3),
                r(y, 3),
                r(w, 3),
                r(h, 3),
                r(jnum(jget(mask, "radius"), 0.0), 3),
                esc(color)
            ),
            "ellipse" => format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" fill=\"{}\"/>",
                r(x + w / 2.0, 3),
                r(y + h / 2.0, 3),
                r(w / 2.0, 3),
                r(h / 2.0, 3),
                esc(color)
            ),
            "path" => format!(
                "<path d=\"{}\" fill=\"{}\" transform=\"translate({},{}) scale({},{})\"/>",
                esc(&jstr(jget(mask, "path"), "")),
                esc(color),
                r(x, 3),
                r(y, 3),
                r(w / 100.0, 6),
                r(h / 100.0, 6)
            ),
            _ => String::new(),
        })
    }
}

/* ---------------- small helpers ---------------- */

struct Record {
    ch: String,
    line: usize,
    x: f64,
    advance: f64,
    index: usize,
}

#[derive(Default)]
struct CharState {
    dx: f64,
    dy: f64,
    sx: f64,
    sy: f64,
    rotation: f64,
    opacity: f64,
    color: Option<String>,
    color_w: f64,
    tracking: f64,
    blur: f64,
}

fn value_str(v: &Json) -> String {
    match v {
        Json::Str(s) => s.clone(),
        Json::Num(n) => fmt_num(*n),
        Json::Int(i) => i.to_string(),
        Json::Bool(b) => b.to_string(),
        Json::Null => String::new(),
        other => other.stringify(),
    }
}

fn text_anchor(text: &Json) -> &'static str {
    match jget(text, "align").as_str() {
        Some("left") => "start",
        Some("right") => "end",
        _ => "middle",
    }
}

fn text_stroke_attrs(text: &Json) -> String {
    match text.get("stroke").filter(|s| truthy(s)) {
        Some(stroke) if !stroke.is_null() => {
            let s = if stroke.as_bool() == Some(true) {
                Json::obj()
            } else {
                stroke.clone()
            };
            format!(
                " stroke=\"{}\" stroke-width=\"{}\" paint-order=\"stroke fill\" stroke-linejoin=\"round\"",
                esc(&jstr(jget(&s, "color"), "#000000")),
                fmt_num(jnum(jget(&s, "width"), 1.0))
            )
        }
        _ => String::new(),
    }
}

fn ease_is_hold(ease: Option<&Json>) -> bool {
    let s = match ease {
        Some(Json::Str(s)) => s.to_ascii_lowercase(),
        Some(other) => other.stringify().to_ascii_lowercase(),
        None => return false,
    };
    s.contains("hold") || s.contains("step") || s.contains("none")
}

fn mix_color(a: &str, b: &str, t: f64) -> String {
    let ca = hex_rgb(a);
    let cb = hex_rgb(b);
    let mix = |x: f64, y: f64| -> u8 {
        (255.0 * clamp(x + (y - x) * clamp(t, 0.0, 1.0), 0.0, 1.0)).round() as u8
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        mix(ca[0], cb[0]),
        mix(ca[1], cb[1]),
        mix(ca[2], cb[2])
    )
}

fn parse_points(list: &[Json]) -> Vec<[f64; 2]> {
    list.iter()
        .filter_map(|p| {
            p.as_arr().map(|a| {
                [
                    a.first().and_then(Json::as_f64).unwrap_or(0.0),
                    a.get(1).and_then(Json::as_f64).unwrap_or(0.0),
                ]
            })
        })
        .collect()
}

fn regular_polygon(w: f64, h: f64, sides: f64) -> Vec<[f64; 2]> {
    let cx = w / 2.0;
    let cy = h / 2.0;
    let mut pts = Vec::new();
    let n = sides.max(3.0).round() as i64;
    for i in 0..n {
        let a = (i as f64 / n as f64) * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
        pts.push([cx + a.cos() * cx, cy + a.sin() * cy]);
    }
    pts
}

fn star_points(w: f64, h: f64, sides: f64, inner: f64) -> Vec<[f64; 2]> {
    let cx = w / 2.0;
    let cy = h / 2.0;
    let n = sides.max(3.0).round() as i64;
    let mut pts = Vec::new();
    for i in 0..n * 2 {
        let a = (i as f64 / (n * 2) as f64) * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
        let radius = if i % 2 == 0 { 1.0 } else { clamp(inner, 0.05, 1.0) };
        pts.push([cx + a.cos() * cx * radius, cy + a.sin() * cy * radius]);
    }
    pts
}

fn offset_points(points: &[[f64; 2]], dx: f64, dy: f64) -> String {
    points
        .iter()
        .map(|[x, y]| format!("{},{}", r(x + dx, 3), r(y + dy, 3)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn wrap_text(value: &str, max_width: Option<f64>, size: f64, weight: &str, tracking: f64) -> Vec<String> {
    let raw: Vec<&str> = value.split('\n').collect();
    let Some(max_width) = max_width else {
        return raw.iter().map(|s| s.to_string()).collect();
    };
    let mut lines = Vec::new();
    for para in raw {
        let words: Vec<&str> = para.split_whitespace().collect();
        if words.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut line = words[0].to_string();
        for word in &words[1..] {
            let candidate = format!("{line} {word}");
            if estimate_width(&candidate, size, weight, tracking) <= max_width {
                line = candidate;
            } else {
                lines.push(line);
                line = (*word).to_string();
            }
        }
        lines.push(line);
    }
    lines
}

pub fn estimate_width(value: &str, size: f64, weight: &str, tracking: f64) -> f64 {
    let mut units = 0.0;
    for ch in value.chars() {
        if ch == ' ' || "ilj|!.,;:'".contains(ch) {
            units += 0.28;
        } else if "mwMW".contains(ch) {
            units += 0.88;
        } else if ch == 'r' || ch == 't' || ch == 'f' {
            units += 0.38;
        } else if ch.is_ascii_uppercase() {
            units += 0.66;
        } else if ch.is_ascii_digit() {
            units += 0.56;
        } else {
            units += 0.54;
        }
        if size != 0.0 {
            units += tracking / size;
        }
    }
    let bold = if weight.contains("bold") || weight_heavy(weight) {
        1.04
    } else {
        1.0
    };
    units * size * bold
}

fn weight_heavy(weight: &str) -> bool {
    weight
        .parse::<i64>()
        .map(|n| (600..=900).contains(&n))
        .unwrap_or(false)
}

/* ---------------- data URIs ---------------- */

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

fn data_uri(file: &Path) -> Result<String> {
    let bytes = fs::read(file)
        .map_err(|e| LogicError::io(format!("cannot read {}: {e}", file.display())))?;
    Ok(format!(
        "data:{};base64,{}",
        mime_for(file),
        base64(&bytes)
    ))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/* ---------------- entry point ---------------- */

pub struct FrameOptions {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub frame_index: i64,
    pub fps: f64,
}

impl Default for FrameOptions {
    fn default() -> Self {
        FrameOptions {
            width: None,
            height: None,
            frame_index: 0,
            fps: 0.0,
        }
    }
}

pub fn render_frame_svg(
    project: &Project,
    comp: &Json,
    time: f64,
    assets: Assets,
    options: &FrameOptions,
) -> Result<String> {
    let duration = jnum(jget(comp, "duration"), 0.0);
    if time < 0.0 || time > duration + 1e-9 {
        return Err(LogicError::invalid(format!(
            "time {time}s is outside the composition (0–{duration}s)"
        )));
    }
    let mut scene = Scene::new(project, assets, options.frame_index, options.fps);
    let body = scene.build(comp, time, 0, &[])?;
    let out_w = options
        .width
        .filter(|v| *v != 0.0)
        .unwrap_or_else(|| jnum(jget(comp, "width"), 1920.0));
    let out_h = options
        .height
        .filter(|v| *v != 0.0)
        .unwrap_or_else(|| jnum(jget(comp, "height"), 1080.0));
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\"><defs>{}</defs>{}</svg>",
        r(out_w, 3),
        r(out_h, 3),
        r(jnum(jget(comp, "width"), 1920.0), 3),
        r(jnum(jget(comp, "height"), 1080.0), 3),
        scene.defs.join(""),
        body
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{default_comp, default_project};

    fn project_with_comp(comp: Json) -> (Project, Json) {
        let mut data = default_project("test");
        data.set("comps", Json::Arr(vec![comp]));
        let project = Project {
            file: PathBuf::from("/tmp/x/motion.json"),
            dir: PathBuf::from("/tmp/x"),
            data,
        };
        let comp = project.data.get("comps").and_then(Json::as_arr).unwrap()[0].clone();
        (project, comp)
    }

    #[test]
    fn solid_scene_has_background_and_rect() {
        let comp = default_comp("main", "Main");
        let (project, comp) = project_with_comp(comp);
        let svg = render_frame_svg(
            &project,
            &comp,
            0.0,
            Assets::new(),
            &FrameOptions::default(),
        )
        .unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("<rect"));
        assert!(svg.contains("</svg>"));
    }

    #[test]
    fn text_wraps_at_max_width() {
        let lines = wrap_text(
            "the quick brown fox jumps",
            Some(120.0),
            20.0,
            "normal",
            0.0,
        );
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| !l.is_empty()));
    }

    #[test]
    fn star_has_twice_the_points() {
        assert_eq!(star_points(100.0, 100.0, 5.0, 0.5).len(), 10);
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b"hello"), "aGVsbG8=");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
    }

    #[test]
    fn time_outside_comp_errors() {
        let comp = default_comp("main", "Main");
        let (project, comp) = project_with_comp(comp);
        let err = render_frame_svg(
            &project,
            &comp,
            999.0,
            Assets::new(),
            &FrameOptions::default(),
        );
        assert!(err.is_err());
    }
}
