import fs from "node:fs";
import path from "node:path";
import {
  LogicError,
  clamp,
  clone,
  easingFor,
  getPath,
  hasPath,
  isNumericValue,
  normColor,
  normFill,
  round,
  setPath,
  shortId,
  splitPath,
} from "./util.js";
import { probe } from "./ffmpeg.js";
import { EFFECTS, effectDefaults } from "./effects.js";
import { animatablePaths, checkExpression, normalizeKeyframes } from "./anim.js";

export const VERSION = 1;
export const PROJECT_FILE = "project.json";
export const STATE_DIR = ".logic-motion";
export const LAYER_TYPES = [
  "solid", "shape", "text", "image", "video", "precomp", "audio",
  "null", "adjustment", "camera", "particles",
];
export const SHAPE_KINDS = ["rect", "ellipse", "polygon", "star", "line", "path"];
export const MASK_KINDS = ["rect", "ellipse", "path"];
export const MASK_MODES = ["add", "subtract", "intersect"];
export const FITS = ["contain", "cover", "fill", "none"];
export const PARTICLE_SHAPES = ["circle", "ellipse", "rect", "star"];
export const TEXT_RANGE_UNITS = ["characters", "words", "lines"];
export const BLENDS = [
  "normal", "multiply", "screen", "overlay", "darken", "lighten",
  "color-dodge", "color-burn", "hard-light", "soft-light", "difference",
  "exclusion", "hue", "saturation", "color", "luminosity",
];
export const TEXT_ALIGNS = ["left", "center", "right"];
export const TEXT_BASELINES = ["top", "middle", "bottom"];
export const FONT_WEIGHTS = ["normal", "bold", "100", "200", "300", "400", "500", "600", "700", "800", "900"];

export function defaultProject(name = "untitled") {
  return {
    version: VERSION,
    name,
    created: new Date().toISOString(),
    modified: new Date().toISOString(),
    settings: { jobs: 0, cache: STATE_DIR },
    comps: [defaultComp("main", name)],
  };
}

export function defaultComp(id = "main", name = "Main") {
  return {
    id,
    name: name === "untitled" ? "Main" : name,
    width: 1920,
    height: 1080,
    fps: 30,
    duration: 10,
    background: "#0b0b12",
    layers: [],
  };
}

export function createProject(dir, options = {}) {
  const abs = path.resolve(dir || process.cwd());
  fs.mkdirSync(abs, { recursive: true });
  const file = path.join(abs, PROJECT_FILE);
  if (fs.existsSync(file)) throw new LogicError(`a project already exists: ${file}`);
  const name = options.name || path.basename(abs);
  const data = defaultProject(name);
  const comp = data.comps[0];
  if (options.width) comp.width = Number(options.width);
  if (options.height) comp.height = Number(options.height);
  if (options.fps) comp.fps = Number(options.fps);
  if (options.duration) comp.duration = Number(options.duration);
  if (options.background) comp.background = normFill(options.background);
  if (options.compId || options.compName) {
    comp.id = options.compId || "main";
    comp.name = options.compName || comp.name;
  }
  data.name = name;
  const project = new Project(file, data);
  project.save();
  return project;
}

export class Project {
  constructor(file, data) {
    this.file = file;
    this.dir = path.dirname(file);
    this.data = data;
  }

  static load(file) {
    let raw;
    try {
      raw = fs.readFileSync(file, "utf8");
    } catch (e) {
      throw new LogicError(`cannot read project: ${e.message}`);
    }
    let data;
    try {
      data = JSON.parse(raw);
    } catch (e) {
      throw new LogicError(`${path.basename(file)} is not valid JSON: ${e.message}`);
    }
    validateProject(data);
    return new Project(file, data);
  }

  save() {
    this.data.modified = new Date().toISOString();
    validateProject(this.data);
    const tmp = `${this.file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(this.data, null, 2) + "\n");
    fs.renameSync(tmp, this.file);
    return this;
  }

  get comps() {
    return this.data.comps;
  }

  comp(idOrName) {
    return resolveComp(this.data, idOrName);
  }

  resolve(p) {
    return path.isAbsolute(p) ? p : path.resolve(this.dir, p);
  }

  relativize(p) {
    const abs = path.resolve(p);
    const rel = path.relative(this.dir, abs);
    if (rel.startsWith("..") || path.isAbsolute(rel)) return abs;
    return rel;
  }

  cacheDir() {
    return path.join(this.dir, this.data.settings?.cache || STATE_DIR);
  }

  settings() {
    if (!this.data.settings) this.data.settings = { jobs: 0, cache: STATE_DIR };
    return this.data.settings;
  }

  // ----- undo -----

  historyDir() {
    return path.join(this.cacheDir(), "undo");
  }

  snapshot(label = "edit") {
    const dir = this.historyDir();
    fs.mkdirSync(dir, { recursive: true });
    const files = fs.readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
    const n = String(files.length + 1).padStart(4, "0");
    const safe = String(label).replace(/[^\w-]+/g, "-").slice(0, 40) || "edit";
    const name = `${n}-${Date.now()}-${safe}.json`;
    fs.writeFileSync(path.join(dir, name), JSON.stringify(this.data, null, 2));
    const after = fs.readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
    while (after.length > 100) {
      try {
        fs.unlinkSync(path.join(dir, after.shift()));
      } catch {}
    }
    return name;
  }

  undo() {
    const dir = this.historyDir();
    if (!fs.existsSync(dir)) throw new LogicError("nothing to undo");
    const files = fs.readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
    if (!files.length) throw new LogicError("nothing to undo");
    const last = files[files.length - 1];
    const data = JSON.parse(fs.readFileSync(path.join(dir, last), "utf8"));
    fs.unlinkSync(path.join(dir, last));
    validateProject(data);
    this.data = data;
    this.save();
    return last;
  }
}

export function findProjectFile(startDir = process.cwd(), explicit = null) {
  const tryPath = (p) => {
    const abs = path.resolve(p);
    if (fs.existsSync(abs) && fs.statSync(abs).isFile()) return abs;
    const joined = path.join(abs, PROJECT_FILE);
    if (fs.existsSync(joined)) return joined;
    return null;
  };

  if (explicit) {
    const found = tryPath(explicit);
    if (!found) throw new LogicError(`no project at ${path.resolve(explicit)} (looked for ${PROJECT_FILE})`);
    return found;
  }
  if (process.env.LOGIC_MOTION_PROJECT) {
    const found = tryPath(process.env.LOGIC_MOTION_PROJECT);
    if (!found) throw new LogicError(`LOGIC_MOTION_PROJECT does not point to a project: ${process.env.LOGIC_MOTION_PROJECT}`);
    return found;
  }
  let dir = path.resolve(startDir);
  for (;;) {
    const candidate = path.join(dir, PROJECT_FILE);
    if (fs.existsSync(candidate)) return candidate;
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  return null;
}

export function loadProject(explicit = null) {
  const file = findProjectFile(process.cwd(), explicit);
  if (!file) throw new LogicError("no project here. Run: lm init");
  return Project.load(file);
}

/* ------------------------------------------------------------------ */
/*  Resolve                                                            */
/* ------------------------------------------------------------------ */

export function resolveComp(data, idOrName) {
  const comps = data.comps || [];
  if (!comps.length) throw new LogicError("project has no compositions");
  if (idOrName === undefined || idOrName === null || idOrName === "") return comps[0];
  const key = String(idOrName);
  const byId = comps.find((c) => c.id === key);
  if (byId) return byId;
  const byName = comps.find((c) => c.name.toLowerCase() === key.toLowerCase());
  if (byName) return byName;
  throw new LogicError(`no composition "${key}". Compositions: ${comps.map((c) => c.id).join(", ")}`);
}

export function resolveLayer(comp, idOrName) {
  const layers = comp.layers || [];
  if (!layers.length) throw new LogicError(`composition "${comp.id}" has no layers`);
  const key = String(idOrName);
  const byId = layers.find((l) => l.id === key);
  if (byId) return byId;
  const byName = layers.find((l) => String(l.name).toLowerCase() === key.toLowerCase());
  if (byName) return byName;
  const m = key.match(/^#?(\d+)$/);
  if (m) {
    const idx = Number(m[1]) - 1;
    if (idx >= 0 && idx < layers.length) return layers[idx];
  }
  throw new LogicError(
    `no layer "${key}". Layers: ${layers.map((l, i) => `${i + 1}:${l.id}`).join(", ")}`,
  );
}

export function layerIndex(comp, layer) {
  const i = comp.layers.findIndex((l) => l.id === layer.id);
  if (i === -1) throw new LogicError(`layer ${layer.id} is not in ${comp.id}`);
  return i;
}

/* ------------------------------------------------------------------ */
/*  Create layers                                                      */
/* ------------------------------------------------------------------ */

export function makeLayer(project, comp, spec) {
  const type = String(spec.type || "").toLowerCase();
  if (!LAYER_TYPES.includes(type)) {
    throw new LogicError(`unknown layer type "${spec.type}". Known: ${LAYER_TYPES.join(", ")}`);
  }
  const start = Number(spec.start ?? spec.at ?? 0);
  if (!Number.isFinite(start)) throw new LogicError("layer start must be a number");
  const inPoint = Number(spec.in ?? spec.from ?? 0);
  if (!Number.isFinite(inPoint) || inPoint < 0) throw new LogicError("layer in-point must be >= 0");
  const speed = Number(spec.speed ?? 1);
  if (!Number.isFinite(speed) || speed <= 0) throw new LogicError("layer speed must be greater than 0");

  const layer = {
    id: spec.id || uniqueLayerId(comp),
    name: spec.name || "",
    type,
    start: round(start, 4),
    duration: Math.max(0.01, Number(comp.duration) - start),
    in: round(inPoint, 4),
    speed: round(speed, 4),
    enabled: spec.enabled !== false,
    blend: spec.blend || "normal",
    parent: spec.parent || null,
    transform: {
      anchor: [0, 0],
      position: [comp.width / 2, comp.height / 2],
      scale: [1, 1],
      rotation: 0,
      opacity: 1,
      z: type === "camera" ? 1000 : 0,
      ...(spec.transform || {}),
    },
    keyframes: {},
    expressions: {},
    effects: [],
    masks: [],
    matte: null,
  };

  if (spec.z !== undefined) layer.transform.z = Number(spec.z);
  if (spec.guide === true) layer.guide = true;
  if (spec.solo === true) layer.solo = true;
  if (spec.markers) layer.markers = normalizeMarkers(spec.markers, "layer.markers");
  if (spec.posterizeTime !== undefined && spec.posterizeTime !== null) {
    layer.posterizeTime = Number(spec.posterizeTime);
    if (!(layer.posterizeTime > 0)) throw new LogicError("posterizeTime must be > 0");
  }
  if (spec.motionBlur !== undefined && spec.motionBlur !== null && spec.motionBlur !== false) {
    layer.motionBlur = normalizeMotionBlur(spec.motionBlur);
  }

  if (!BLENDS.includes(layer.blend)) throw new LogicError(`unknown blend mode "${layer.blend}". Known: ${BLENDS.join(", ")}`);

  let sourceDuration = 0;
  let naturalWidth = 0;
  let naturalHeight = 0;

  if (type === "text") {
    const tx = spec.text && typeof spec.text === "object" ? { ...spec, ...spec.text } : spec;
    layer.text = {
      value: (typeof spec.text === "string" ? spec.text : null) ?? tx.value ?? "Text",
      font: tx.font || "Droid Sans",
      size: Number(tx.size ?? tx.fontSize ?? 72),
      weight: String(tx.weight || "normal"),
      style: tx.style || "normal",
      color: normColor(tx.color || "#ffffff"),
      align: tx.align || "center",
      baseline: tx.baseline || "middle",
      lineHeight: Number(tx.lineHeight ?? 1.2),
      letterSpacing: Number(tx.letterSpacing ?? tx.tracking ?? 0),
      maxWidth: tx.maxWidth === undefined || tx.maxWidth === null ? null : Number(tx.maxWidth),
      stroke: normalizeTextStroke(tx.stroke, tx.strokeWidth),
      shadow: tx.shadow ? normalizeTextShadow(tx.shadow) : null,
      path: tx.textPath ?? tx.textPathData ?? tx.path ?? null,
      pathOffset: Number(tx.pathOffset ?? 0),
      animators: normalizeTextAnimators(tx.animators || []),
    };
    if (!TEXT_ALIGNS.includes(layer.text.align)) throw new LogicError(`align must be one of ${TEXT_ALIGNS.join(", ")}`);
    if (!TEXT_BASELINES.includes(layer.text.baseline)) throw new LogicError(`baseline must be one of ${TEXT_BASELINES.join(", ")}`);
    if (!(layer.text.size > 0)) throw new LogicError("text size must be > 0");
    if (layer.text.maxWidth !== null && !(layer.text.maxWidth > 0)) throw new LogicError("text maxWidth must be > 0");
    if (layer.text.path !== null && typeof layer.text.path !== "string") throw new LogicError("text.path must be SVG path data");
    layer.name = layer.name || String(layer.text.value).slice(0, 32) || "Text";
  } else if (type === "solid") {
    const sd = spec.solid && typeof spec.solid === "object" ? { ...spec, ...spec.solid } : spec;
    layer.solid = {
      width: Number(sd.width ?? comp.width),
      height: Number(sd.height ?? comp.height),
      color: normColor(sd.color || sd.fill || "#ffffff"),
      radius: Number(sd.radius ?? 0),
    };
    layer.name = layer.name || "Solid";
  } else if (type === "shape") {
    const sh = spec.shape && typeof spec.shape === "object" ? { ...spec, ...spec.shape } : spec;
    const kind = (typeof spec.shape === "string" ? spec.shape : null)
      || (typeof sh.kind === "string" ? sh.kind : null)
      || (typeof sh.shape === "string" ? sh.shape : null)
      || "rect";
    if (!SHAPE_KINDS.includes(kind)) throw new LogicError(`unknown shape "${kind}". Known: ${SHAPE_KINDS.join(", ")}`);
    layer.shape = {
      kind,
      width: Number(sh.width ?? 400),
      height: Number(sh.height ?? 400),
      radius: Number(sh.radius ?? 0),
      sides: Number(sh.sides ?? 6),
      innerRadius: Number(sh.innerRadius ?? sh.inner ?? 0.5),
      points: sh.points || null,
      path: sh.path || null,
      fill: normFill(sh.fill ?? sh.color ?? "#ff3366"),
      stroke: sh.stroke ? normColor(sh.stroke) : null,
      strokeWidth: Number(sh.strokeWidth ?? 0),
      dash: sh.dash || null,
      linecap: sh.linecap || "round",
      offset: Array.isArray(sh.offset) ? sh.offset.map(Number) : typeof sh.offset === "string" ? sh.offset.split(",").map(Number) : [0, 0],
      trim: sh.trim ? normalizeTrim(sh.trim) : null,
      repeat: sh.repeat ? normalizeRepeat(sh.repeat) : null,
    };
    if (!(layer.shape.width > 0) || !(layer.shape.height > 0)) throw new LogicError("shape width and height must be > 0");
    if (kind === "path" && !layer.shape.path) throw new LogicError('shape kind "path" needs --path "M..."');
    const label = kind === "rect" ? "Rectangle" : kind[0].toUpperCase() + kind.slice(1);
    layer.name = layer.name || label;
  } else if (type === "image" || type === "video") {
    if (!spec.src) throw new LogicError(`${type} layer needs a source file: --src <file>`);
    const abs = project.resolve(spec.src);
    const info = probe(abs);
    if (!info.hasVideo) throw new LogicError(`not a ${type === "image" ? "picture" : "video"}: ${spec.src}`);
    naturalWidth = info.width || 0;
    naturalHeight = info.height || 0;
    if (!naturalWidth || !naturalHeight) throw new LogicError(`could not read the dimensions of ${spec.src}`);
    sourceDuration = info.duration;
    layer.media = {
      src: project.relativize(abs),
      width: Number(spec.width ?? naturalWidth),
      height: Number(spec.height ?? naturalHeight),
      fit: spec.fit || "contain",
      sourceDuration: info.duration,
      sourceWidth: naturalWidth,
      sourceHeight: naturalHeight,
      hasAudio: info.hasAudio,
    };
    if (!FITS.includes(layer.media.fit)) throw new LogicError(`fit must be one of ${FITS.join(", ")}`);
    if (!(layer.media.width > 0) || !(layer.media.height > 0)) throw new LogicError("media width and height must be > 0");
    layer.name = layer.name || path.basename(abs);
    if (info.hasAudio) {
      layer.audio = normalizeAudioSettings(audioSpecFor(spec));
    }
    layer.transform.anchor = [layer.media.width / 2, layer.media.height / 2];
  } else if (type === "precomp") {
    const compId = spec.precomp || spec.comp;
    if (!compId) throw new LogicError("precomp layer needs --precomp <comp id>");
    const sub = resolveComp(project.data, compId);
    if (sub.id === comp.id) throw new LogicError("a composition cannot contain itself");
    layer.precomp = { comp: sub.id };
    sourceDuration = sub.duration;
    layer.transform.anchor = [sub.width / 2, sub.height / 2];
    layer.name = layer.name || sub.name;
  } else if (type === "null") {
    layer.transform.anchor = [0, 0];
    layer.name = layer.name || "Null";
  } else if (type === "adjustment") {
    layer.transform.anchor = [0, 0];
    layer.name = layer.name || "Adjustment";
  } else if (type === "camera") {
    const cam = spec.camera && typeof spec.camera === "object" ? spec.camera : spec;
    layer.camera = {
      zoom: Number(cam.zoom ?? 1000),
      focus: Number(cam.focus ?? 1000),
      aperture: Number(cam.aperture ?? 0),
    };
    layer.transform.anchor = [0, 0];
    if (!(layer.camera.zoom > 0)) throw new LogicError("camera zoom must be > 0");
    if (!(layer.camera.focus > 0)) throw new LogicError("camera focus must be > 0");
    if (!(layer.camera.aperture >= 0)) throw new LogicError("camera aperture must be >= 0");
    layer.name = layer.name || "Camera";
  } else if (type === "particles") {
    layer.particles = normalizeParticles(spec.particles || spec);
    layer.transform.anchor = [0, 0];
    layer.name = layer.name || "Particles";
  } else if (type === "audio") {
    if (!spec.src) throw new LogicError("audio layer needs a source file: --src <file>");
    const abs = project.resolve(spec.src);
    const info = probe(abs);
    if (!info.hasAudio) throw new LogicError(`no audio stream in ${spec.src}`);
    sourceDuration = info.duration;
    layer.audio = normalizeAudioSettings(audioSpecFor(spec));
    layer.audio.src = project.relativize(abs);
    layer.name = layer.name || path.basename(abs);
  }

  // duration
  if (spec.duration !== undefined && spec.duration !== null) {
    layer.duration = Number(spec.duration);
  } else if (type === "precomp") {
    layer.duration = sourceDuration || comp.duration;
  } else if (type === "video" || type === "audio") {
    const remaining = Math.max(0, (sourceDuration - inPoint) / speed);
    if (remaining <= 0) throw new LogicError(`in-point ${inPoint}s is at or past the end of ${path.basename(spec.src)} (${sourceDuration}s)`);
    layer.duration = remaining;
  } else {
    const remaining = Number(comp.duration) - start;
    layer.duration = remaining > 0 ? remaining : Number(comp.duration);
  }
  layer.duration = round(layer.duration, 4);
  if (!(layer.duration > 0)) throw new LogicError("layer duration must be > 0");

  // source bounds
  if ((type === "video" || type === "audio") && sourceDuration > 0) {
    const consumed = layer.duration * layer.speed;
    if (layer.in + consumed > sourceDuration + 0.06) {
      const max = Math.max(0, round((sourceDuration - layer.in) / layer.speed, 3));
      throw new LogicError(
        `${type} runs past the end of ${path.basename(spec.src)}: need ${round(consumed, 3)}s from ${layer.in}s, source is ${round(sourceDuration, 3)}s (max duration ${max}s)`,
      );
    }
  }

  // position defaults
  if (spec.position !== undefined) layer.transform.position = toVec2(spec.position, "position");
  if (spec.anchor !== undefined) layer.transform.anchor = toVec2(spec.anchor, "anchor");
  if (spec.scale !== undefined) layer.transform.scale = toVec2(spec.scale, "scale");
  if (spec.rotation !== undefined) layer.transform.rotation = Number(spec.rotation);
  if (spec.opacity !== undefined) layer.transform.opacity = Number(spec.opacity);

  // effects / masks / animation
  layer.effects = (spec.effects || []).map((fx) => buildEffect(fx.type, fx));
  layer.masks = (spec.masks || []).map((m, i) => normalizeMask(m, i));
  layer.matte = spec.matte ? { source: String(spec.matte.source || spec.matte.from), mode: spec.matte.mode || "alpha" } : null;

  if (spec.keyframes) {
    for (const [prop, list] of Object.entries(spec.keyframes)) {
      const p = canonicalProperty(layer, prop);
      if (!isAnimatable(layer, p)) throw new LogicError(`"${prop}" is not an animatable property on a ${type} layer`);
      layer.keyframes[p] = normalizeKeyframes(list, `keyframes.${p}`);
    }
  }
  if (spec.expressions) {
    for (const [prop, expr] of Object.entries(spec.expressions)) {
      const p = canonicalProperty(layer, prop);
      if (!isAnimatable(layer, p)) throw new LogicError(`"${prop}" is not an animatable property on a ${type} layer`);
      checkExpression(expr);
      layer.expressions[p] = String(expr);
    }
  }

  validateLayer(project.data, comp, layer);
  return layer;
}

export function addLayer(project, comp, layer, index = null) {
  const at = index === null || index === undefined ? comp.layers.length : Number(index);
  if (!Number.isInteger(at) || at < 0 || at > comp.layers.length) {
    throw new LogicError(`layer index must be between 0 and ${comp.layers.length}`);
  }
  if (comp.layers.some((l) => l.id === layer.id)) layer.id = uniqueLayerId(comp);
  comp.layers.splice(at, 0, layer);
  return layer;
}

export function removeLayer(comp, layer) {
  const i = layerIndex(comp, layer);
  comp.layers.splice(i, 1);
  // drop references
  for (const l of comp.layers) {
    if (l.parent === layer.id) l.parent = null;
    if (l.matte?.source === layer.id) l.matte = null;
  }
  return i;
}

export function moveLayer(comp, from, to) {
  const n = comp.layers.length;
  if (!Number.isInteger(from) || !Number.isInteger(to) || from < 0 || from >= n || to < 0 || to >= n) {
    throw new LogicError(`layer indexes must be between 1 and ${n}`);
  }
  const [l] = comp.layers.splice(from, 1);
  comp.layers.splice(to, 0, l);
}

export function duplicateLayer(comp, layer) {
  const copy = clone(layer);
  copy.id = uniqueLayerId(comp);
  copy.name = `${layer.name} copy`;
  copy.parent = null;
  copy.matte = null;
  const i = layerIndex(comp, layer);
  comp.layers.splice(i + 1, 0, copy);
  return copy;
}

function uniqueLayerId(comp) {
  for (;;) {
    const id = `l_${shortId(6)}`;
    if (!comp.layers.some((l) => l.id === id)) return id;
  }
}

/* ------------------------------------------------------------------ */
/*  Set properties                                                     */
/* ------------------------------------------------------------------ */

const PROPERTY_ALIASES = {
  position: "transform.position",
  anchor: "transform.anchor",
  scale: "transform.scale",
  rotation: "transform.rotation",
  opacity: "transform.opacity",
  blend: "blend",
  start: "start",
  duration: "duration",
  in: "in",
  speed: "speed",
  name: "name",
  enabled: "enabled",
  volume: "audio.volume",
  color: "text.color",
  size: "text.size",
  tracking: "text.letterSpacing",
  fontSize: "text.size",
  font: "text.font",
  text: "text.value",
  align: "text.align",
  baseline: "text.baseline",
  fill: "shape.fill",
  stroke: "shape.stroke",
  strokeWidth: "shape.strokeWidth",
  radius: "shape.radius",
  width: "shape.width",
  height: "shape.height",
  src: "media.src",
  fit: "media.fit",
  feather: "masks[0].feather",
  z: "transform.z",
  guide: "guide",
  solo: "solo",
  posterize: "posterizeTime",
  "motion-blur": "motionBlur",
};

export function canonicalProperty(layer, prop) {
  const p = PROPERTY_ALIASES[prop] || prop;
  return p;
}

export function setLayerProperty(layer, prop, rawValue) {
  const p = canonicalProperty(layer, prop);
  let value = rawValue;

  switch (p) {
    case "start":
      value = Number(value);
      if (!Number.isFinite(value)) throw new LogicError("start must be a number");
      break;
    case "duration":
      value = Number(value);
      if (!(value > 0)) throw new LogicError("duration must be > 0");
      break;
    case "in":
      value = Number(value);
      if (!Number.isFinite(value) || value < 0) throw new LogicError("in must be >= 0");
      break;
    case "speed":
      value = Number(value);
      if (!(value > 0)) throw new LogicError("speed must be > 0");
      break;
    case "name":
      value = String(value);
      break;
    case "enabled":
      value = value === true || value === "true" || value === 1;
      break;
    case "blend":
      value = String(value);
      if (!BLENDS.includes(value)) throw new LogicError(`unknown blend mode "${value}"`);
      break;
    case "guide":
    case "solo":
      value = value === true || value === "true" || value === 1;
      break;
    case "posterizeTime":
      if (value === null || value === "" || value === "null" || value === false) value = null;
      else {
        value = Number(value);
        if (!(value > 0)) throw new LogicError("posterizeTime must be > 0 or null");
      }
      break;
    case "motionBlur":
      if (value === null || value === "" || value === "null" || value === false) value = null;
      else value = normalizeMotionBlur(value);
      break;
    case "transform.z":
      value = Number(value);
      if (!Number.isFinite(value)) throw new LogicError("transform.z must be a number");
      break;
    case "text.path":
      value = value === null || value === "" || value === "null" ? null : String(value);
      break;
    case "text.pathOffset":
      value = Number(value);
      if (!Number.isFinite(value)) throw new LogicError("text.pathOffset must be a number");
      break;
    case "camera.zoom":
    case "camera.focus":
      value = Number(value);
      if (!(value > 0)) throw new LogicError(`${p} must be > 0`);
      break;
    case "camera.aperture":
      value = Number(value);
      if (!(value >= 0)) throw new LogicError("camera.aperture must be >= 0");
      break;
    case "transform.position":
    case "transform.anchor":
    case "transform.scale":
      value = toVec2(value, p);
      break;
    case "transform.rotation":
    case "transform.opacity":
      value = Number(value);
      if (!Number.isFinite(value)) throw new LogicError(`${p} must be a number`);
      break;
    case "text.value":
      value = String(value);
      break;
    case "text.size":
      value = Number(value);
      if (!(value > 0)) throw new LogicError("text size must be > 0");
      break;
    case "text.color":
      value = normColor(value);
      break;
    case "text.align":
      value = String(value);
      if (!TEXT_ALIGNS.includes(value)) throw new LogicError(`align must be one of ${TEXT_ALIGNS.join(", ")}`);
      break;
    case "text.baseline":
      value = String(value);
      if (!TEXT_BASELINES.includes(value)) throw new LogicError(`baseline must be one of ${TEXT_BASELINES.join(", ")}`);
      break;
    case "text.maxWidth":
      value = value === null || value === "" || value === "null" ? null : Number(value);
      if (value !== null && !(value > 0)) throw new LogicError("maxWidth must be > 0");
      break;
    case "text.lineHeight":
    case "text.letterSpacing":
      value = Number(value);
      break;
    case "text.stroke":
      value = normalizeTextStroke(value, undefined);
      break;
    case "text.shadow":
      value = value === null || value === "" || value === "null" || value === false ? null : normalizeTextShadow(value);
      break;
    case "solid.color":
      value = normColor(value);
      break;
    case "solid.width":
    case "solid.height":
      value = Number(value);
      if (!(value > 0)) throw new LogicError(`${p} must be > 0`);
      break;
    case "solid.radius":
      value = Number(value);
      if (value < 0) throw new LogicError(`${p} must be >= 0`);
      break;
    case "shape.fill":
      value = normFill(value);
      break;
    case "shape.stroke":
      value = value === null || value === "" || value === "null" || value === "none" ? null : normColor(value);
      break;
    case "shape.width":
    case "shape.height":
      value = Number(value);
      if (!(value > 0)) throw new LogicError(`${p} must be > 0`);
      break;
    case "shape.radius":
    case "shape.strokeWidth":
      value = Number(value);
      if (value < 0) throw new LogicError(`${p} must be >= 0`);
      break;
    case "shape.kind":
      value = String(value);
      if (!SHAPE_KINDS.includes(value)) throw new LogicError(`unknown shape "${value}"`);
      break;
    case "media.width":
    case "media.height":
      value = Number(value);
      if (!(value > 0)) throw new LogicError(`${p} must be > 0`);
      break;
    case "media.fit":
      value = String(value);
      if (!FITS.includes(value)) throw new LogicError(`fit must be one of ${FITS.join(", ")}`);
      break;
    case "audio.volume":
      value = Number(value);
      if (!Number.isFinite(value) || value < 0) throw new LogicError("volume must be >= 0");
      break;
    case "audio.enabled":
      value = value === true || value === "true" || value === 1;
      break;
    case "audio.fadeIn":
    case "audio.fadeOut":
      value = Number(value);
      if (!Number.isFinite(value) || value < 0) throw new LogicError("fade must be >= 0");
      break;
    case "matte":
      if (value === null || value === "" || value === "null") value = null;
      else if (typeof value === "object") value = { source: String(value.source || value.from), mode: value.mode || "alpha" };
      else value = { source: String(value), mode: "alpha" };
      break;
    default:
      break;
  }

  if (!hasPath(layer, p)) {
    // setting a new nested property is fine, but the parent must make sense
    const parts = splitPath(p);
    if (!parts.length) throw new LogicError(`invalid property "${prop}"`);
  }
  setPath(layer, p, value);
  if (layer.type === "shape" && p === "shape.kind" && value === "path" && !layer.shape.path) {
    throw new LogicError('shape kind "path" needs shape.path set to an SVG path first');
  }
  return value;
}

function toVec2(value, what) {
  const arr = Array.isArray(value) ? value.map(Number) : String(value).split(",").map((s) => Number(s.trim()));
  if (arr.length !== 2 || arr.some((n) => !Number.isFinite(n))) {
    throw new LogicError(`${what} needs two numbers, e.g. "960,540"`);
  }
  return arr;
}

/* ------------------------------------------------------------------ */
/*  Keyframes & expressions                                            */
/* ------------------------------------------------------------------ */

export function setKeyframe(layer, prop, time, value, ease = undefined) {
  const p = canonicalProperty(layer, prop);
  if (!isAnimatable(layer, p)) throw new LogicError(`"${prop}" is not an animatable property on a ${layer.type} layer. Try: ${animatablePaths(layer).join(", ")}`);
  const t = Number(time);
  if (!Number.isFinite(t)) throw new LogicError("keyframe time must be a number");
  if (p === "transform.position" || p === "transform.anchor" || p === "transform.scale") {
    value = toVec2(value, p);
  }
  if (!isNumericValue(value)) throw new LogicError("keyframe value must be a number or an array of numbers");
  const kf = { t: round(t, 5), v: value };
  if (ease !== undefined) {
    // validate through the animation layer
    const list = normalizeKeyframes([{ t: 0, v: 0, ease }, { t: 1, v: 1 }], `${p} ease`);
    kf.ease = list[0].ease;
  }
  const list = Array.isArray(layer.keyframes[p]) ? layer.keyframes[p] : [];
  const existing = list.findIndex((k) => Math.abs(k.t - kf.t) < 1e-6);
  if (existing >= 0) list[existing] = kf;
  else list.push(kf);
  layer.keyframes[p] = normalizeKeyframes(list, `keyframes.${p}`);
  return kf;
}

export function removeKeyframe(layer, prop, time) {
  const p = canonicalProperty(layer, prop);
  const list = layer.keyframes?.[p];
  if (!list?.length) throw new LogicError(`no keyframes on "${p}"`);
  if (time === undefined || time === null || time === "all") {
    delete layer.keyframes[p];
    return list.length;
  }
  const t = Number(time);
  const before = list.length;
  const filtered = list.filter((k) => Math.abs(k.t - t) > 1e-6);
  if (filtered.length === before) throw new LogicError(`no keyframe at t=${time} on "${p}"`);
  if (filtered.length) layer.keyframes[p] = filtered;
  else delete layer.keyframes[p];
  return before - filtered.length;
}

export function setExpression(layer, prop, expr) {
  const p = canonicalProperty(layer, prop);
  if (!isAnimatable(layer, p)) throw new LogicError(`"${prop}" is not an animatable property on a ${layer.type} layer`);
  checkExpression(expr);
  layer.expressions[p] = String(expr);
  return p;
}

export function removeExpression(layer, prop) {
  const p = canonicalProperty(layer, prop);
  if (!layer.expressions?.[p]) throw new LogicError(`no expression on "${p}"`);
  delete layer.expressions[p];
  return p;
}

export function isAnimatable(layer, p) {
  if (animatablePaths(layer).includes(p)) return true;
  if (/^effects\[\d+\]\.[A-Za-z_]\w*$/.test(p)) {
    const m = p.match(/^effects\[(\d+)\]\.(\w+)$/);
    return !!layer.effects?.[Number(m[1])] && typeof layer.effects[Number(m[1])][m[2]] === "number";
  }
  if (/^masks\[\d+\]\.(feather|opacity|width|height|radius)$/.test(p)) return !!layer.masks;
  const v = getPath(layer, p);
  return isNumericValue(v);
}

/* ------------------------------------------------------------------ */
/*  Effects & masks                                                    */
/* ------------------------------------------------------------------ */

export function buildEffect(type, params = {}) {
  if (!EFFECTS[type]) throw new LogicError(`unknown effect "${type}". Known: ${Object.keys(EFFECTS).join(", ")}`);
  const fx = effectDefaults(type);
  for (const [k, v] of Object.entries(params)) {
    if (k === "type") continue;
    if (!(k in fx)) throw new LogicError(`effect "${type}" has no parameter "${k}". Try: ${Object.keys(fx).filter((x) => x !== "type").join(", ")}`);
    fx[k] = typeof fx[k] === "number" ? Number(v) : v;
    if (typeof fx[k] === "number" && !Number.isFinite(fx[k])) throw new LogicError(`effect ${type}.${k} must be a number`);
  }
  if (fx.type === "shadow" || fx.type === "glow" || fx.type === "tint") fx.color = normColor(fx.color);
  return fx;
}

export function addEffect(layer, type, params) {
  const fx = buildEffect(type, params);
  layer.effects = layer.effects || [];
  layer.effects.push(fx);
  return fx;
}

export function removeEffect(layer, which) {
  const effects = layer.effects || [];
  if (!effects.length) throw new LogicError("layer has no effects");
  let idx = -1;
  if (typeof which === "number" || /^\d+$/.test(String(which))) {
    idx = Number(which) - 1;
  } else {
    idx = effects.findIndex((fx) => fx.type === which);
  }
  if (idx < 0 || idx >= effects.length) throw new LogicError(`no such effect: ${which}`);
  const [removed] = effects.splice(idx, 1);
  return removed;
}

export function addMask(layer, spec = {}) {
  const mask = normalizeMask(spec, (layer.masks || []).length);
  layer.masks = layer.masks || [];
  layer.masks.push(mask);
  return mask;
}

export function normalizeMask(spec = {}, i = 0) {
  const kind = spec.kind || spec.shape || "rect";
  if (!MASK_KINDS.includes(kind)) throw new LogicError(`mask kind must be one of ${MASK_KINDS.join(", ")}`);
  const mode = spec.mode || "add";
  if (!MASK_MODES.includes(mode)) throw new LogicError(`mask mode must be one of ${MASK_MODES.join(", ")}`);
  const mask = {
    kind,
    mode,
    width: Number(spec.width ?? 600),
    height: Number(spec.height ?? 600),
    radius: Number(spec.radius ?? 0),
    path: spec.path || null,
    feather: Number(spec.feather ?? 0),
    opacity: Number(spec.opacity ?? 1),
    inverted: spec.inverted === true,
    offset: Array.isArray(spec.offset)
      ? spec.offset.map(Number)
      : typeof spec.offset === "string"
        ? spec.offset.split(",").map(Number)
        : [0, 0],
  };
  if (mask.offset.length !== 2 || mask.offset.some((n) => !Number.isFinite(n))) {
    throw new LogicError(`mask ${i + 1}: offset must be [x, y]`);
  }
  if (kind === "path" && !mask.path) throw new LogicError('mask kind "path" needs a path');
  if (!(mask.width > 0) || !(mask.height > 0)) throw new LogicError(`mask ${i + 1}: width and height must be > 0`);
  if (mask.feather < 0) throw new LogicError(`mask ${i + 1}: feather must be >= 0`);
  return mask;
}

export function removeMask(layer, which = 1) {
  if (!layer.masks?.length) throw new LogicError("layer has no masks");
  const i = Number(which) - 1;
  if (!Number.isInteger(i) || i < 0 || i >= layer.masks.length) throw new LogicError(`no mask ${which}`);
  const [removed] = layer.masks.splice(i, 1);
  return removed;
}

/* ------------------------------------------------------------------ */
/*  New layer data: motion blur, markers, text animation, shapes        */
/* ------------------------------------------------------------------ */

function vec2(v, fallback, what) {
  if (v === undefined || v === null) return [...fallback];
  const arr = Array.isArray(v) ? v.map(Number) : String(v).split(",").map((s) => Number(s.trim()));
  if (arr.length !== 2 || arr.some((n) => !Number.isFinite(n))) throw new LogicError(`${what} needs [x, y]`);
  return arr;
}

export function normalizeMotionBlur(spec = {}) {
  if (spec === true) spec = {};
  if (typeof spec !== "object" || spec === null) throw new LogicError("motionBlur must be true or {shutter, samples}");
  const blur = {
    enabled: spec.enabled !== false,
    shutter: Number(spec.shutter ?? 0.5),
    samples: Math.round(Number(spec.samples ?? 5)),
  };
  if (!(blur.shutter > 0) || blur.shutter > 2) throw new LogicError("motion blur shutter must be in (0, 2]");
  if (!(blur.samples >= 2) || blur.samples > 16) throw new LogicError("motion blur samples must be between 2 and 16");
  return blur;
}

export function normalizeMarker(spec = {}, i = 0) {
  const time = Number(spec.time ?? spec.t ?? 0);
  if (!Number.isFinite(time) || time < 0) throw new LogicError(`marker ${i + 1}: time must be >= 0`);
  const marker = {
    time: round(time, 5),
    name: String(spec.name ?? spec.label ?? "Marker"),
    duration: Number(spec.duration ?? 0),
  };
  if (!Number.isFinite(marker.duration) || marker.duration < 0) throw new LogicError(`marker ${i + 1}: duration must be >= 0`);
  if (spec.color !== undefined && spec.color !== null) marker.color = normColor(spec.color);
  return marker;
}

export function normalizeMarkers(list, where = "markers") {
  if (!Array.isArray(list)) throw new LogicError(`${where} must be an array`);
  return list.map((m, i) => normalizeMarker(m, i)).sort((a, b) => a.time - b.time);
}

export function addMarker(owner, spec = {}) {
  owner.markers = owner.markers || [];
  const marker = normalizeMarker(spec, owner.markers.length);
  owner.markers.push(marker);
  owner.markers.sort((a, b) => a.time - b.time);
  return marker;
}

export function removeMarker(owner, which = 1) {
  const list = owner.markers || [];
  if (which === undefined || which === null || which === "") which = 1;
  if (!list.length) throw new LogicError("no markers");
  let idx = -1;
  if (typeof which === "number" || /^\d+$/.test(String(which))) idx = Number(which) - 1;
  else idx = list.findIndex((m) => String(m.name).toLowerCase() === String(which).toLowerCase());
  if (idx < 0 || idx >= list.length) throw new LogicError(`no marker ${which}`);
  const [removed] = list.splice(idx, 1);
  return removed;
}

export function normalizeTextAnimators(list) {
  if (!Array.isArray(list)) throw new LogicError("text.animators must be an array");
  return list.map((spec, i) => {
    const range = spec.range || {};
    const props = { ...(spec.properties || {}) };
    for (const key of ["position", "scale", "rotation", "opacity", "color", "tracking", "blur"]) {
      if (spec[key] !== undefined && props[key] === undefined) props[key] = spec[key];
    }
    const animator = {
      basedOn: spec.basedOn || spec.unit || "characters",
      range: {
        start: Number(range.start ?? 0),
        end: Number(range.end ?? 100),
        offset: Number(range.offset ?? 0),
        ease: range.ease ?? spec.ease ?? "easeInOut",
      },
      properties: {
        position: vec2(props.position, [0, 0], `text.animators[${i}].position`),
        scale: vec2(props.scale, [1, 1], `text.animators[${i}].scale`),
        rotation: Number(props.rotation ?? 0),
        opacity: Number(props.opacity ?? 1),
        color: props.color === undefined || props.color === null ? null : normColor(props.color),
        tracking: Number(props.tracking ?? 0),
        blur: Number(props.blur ?? 0),
      },
    };
    if (!TEXT_RANGE_UNITS.includes(animator.basedOn)) {
      throw new LogicError(`text.animators[${i}].basedOn must be one of ${TEXT_RANGE_UNITS.join(", ")}`);
    }
    if (!Number.isFinite(animator.range.start) || !Number.isFinite(animator.range.end)) {
      throw new LogicError(`text.animators[${i}].range.start and .end must be numbers`);
    }
    easingFor(animator.range.ease);
    if (!(animator.properties.opacity >= 0) || !(animator.properties.blur >= 0)) {
      throw new LogicError(`text.animators[${i}] opacity and blur must be >= 0`);
    }
    return animator;
  });
}

export function normalizeTrim(spec = {}) {
  if (typeof spec === "number") spec = { end: spec };
  const trim = {
    start: Number(spec.start ?? 0),
    end: Number(spec.end ?? 100),
    offset: Number(spec.offset ?? 0),
  };
  for (const [k, v] of Object.entries(trim)) if (!Number.isFinite(v)) throw new LogicError(`shape.trim.${k} must be a number`);
  return trim;
}

export function normalizeRepeat(spec = {}) {
  if (typeof spec === "number") spec = { count: spec };
  const repeat = {
    count: Math.round(Number(spec.count ?? 3)),
    offset: vec2(spec.offset, [0, 0], "shape.repeat.offset"),
    rotation: Number(spec.rotation ?? 0),
    scale: vec2(spec.scale, [1, 1], "shape.repeat.scale"),
    opacity: Number(spec.opacity ?? 1),
  };
  if (!(repeat.count >= 1) || repeat.count > 200) throw new LogicError("shape.repeat.count must be between 1 and 200");
  if (!Number.isFinite(repeat.rotation)) throw new LogicError("shape.repeat.rotation must be a number");
  if (!(repeat.opacity >= 0) || repeat.opacity > 1) throw new LogicError("shape.repeat.opacity must be 0..1");
  return repeat;
}

export function normalizeParticles(spec = {}) {
  const p = spec.particles && typeof spec.particles === "object" ? spec.particles : spec;
  const colors = Array.isArray(p.colors)
    ? p.colors.map(normColor)
    : Array.isArray(p.color)
      ? p.color.map(normColor)
      : null;
  const conf = {
    count: Math.round(Number(p.count ?? 120)),
    seed: Number(p.seed ?? 1),
    life: Number(p.life ?? 2),
    size: Number(p.size ?? 4),
    sizeVariance: Number(p.sizeVariance ?? 0.4),
    opacity: Number(p.opacity ?? 0.9),
    colors: colors || [normColor(p.color || "#66ccff")],
    velocity: vec2(p.velocity, [0, -120], "particles.velocity"),
    spread: Number(p.spread ?? 30),
    gravity: vec2(p.gravity, [0, 0], "particles.gravity"),
    emitter: vec2(p.emitter, [0, 0], "particles.emitter"),
    jitter: Number(p.jitter ?? 4),
    shape: p.shape || "circle",
    rotation: Number(p.rotation ?? 0),
  };
  if (!(conf.count >= 1) || conf.count > 1000) throw new LogicError("particles.count must be between 1 and 1000");
  if (!(conf.life > 0)) throw new LogicError("particles.life must be > 0");
  if (!(conf.size > 0)) throw new LogicError("particles.size must be > 0");
  if (!(conf.opacity >= 0) || conf.opacity > 1) throw new LogicError("particles.opacity must be 0..1");
  if (!Number.isFinite(conf.seed)) throw new LogicError("particles.seed must be a number");
  if (!Number.isFinite(conf.spread) || conf.spread < 0) throw new LogicError("particles.spread must be >= 0");
  if (!Number.isFinite(conf.jitter) || conf.jitter < 0) throw new LogicError("particles.jitter must be >= 0");
  if (!(conf.sizeVariance >= 0) || conf.sizeVariance > 1) throw new LogicError("particles.sizeVariance must be 0..1");
  if (!PARTICLE_SHAPES.includes(conf.shape)) throw new LogicError(`particles.shape must be one of ${PARTICLE_SHAPES.join(", ")}`);
  return conf;
}

function audioSpecFor(spec) {
  const audio = { ...(spec.audio || {}) };
  if (spec.volume !== undefined && audio.volume === undefined) audio.volume = spec.volume;
  if (spec.fadeIn !== undefined && audio.fadeIn === undefined) audio.fadeIn = spec.fadeIn;
  if (spec.fadeOut !== undefined && audio.fadeOut === undefined) audio.fadeOut = spec.fadeOut;
  if (spec.muted === true && audio.enabled === undefined) audio.enabled = false;
  return audio;
}

function normalizeAudioSettings(audio) {
  const a = {
    enabled: audio.enabled !== false && audio.muted !== true,
    volume: Number(audio.volume ?? 1),
    fadeIn: Number(audio.fadeIn ?? 0),
    fadeOut: Number(audio.fadeOut ?? 0),
  };
  if (!Number.isFinite(a.volume) || a.volume < 0) throw new LogicError("audio volume must be >= 0");
  if (!(a.fadeIn >= 0) || !(a.fadeOut >= 0)) throw new LogicError("audio fades must be >= 0");
  if (audio.src) a.src = audio.src;
  return a;
}

function normalizeTextStroke(stroke, width) {
  if (stroke === undefined || stroke === null || stroke === "" || stroke === false || stroke === "none") return null;
  if (typeof stroke === "object") {
    return {
      color: normColor(stroke.color || "#ffffff"),
      width: Number(stroke.width ?? width ?? 2),
    };
  }
  return { color: normColor(stroke), width: Number(width ?? 2) };
}

function normalizeTextShadow(shadow) {
  if (shadow === true) return { color: "#000000", dx: 3, dy: 5, blur: 4, opacity: 0.6 };
  if (typeof shadow === "object") {
    return {
      color: normColor(shadow.color || "#000000"),
      dx: Number(shadow.dx ?? 3),
      dy: Number(shadow.dy ?? 5),
      blur: Number(shadow.blur ?? 4),
      opacity: Number(shadow.opacity ?? 0.6),
    };
  }
  return { color: "#000000", dx: 3, dy: 5, blur: 4, opacity: 0.6 };
}

/* ------------------------------------------------------------------ */
/*  Validation                                                         */
/* ------------------------------------------------------------------ */

export function validateProject(data) {
  if (!data || typeof data !== "object") throw new LogicError("project is empty");
  if (data.version !== undefined && data.version !== VERSION) {
    throw new LogicError(`unsupported project version ${data.version} (this build reads version ${VERSION})`);
  }
  if (typeof data.name !== "string") throw new LogicError("project.name must be a string");
  if (!Array.isArray(data.comps) || !data.comps.length) throw new LogicError("project needs at least one composition");
  if (data.settings !== undefined) {
    if (typeof data.settings !== "object") throw new LogicError("project.settings must be an object");
    if (data.settings.jobs !== undefined && (!Number.isInteger(data.settings.jobs) || data.settings.jobs < 0)) {
      throw new LogicError("settings.jobs must be an integer >= 0");
    }
    if (data.settings.cache !== undefined && typeof data.settings.cache !== "string") {
      throw new LogicError("settings.cache must be a string");
    }
  }
  const ids = new Set();
  for (const [i, comp] of data.comps.entries()) {
    const where = `composition #${i + 1}`;
    if (!comp || typeof comp !== "object") throw new LogicError(`${where}: must be an object`);
    if (typeof comp.id !== "string" || !/^[A-Za-z0-9_.-]+$/.test(comp.id)) {
      throw new LogicError(`${where}: id must match [A-Za-z0-9_.-]+ (got ${JSON.stringify(comp.id)})`);
    }
    if (ids.has(comp.id)) throw new LogicError(`duplicate composition id "${comp.id}"`);
    ids.add(comp.id);
    if (typeof comp.name !== "string") throw new LogicError(`${where}: name must be a string`);
    for (const key of ["width", "height", "fps", "duration"]) {
      if (!Number.isFinite(Number(comp[key])) || Number(comp[key]) <= 0) {
        throw new LogicError(`${where}: ${key} must be a positive number`);
      }
    }
    if (comp.width < 2 || comp.height < 2) throw new LogicError(`${where}: size must be at least 2x2`);
    try {
      normFill(comp.background, "#000000");
    } catch (e) {
      throw new LogicError(`${where}: ${e.message}`);
    }
    if (comp.effects !== undefined) {
      if (!Array.isArray(comp.effects)) throw new LogicError(`${where}: effects must be an array`);
      for (const fx of comp.effects) {
        if (!fx?.type || !EFFECTS[fx.type]) throw new LogicError(`${where}: unknown effect "${fx?.type}"`);
      }
    }
    for (const key of ["vignette", "grain"]) {
      if (comp[key] !== undefined && typeof comp[key] !== "boolean" && typeof comp[key] !== "object") {
        throw new LogicError(`${where}: ${key} must be true/false or an object`);
      }
    }
    if (comp.posterizeTime !== undefined && comp.posterizeTime !== null && !(Number(comp.posterizeTime) > 0)) {
      throw new LogicError(`${where}: posterizeTime must be > 0 or null`);
    }
    if (comp.markers !== undefined) normalizeMarkers(comp.markers, `${where}.markers`);
    if (!Array.isArray(comp.layers)) throw new LogicError(`${where}: layers must be an array`);

    const layerIds = new Set();
    for (const layer of comp.layers) {
      if (!layer?.id) throw new LogicError(`${where}: a layer is missing an id`);
      if (layerIds.has(layer.id)) throw new LogicError(`${where}: duplicate layer id "${layer.id}"`);
      layerIds.add(layer.id);
    }
    for (const [li, layer] of comp.layers.entries()) {
      try {
        validateLayer(data, comp, layer);
      } catch (e) {
        throw new LogicError(`${where}, layer #${li + 1} (${layer.id}): ${e.message}`);
      }
    }
    // parent & matte references
    const byId = new Map(comp.layers.map((l) => [l.id, l]));
    for (const layer of comp.layers) {
      if (layer.parent && !byId.has(layer.parent)) throw new LogicError(`layer ${layer.id}: parent "${layer.parent}" does not exist`);
      if (layer.matte?.source) {
        if (!byId.has(layer.matte.source)) throw new LogicError(`layer ${layer.id}: matte source "${layer.matte.source}" does not exist`);
        if (layer.matte.source === layer.id) throw new LogicError(`layer ${layer.id}: cannot use itself as a matte`);
      }
    }
    checkCycles(comp, (l) => (l.parent ? [l.parent] : []), "parent");
    checkCycles(comp, (l) => (l.matte?.source ? [l.matte.source] : []), "matte");
  }
  return true;
}

function checkCycles(comp, refs, kind) {
  const map = new Map(comp.layers.map((l) => [l.id, l]));
  const state = new Map();
  const visit = (id, trail) => {
    if (state.get(id) === 2) return;
    if (state.get(id) === 1) throw new LogicError(`${kind} cycle: ${[...trail, id].join(" -> ")}`);
    state.set(id, 1);
    const layer = map.get(id);
    for (const ref of refs(layer)) if (map.has(ref)) visit(ref, [...trail, id]);
    state.set(id, 2);
  };
  for (const id of map.keys()) visit(id, []);
}

export function validateLayer(data, comp, layer) {
  if (!LAYER_TYPES.includes(layer.type)) throw new LogicError(`unknown type "${layer.type}"`);
  if (typeof layer.name !== "string") throw new LogicError("name must be a string");
  for (const key of ["start", "duration", "in", "speed"]) {
    if (!Number.isFinite(Number(layer[key]))) throw new LogicError(`${key} must be a number`);
  }
  if (!(Number(layer.duration) > 0)) throw new LogicError("duration must be > 0");
  if (Number(layer.in) < 0) throw new LogicError("in must be >= 0");
  if (!(Number(layer.speed) > 0)) throw new LogicError("speed must be > 0");
  if (layer.enabled !== undefined && typeof layer.enabled !== "boolean") throw new LogicError("enabled must be a boolean");
  if (layer.guide !== undefined && typeof layer.guide !== "boolean") throw new LogicError("guide must be a boolean");
  if (layer.solo !== undefined && typeof layer.solo !== "boolean") throw new LogicError("solo must be a boolean");
  if (layer.posterizeTime !== undefined && layer.posterizeTime !== null && !(Number(layer.posterizeTime) > 0)) {
    throw new LogicError("posterizeTime must be > 0 or null");
  }
  if (layer.markers !== undefined) normalizeMarkers(layer.markers, "layer.markers");
  if (layer.motionBlur !== undefined && layer.motionBlur !== null) normalizeMotionBlur(layer.motionBlur);
  if (!BLENDS.includes(layer.blend || "normal")) throw new LogicError(`unknown blend mode "${layer.blend}"`);
  if (layer.parent !== null && layer.parent !== undefined && typeof layer.parent !== "string") throw new LogicError("parent must be a layer id or null");
  if (layer.matte !== null && layer.matte !== undefined) {
    if (typeof layer.matte !== "object" || typeof layer.matte.source !== "string") throw new LogicError("matte needs a source layer id");
    if (!["alpha", "luma"].includes(layer.matte.mode || "alpha")) throw new LogicError('matte mode must be "alpha" or "luma"');
  }

  const tr = layer.transform;
  if (!tr || typeof tr !== "object") throw new LogicError("transform is missing");
  for (const key of ["anchor", "position", "scale"]) {
    const v = tr[key];
    if (!Array.isArray(v) || v.length !== 2 || v.some((n) => !Number.isFinite(Number(n)))) {
      throw new LogicError(`transform.${key} must be [x, y]`);
    }
  }
  if (!Number.isFinite(Number(tr.rotation))) throw new LogicError("transform.rotation must be a number");
  if (!Number.isFinite(Number(tr.opacity))) throw new LogicError("transform.opacity must be a number");
  if (tr.z !== undefined && !Number.isFinite(Number(tr.z))) throw new LogicError("transform.z must be a number");
  if (tr.skew !== undefined && (!Array.isArray(tr.skew) || tr.skew.length !== 2)) throw new LogicError("transform.skew must be [x, y]");

  if (layer.keyframes !== undefined) {
    if (typeof layer.keyframes !== "object" || Array.isArray(layer.keyframes)) throw new LogicError("keyframes must be an object");
    for (const [p, list] of Object.entries(layer.keyframes)) {
      if (!isAnimatable(layer, p)) throw new LogicError(`keyframes on unknown property "${p}"`);
      normalizeKeyframes(list, `keyframes.${p}`);
    }
  }
  if (layer.expressions !== undefined) {
    if (typeof layer.expressions !== "object" || Array.isArray(layer.expressions)) throw new LogicError("expressions must be an object");
    for (const [p, expr] of Object.entries(layer.expressions)) {
      if (!isAnimatable(layer, p)) throw new LogicError(`expression on unknown property "${p}"`);
      if (typeof expr !== "string") throw new LogicError(`expression for "${p}" must be a string`);
      checkExpression(expr);
    }
  }

  if (layer.effects !== undefined) {
    if (!Array.isArray(layer.effects)) throw new LogicError("effects must be an array");
    for (const fx of layer.effects) {
      if (!fx?.type || !EFFECTS[fx.type]) throw new LogicError(`unknown effect "${fx?.type}"`);
      for (const [k, v] of Object.entries(fx)) {
        if (k === "type") continue;
        if (!(k in EFFECTS[fx.type].params)) throw new LogicError(`effect ${fx.type} has no parameter "${k}"`);
        if (typeof v !== "number" && typeof v !== "string") throw new LogicError(`effect ${fx.type}.${k} must be a number or string`);
      }
    }
  }

  if (layer.masks !== undefined) {
    if (!Array.isArray(layer.masks)) throw new LogicError("masks must be an array");
    for (const mask of layer.masks) {
      if (!MASK_KINDS.includes(mask.kind)) throw new LogicError(`unknown mask kind "${mask.kind}"`);
      if (!MASK_MODES.includes(mask.mode || "add")) throw new LogicError(`unknown mask mode "${mask.mode}"`);
      if (mask.kind === "path" && !mask.path) throw new LogicError('mask kind "path" needs a path');
    }
  }

  switch (layer.type) {
    case "text": {
      const t = layer.text;
      if (!t || typeof t !== "object") throw new LogicError("text data is missing");
      if (typeof t.value !== "string") throw new LogicError("text.value must be a string");
      if (!(Number(t.size) > 0)) throw new LogicError("text.size must be > 0");
      if (t.maxWidth !== null && t.maxWidth !== undefined && !(Number(t.maxWidth) > 0)) throw new LogicError("text.maxWidth must be > 0 or null");
      if (!TEXT_ALIGNS.includes(t.align || "center")) throw new LogicError("invalid text align");
      if (!TEXT_BASELINES.includes(t.baseline || "middle")) throw new LogicError("invalid text baseline");
      normColor(t.color || "#ffffff");
      if (t.path !== undefined && t.path !== null && typeof t.path !== "string") throw new LogicError("text.path must be SVG path data");
      if (t.pathOffset !== undefined && !Number.isFinite(Number(t.pathOffset))) throw new LogicError("text.pathOffset must be a number");
      if (t.animators !== undefined) {
        normalizeTextAnimators(t.animators);
        if (t.path && t.animators.length) throw new LogicError("text animators cannot be combined with text.path");
      }
      break;
    }
    case "solid": {
      const s = layer.solid;
      if (!s) throw new LogicError("solid data is missing");
      if (!(Number(s.width) > 0) || !(Number(s.height) > 0)) throw new LogicError("solid width and height must be > 0");
      normColor(s.color || "#ffffff");
      break;
    }
    case "shape": {
      const s = layer.shape;
      if (!s) throw new LogicError("shape data is missing");
      if (!SHAPE_KINDS.includes(s.kind)) throw new LogicError(`unknown shape "${s.kind}"`);
      if (!(Number(s.width) > 0) || !(Number(s.height) > 0)) throw new LogicError("shape width and height must be > 0");
      if (s.kind === "path" && typeof s.path !== "string") throw new LogicError("path shape needs shape.path");
      if (s.points !== null && s.points !== undefined) {
        if (!Array.isArray(s.points) || s.points.some((p) => !Array.isArray(p) || p.length !== 2)) {
          throw new LogicError("shape.points must be [[x,y], ...]");
        }
      }
      if (s.trim !== undefined && s.trim !== null) normalizeTrim(s.trim);
      if (s.repeat !== undefined && s.repeat !== null) normalizeRepeat(s.repeat);
      break;
    }
    case "image":
    case "video": {
      const m = layer.media;
      if (!m || !m.src) throw new LogicError("media.src is missing");
      if (!(Number(m.width) > 0) || !(Number(m.height) > 0)) throw new LogicError("media width and height must be > 0");
      if (!FITS.includes(m.fit || "contain")) throw new LogicError(`invalid fit "${m.fit}"`);
      break;
    }
    case "precomp": {
      if (!layer.precomp?.comp) throw new LogicError("precomp.comp is missing");
      if (!data.comps.some((c) => c.id === layer.precomp.comp)) {
        throw new LogicError(`precomp "${layer.precomp.comp}" does not exist`);
      }
      break;
    }
    case "audio": {
      if (!layer.audio?.src) throw new LogicError("audio.src is missing");
      break;
    }
    case "camera": {
      const c = layer.camera;
      if (!c || !(Number(c.zoom) > 0) || !(Number(c.focus) > 0) || !(Number(c.aperture) >= 0)) {
        throw new LogicError("camera needs camera.zoom > 0, camera.focus > 0 and camera.aperture >= 0");
      }
      break;
    }
    case "particles": {
      normalizeParticles(layer.particles || {});
      break;
    }
    case "null":
    case "adjustment":
      break;
  }
  return true;
}

/* ------------------------------------------------------------------ */
/*  Misc                                                               */
/* ------------------------------------------------------------------ */

export function compDuration(comp) {
  return Number(comp.duration) || 0;
}

export function layerEnd(layer) {
  return Number(layer.start) + Number(layer.duration);
}

export function hasVisual(layer) {
  return layer.type !== "audio" && layer.enabled !== false;
}

export function makeComp(data, spec = {}) {
  const id = spec.id || spec.name?.toLowerCase().replace(/[^\w-]+/g, "-") || `comp-${shortId(4)}`;
  if (!/^[A-Za-z0-9_.-]+$/.test(id)) throw new LogicError("composition id may only contain letters, numbers, _ . -");
  if (data.comps.some((c) => c.id === id)) throw new LogicError(`composition "${id}" already exists`);
  const comp = defaultComp(id, spec.name || id);
  if (spec.width) comp.width = Number(spec.width);
  if (spec.height) comp.height = Number(spec.height);
  if (spec.fps) comp.fps = Number(spec.fps);
  if (spec.duration) comp.duration = Number(spec.duration);
  if (spec.background !== undefined) comp.background = normFill(spec.background);
  return comp;
}

export { clone };
