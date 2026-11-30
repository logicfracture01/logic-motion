import fs from "node:fs";
import path from "node:path";
import {
  Project,
  addEffect,
  addLayer,
  addMarker,
  addMask,
  compDuration,
  createProject,
  defaultComp,
  duplicateLayer,
  findProjectFile,
  makeComp,
  makeLayer,
  moveLayer,
  removeEffect,
  removeExpression,
  removeKeyframe,
  removeLayer,
  removeMarker,
  removeMask,
  resolveComp,
  resolveLayer,
  setExpression,
  setKeyframe,
  setLayerProperty,
  validateProject,
} from "./project.js";
import { renderStill, renderVideo } from "./render.js";
import { scanFonts, fontFamilies, fontDirs } from "./fonts.js";
import { missingTools, ffmpegVersion, probe, RSVG } from "./ffmpeg.js";
import { LogicError, normFill, parseSize, parseValue, round } from "./util.js";
import { EFFECTS } from "./effects.js";
import { SCHEMA } from "./schema.js";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

/* ------------------------------------------------------------------ */
/*  helpers                                                            */
/* ------------------------------------------------------------------ */

function need(args, key, what = key) {
  const v = args[key];
  if (v === undefined || v === null || v === "") throw new LogicError(`missing ${what}`);
  return v;
}

function num(v, what, { positive = false, min = null } = {}) {
  const n = Number(v);
  if (!Number.isFinite(n)) throw new LogicError(`${what} must be a number`);
  if (positive && n <= 0) throw new LogicError(`${what} must be > 0`);
  if (min !== null && n < min) throw new LogicError(`${what} must be >= ${min}`);
  return n;
}

function requireComp(project, args) {
  return resolveComp(project.data, args.comp || args.composition);
}

function requireLayer(project, args) {
  const comp = requireComp(project, args);
  const layer = resolveLayer(comp, need(args, "layer", `layer id/name in --comp ${comp.id}`));
  return { comp, layer };
}

function outputPath(ctx, out) {
  return path.resolve(ctx.cwd || process.cwd(), out);
}

function sanitize(s) {
  return String(s || "output").replace(/[^\w.-]+/g, "-").replace(/^-+|-+$/g, "") || "output";
}

export function projectSummary(project) {
  return {
    name: project.data.name,
    file: project.file,
    dir: project.dir,
    version: project.data.version,
    settings: project.data.settings,
    comps: project.data.comps.map((c) => ({
      id: c.id,
      name: c.name,
      width: c.width,
      height: c.height,
      fps: c.fps,
      duration: c.duration,
      background: c.background,
      effects: c.effects || [],
      vignette: c.vignette,
      grain: c.grain,
      layers: c.layers.length,
    })),
  };
}

export function layerSummary(comp, layer) {
  let t = 0;
  for (const l of comp.layers) {
    if (l.id === layer.id) break;
    t += Number(l.duration);
  }
  return {
    ...layer,
    number: comp.layers.findIndex((l) => l.id === layer.id) + 1,
    timelineStart: round(t, 4),
  };
}

async function withSnapshot(project, label, fn) {
  const snap = project.snapshot(label);
  try {
    const result = await fn();
    project.save();
    return result;
  } catch (e) {
    try {
      fs.unlinkSync(path.join(project.historyDir(), snap));
    } catch {}
    throw e;
  }
}

/* ------------------------------------------------------------------ */
/*  operation table                                                    */
/* ------------------------------------------------------------------ */

export const OPS = {
  "project.create": {
    mutates: false,
    needsProject: false,
    run(_project, args, ctx) {
      const dir = path.resolve(ctx.cwd || process.cwd(), args.dir || ".");
      let width;
      let height;
      if (args.size) ({ width, height } = parseSize(args.size));
      const project = createProject(dir, {
        name: args.name,
        width: args.width ?? width,
        height: args.height ?? height,
        fps: args.fps,
        duration: args.duration,
        background: args.background ?? args.bg,
      });
      return { ...projectSummary(project), projectFile: project.file };
    },
  },

  "project.info": {
    needsProject: true,
    run(project) {
      return projectSummary(project);
    },
  },

  "project.set": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      if (args.name !== undefined) project.data.name = String(args.name);
      if (args.jobs !== undefined) {
        project.settings().jobs = num(args.jobs, "jobs", { min: 0 });
        if (!Number.isInteger(project.settings().jobs)) throw new LogicError("jobs must be an integer");
      }
      if (args.cache !== undefined) project.settings().cache = String(args.cache);
      return projectSummary(project);
    },
  },

  "comp.add": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      let width;
      let height;
      if (args.size) ({ width, height } = parseSize(args.size));
      const comp = makeComp(project.data, {
        id: args.id,
        name: args.name,
        width: args.width ?? width,
        height: args.height ?? height,
        fps: args.fps,
        duration: args.duration,
        background: args.background ?? args.bg,
      });
      project.data.comps.push(comp);
      return comp;
    },
  },

  "comp.list": {
    needsProject: true,
    run(project) {
      return project.data.comps.map((c) => ({
        id: c.id,
        name: c.name,
        width: c.width,
        height: c.height,
        fps: c.fps,
        duration: c.duration,
        background: c.background,
        layers: c.layers.length,
      }));
    },
  },

  "comp.set": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const comp = requireComp(project, args);
      if (args.name !== undefined) comp.name = String(args.name);
      if (args.size) {
        const s = parseSize(args.size);
        comp.width = s.width;
        comp.height = s.height;
      }
      if (args.width !== undefined) comp.width = num(args.width, "width", { positive: true });
      if (args.height !== undefined) comp.height = num(args.height, "height", { positive: true });
      if (args.fps !== undefined) comp.fps = num(args.fps, "fps", { positive: true });
      if (args.duration !== undefined) comp.duration = num(args.duration, "duration", { positive: true });
      if (args.background !== undefined || args.bg !== undefined) comp.background = normFill(args.background ?? args.bg);
      if (args.effects !== undefined) comp.effects = args.effects;
      if (args.vignette !== undefined) comp.vignette = args.vignette;
      if (args.grain !== undefined) comp.grain = args.grain;
      return comp;
    },
  },

  "comp.remove": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const comp = requireComp(project, args);
      if (project.data.comps.length === 1) throw new LogicError("cannot remove the only composition");
      const used = project.data.comps.some((c) =>
        c.layers.some((l) => l.type === "precomp" && l.precomp?.comp === comp.id),
      );
      if (used) throw new LogicError(`composition "${comp.id}" is used by a precomp layer; remove those layers first`);
      const i = project.data.comps.indexOf(comp);
      project.data.comps.splice(i, 1);
      return { removed: comp.id };
    },
  },

  "layer.add": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const comp = requireComp(project, args);
      const spec = normalizeLayerSpec(args);
      const layer = makeLayer(project, comp, { ...spec, type: spec.type });
      if (args.index !== undefined) {
        const index = Number(args.index);
        addLayer(project, comp, layer, index - 1);
      } else {
        addLayer(project, comp, layer);
      }
      return layerSummary(comp, layer);
    },
  },

  "layer.list": {
    needsProject: true,
    run(project, args) {
      const comp = requireComp(project, args);
      return {
        comp: comp.id,
        duration: comp.duration,
        layers: comp.layers.map((l) => layerSummary(comp, l)),
      };
    },
  },

  "layer.get": {
    needsProject: true,
    run(project, args) {
      const { comp, layer } = requireLayer(project, args);
      return layerSummary(comp, layer);
    },
  },

  "layer.set": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      if (args.values && typeof args.values === "object") {
        const out = {};
        for (const [k, v] of Object.entries(args.values)) out[k] = setLayerProperty(layer, k, parseValue(v));
        return { layer: layer.id, values: out };
      }
      const prop = need(args, "property", "property name");
      const value = parseValue(args.value);
      return { layer: layer.id, property: prop, value: setLayerProperty(layer, prop, value) };
    },
  },

  "layer.remove": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { comp, layer } = requireLayer(project, args);
      removeLayer(comp, layer);
      return { removed: layer.id, layers: comp.layers.length };
    },
  },

  "layer.move": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const comp = requireComp(project, args);
      const from = Number(need(args, "from", "from layer number"));
      const to = Number(need(args, "to", "to layer number"));
      if (!Number.isInteger(from) || !Number.isInteger(to)) throw new LogicError("from and to must be whole layer numbers");
      moveLayer(comp, from - 1, to - 1);
      return comp.layers.map((l) => l.id);
    },
  },

  "layer.duplicate": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { comp, layer } = requireLayer(project, args);
      const copy = duplicateLayer(comp, layer);
      return layerSummary(comp, copy);
    },
  },

  "marker.add": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const owner = args.layer ? requireLayer(project, args).layer : requireComp(project, args);
      const marker = addMarker(owner, args);
      return { marker, markers: owner.markers };
    },
  },

  "marker.remove": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const owner = args.layer ? requireLayer(project, args).layer : requireComp(project, args);
      const removed = removeMarker(owner, args.index ?? args.name ?? args.which);
      return { removed, markers: owner.markers };
    },
  },

  "marker.list": {
    needsProject: true,
    run(project, args) {
      const owner = args.layer ? requireLayer(project, args).layer : requireComp(project, args);
      return { markers: owner.markers || [] };
    },
  },

  "keyframe.set": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { comp, layer } = requireLayer(project, args);
      const prop = need(args, "property", "property");
      const time = num(need(args, "time", "keyframe time"), "time");
      const value = parseValue(need(args, "value", "keyframe value"));
      const kf = setKeyframe(layer, prop, time, value, args.ease);
      return { layer: layer.id, property: prop, keyframe: kf, keyframes: layer.keyframes };
    },
  },

  "keyframe.remove": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      const prop = need(args, "property", "property");
      const removed = removeKeyframe(layer, prop, args.time);
      return { layer: layer.id, property: prop, removed };
    },
  },

  "keyframe.list": {
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      return { layer: layer.id, keyframes: layer.keyframes, expressions: layer.expressions };
    },
  },

  "expression.set": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      const prop = need(args, "property", "property");
      const expr = need(args, "expression", "expression");
      setExpression(layer, prop, expr);
      return { layer: layer.id, property: prop, expression: expr };
    },
  },

  "expression.remove": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      const prop = need(args, "property", "property");
      const p = removeExpression(layer, prop);
      return { layer: layer.id, removed: p };
    },
  },

  "effect.add": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      const type = need(args, "type", "effect type");
      let params = args.params;
      if (!params) {
        params = {};
        for (const key of Object.keys(EFFECTS[type]?.params || {})) {
          if (args[key] !== undefined) params[key] = args[key];
        }
      }
      const fx = addEffect(layer, type, params);
      return fx;
    },
  },

  "effect.remove": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      const which = args.index ?? args.type ?? args.which;
      const fx = removeEffect(layer, which);
      return { removed: fx.type, effects: layer.effects.map((e) => e.type) };
    },
  },

  "mask.add": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      const mask = addMask(layer, args);
      return mask;
    },
  },

  "mask.remove": {
    mutates: true,
    needsProject: true,
    run(project, args) {
      const { layer } = requireLayer(project, args);
      const mask = removeMask(layer, args.index ?? args.which ?? 1);
      return { removed: mask };
    },
  },

  "render": {
    needsProject: true,
    async run(project, args, ctx) {
      const comp = requireComp(project, args);
      const scale = args.scale !== undefined ? num(args.scale, "scale", { positive: true }) : 1;
      const out = args.out
        ? outputPath(ctx, args.out)
        : path.join(project.dir, `${sanitize(args.name || comp.name || project.data.name)}.mp4`);
      const result = await renderVideo(project, comp, {
        out,
        width: args.width ?? Math.round((comp.width * scale) / 2) * 2,
        height: args.height ?? Math.round((comp.height * scale) / 2) * 2,
        fps: args.fps,
        crf: args.crf,
        preset: args.preset,
        encoder: args.encoder,
        bitrate: args.bitrate,
        jobs: args.jobs,
        audio: args.audio,
        normalizeAudio: args.normalizeAudio ?? args.normalize,
        onProgress: ctx.onProgress,
        onLog: ctx.onLog,
      });
      return { ...result, link: `[${path.basename(result.out)}](${result.out})` };
    },
  },

  "still": {
    needsProject: true,
    async run(project, args, ctx) {
      const comp = requireComp(project, args);
      const at = num(args.at ?? args.time ?? 0, "time");
      const result = await renderStill(project, comp, {
        at,
        out: args.out ? outputPath(ctx, args.out) : undefined,
        scale: args.scale,
        width: args.width,
        height: args.height,
        onLog: ctx.onLog,
      });
      return { ...result, link: `![still](${result.out})` };
    },
  },

  "preview": {
    needsProject: true,
    async run(project, args, ctx) {
      const comp = requireComp(project, args);
      const out = args.out
        ? outputPath(ctx, args.out)
        : path.join(project.cacheDir(), `preview-${comp.id}.mp4`);
      const result = await renderVideo(project, comp, {
        out,
        width: Math.round((comp.width * 0.5) / 2) * 2,
        height: Math.round((comp.height * 0.5) / 2) * 2,
        crf: 30,
        preset: "ultrafast",
        jobs: args.jobs,
        audio: args.audio,
        onProgress: ctx.onProgress,
        onLog: ctx.onLog,
      });
      return { ...result, link: `![preview](${result.out})` };
    },
  },

  "undo": {
    mutates: false,
    needsProject: true,
    run(project) {
      const file = project.undo();
      return { undone: file, timeline: project.data.comps.map((c) => ({ comp: c.id, layers: c.layers.length })) };
    },
  },

  "cache.clear": {
    needsProject: true,
    run(project) {
      const cache = project.cacheDir();
      const removed = [];
      for (const sub of ["frames", "stills", "tmp", "fontconfig"]) {
        const dir = path.join(cache, sub);
        if (fs.existsSync(dir)) {
          fs.rmSync(dir, { recursive: true, force: true });
          removed.push(sub);
        }
      }
      return { removed, cache };
    },
  },

  "fonts": {
    needsProject: false,
    run(project, args, ctx) {
      const p = project || null;
      const fonts = scanFonts(p, { refresh: !!args.refresh });
      return {
        count: fonts.length,
        families: fontFamilies(p),
        dirs: fontDirs(p),
        fonts: args.all ? fonts : undefined,
      };
    },
  },

  "schema": {
    needsProject: false,
    run() {
      return SCHEMA;
    },
  },

  "examples": {
    needsProject: false,
    run() {
      const dir = fileURLToPath(new URL("../examples/", import.meta.url));
      const files = fs.existsSync(dir)
        ? fs.readdirSync(dir).filter((f) => !f.startsWith(".")).sort()
        : [];
      return { dir, files };
    },
  },

  "validate": {
    needsProject: true,
    run(project) {
      validateProject(project.data);
      return {
        ok: true,
        comps: project.data.comps.length,
        layers: project.data.comps.reduce((n, c) => n + c.layers.length, 0),
      };
    },
  },

  "doctor": {
    needsProject: false,
    run() {
      const missing = missingTools();
      let version = null;
      try {
        version = ffmpegVersion();
      } catch {}
      let rsvg = null;
      try {
        rsvg = (spawnSync(RSVG, ["--version"], { encoding: "utf8" }).stdout || "").split("\n")[0];
      } catch {}
      return {
        node: process.version,
        platform: `${process.platform} ${process.arch}`,
        ffmpeg: missing.includes("ffmpeg") ? null : version,
        rsvg: missing.includes(RSVG) ? null : rsvg,
        missing,
        ok: missing.length === 0,
      };
    },
  },

  "batch": {
    mutates: true,
    needsProject: true,
    async run(project, args, ctx) {
      if (!Array.isArray(args.ops) || !args.ops.length) throw new LogicError("batch needs a non-empty ops array");
      const results = [];
      for (const [i, entry] of args.ops.entries()) {
        const name = entry.op || entry.cmd || entry.command;
        if (!name) throw new LogicError(`batch op #${i + 1} is missing "op"`);
        const opArgs = { ...(entry.args || {}), ...stripOp(entry) };
        const def = OPS[name];
        if (!def) throw new LogicError(`batch op #${i + 1}: unknown op "${name}"`);
        if (name === "batch") throw new LogicError("nested batch is not allowed");
        if (name === "project.create") throw new LogicError("project.create is not allowed inside batch");
        results.push(await def.run(project, opArgs, ctx));
      }
      return { results };
    },
  },
};

function stripOp(entry) {
  const out = { ...entry };
  delete out.op;
  delete out.cmd;
  delete out.command;
  delete out.args;
  return out;
}

function normalizeLayerSpec(args) {
  const spec = { ...args };
  const aliases = {
    font_size: "fontSize",
    max_width: "maxWidth",
    line_height: "lineHeight",
    letter_spacing: "letterSpacing",
    stroke_width: "strokeWidth",
    inner_radius: "innerRadius",
    fade_in: "fadeIn",
    fade_out: "fadeOut",
  };
  for (const [from, to] of Object.entries(aliases)) {
    if (spec[from] !== undefined && spec[to] === undefined) spec[to] = spec[from];
  }
  if (spec.at !== undefined && spec.start === undefined) spec.start = spec.at;
  if (spec.from !== undefined && spec.in === undefined) spec.in = spec.from;
  if (spec.color !== undefined && spec.fill === undefined) spec.fill = spec.color;
  if (spec.kind !== undefined && spec.shape === undefined) spec.shape = spec.kind;
  if (spec.comp !== undefined && spec.precomp === undefined && spec.type === "precomp") spec.precomp = spec.comp;
  if (spec.src !== undefined) spec.src = String(spec.src);
  for (const key of ["fill", "stroke", "shadow", "trim", "repeat", "animators", "markers", "motionBlur", "camera", "particles"]) {
    const value = spec[key];
    if (typeof value === "string" && /^[\[{]/.test(value.trim())) {
      try {
        spec[key] = JSON.parse(value);
      } catch {}
    }
  }
  if (spec.motion_blur !== undefined && spec.motionBlur === undefined) spec.motionBlur = spec.motion_blur;
  if (spec.text_path !== undefined && spec.textPath === undefined) spec.textPath = spec.text_path;
  if (spec.path_offset !== undefined && spec.pathOffset === undefined) spec.pathOffset = spec.path_offset;
  if (spec.posterize !== undefined && spec.posterizeTime === undefined) spec.posterizeTime = spec.posterize;
  return spec;
}

/* ------------------------------------------------------------------ */
/*  entry points                                                       */
/* ------------------------------------------------------------------ */

export const OP_ALIASES = {
  init: "project.create",
  create: "project.create",
  info: "project.info",
  inspect: "project.info",
  "comp.new": "comp.add",
  "comp.rm": "comp.remove",
  "comp.ls": "comp.list",
  "layer.new": "layer.add",
  "layer.rm": "layer.remove",
  "layer.ls": "layer.list",
  "layer.mv": "layer.move",
  "layer.dup": "layer.duplicate",
  "key.set": "keyframe.set",
  "key.rm": "keyframe.remove",
  "key.ls": "keyframe.list",
  "expr.set": "expression.set",
  "expr.rm": "expression.remove",
  "mask.rm": "mask.remove",
  "effect.rm": "effect.remove",
  export: "render",
  frame: "still",
  "cache.rm": "cache.clear",
  "project.validate": "validate",
};

export function opName(name) {
  return OP_ALIASES[name] || name;
}

export function loadForOp(args, ctx) {
  const file = findProjectFile(ctx.cwd || process.cwd(), args.project || ctx.projectPath);
  if (!file) throw new LogicError("no project here. Run: lm init [dir]");
  return Project.load(file);
}

export async function runOp(name, args = {}, ctx = {}) {
  const resolved = opName(name);
  const def = OPS[resolved];
  if (!def) {
    throw new LogicError(`unknown operation "${name}". Known: ${Object.keys(OPS).join(", ")}`);
  }
  let project = null;
  if (def.needsProject !== false) project = loadForOp(args, ctx);
  if (def.mutates && project) {
    return withSnapshot(project, resolved, () => def.run(project, args, ctx));
  }
  return def.run(project, args, ctx);
}
