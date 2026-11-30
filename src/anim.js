import { LogicError, easingFor, getPath, isNumericValue, lerp, noise1D, randomSeeded, round, clamp } from "./util.js";

/** Validate and sort a keyframe list (does not mutate). */
export function normalizeKeyframes(list, where = "keyframes") {
  if (!Array.isArray(list) || list.length === 0) throw new LogicError(`${where}: expected a non-empty array`);
  const out = list.map((k, i) => {
    const t = Number(k.t);
    if (!Number.isFinite(t)) throw new LogicError(`${where}[${i}]: t must be a number`);
    if (!isNumericValue(k.v)) throw new LogicError(`${where}[${i}]: v must be a number or an array of numbers`);
    const kf = { t, v: k.v };
    if (k.ease !== undefined) {
      easingFor(k.ease); // validate
      kf.ease = k.ease;
    }
    return kf;
  });
  out.sort((a, b) => a.t - b.t);
  for (let i = 1; i < out.length; i++) {
    if (Math.abs(out[i].t - out[i - 1].t) < 1e-9) {
      throw new LogicError(`${where}: duplicate keyframe at t=${out[i].t}`);
    }
  }
  return out;
}

/** Sample keyframes at time t (seconds, composition time). */
export function sampleKeyframes(list, t) {
  if (!list.length) return undefined;
  if (t <= list[0].t) return list[0].v;
  if (t >= list[list.length - 1].t) return list[list.length - 1].v;
  let i = 0;
  while (i < list.length - 1 && t >= list[i + 1].t) i++;
  const a = list[i];
  const b = list[i + 1];
  const span = b.t - a.t;
  if (span <= 0) return b.v;
  let u = (t - a.t) / span;
  const ease = easingFor(a.ease);
  u = clamp(ease(u), -2, 3);
  return round(lerp(a.v, b.v, u), 5);
}

const expressionCache = new Map();

/** Compile an expression to a function (throws a readable error). */
export function compileExpression(expr) {
  const src = String(expr).trim();
  if (!src) throw new LogicError("expression is empty");
  if (expressionCache.has(src)) return expressionCache.get(src);
  let fn;
  try {
    fn = new Function(
      "scope",
      `"use strict";
       const { t, time, lt, dur, start, speed, fps, w, h, value, index, layer, comp,
               thisComp, thisLayer, compLayer, otherLayer, marker, markers,
               Math, PI, TAU, sin, cos, tan, abs, floor, ceil, round, min, max, pow, sqrt, atan2,
               lerp, clamp, smoothstep, linear, ease, loop, pingpong, wiggle, noise, random,
               valueAt, seedRandom, deg, rad, exp, log } = scope;
       return (${src});`,
    );
  } catch (e) {
    if (e instanceof SyntaxError) throw new LogicError(`expression syntax error: ${e.message}\n  ${src}`);
    throw e;
  }
  expressionCache.set(src, fn);
  return fn;
}

/** True when the expression compiles. */
export function checkExpression(expr) {
  compileExpression(expr);
  return true;
}

/**
 * Evaluate one layer property at comp time `t`.
 * Keyframes use composition time; expressions receive both comp time (t) and
 * layer-local time (lt).
 */
export function sampleProperty(layer, path, t, env = {}) {
  const base = getPath(layer, path);
  let value = base;
  const kfs = layer.keyframes?.[path];
  if (Array.isArray(kfs) && kfs.length) value = sampleKeyframes(kfs, t);
  if (value === undefined) return undefined;

  const expr = layer.expressions?.[path];
  if (expr) {
    const fn = compileExpression(expr);
    value = evaluate(fn, {
      ...env,
      t,
      time: t,
      lt: t - (Number(layer.start) || 0),
      dur: Number(layer.duration) || 0,
      start: Number(layer.start) || 0,
      speed: Number(layer.speed) || 1,
      value,
      layer,
      comp: env.comp,
    });
  }
  return value;
}

function evaluate(fn, scope) {
  const helpers = {
    ...scope,
    Math,
    PI: Math.PI,
    TAU: Math.PI * 2,
    sin: Math.sin,
    cos: Math.cos,
    tan: Math.tan,
    abs: Math.abs,
    floor: Math.floor,
    ceil: Math.ceil,
    round: Math.round,
    min: Math.min,
    max: Math.max,
    pow: Math.pow,
    sqrt: Math.sqrt,
    atan2: Math.atan2,
    exp: Math.exp,
    log: Math.log,
    deg: (r) => (r * 180) / Math.PI,
    rad: (d) => (d * Math.PI) / 180,
    lerp,
    clamp,
    smoothstep: (a, b, x) => {
      const u = clamp((x - a) / (b - a || 1), 0, 1);
      return u * u * (3 - 2 * u);
    },
    linear: (time, t0, t1, v0, v1) => {
      if (t1 === t0) return time < t0 ? v0 : v1;
      return v0 + (v1 - v0) * clamp((time - t0) / (t1 - t0), 0, 1);
    },
    ease: (x, t0, t1, v0, v1, style = "easeInOut") => {
      if (t1 === t0) return v0;
      const u = clamp((x - t0) / (t1 - t0), 0, 1);
      return v0 + (v1 - v0) * easingFor(style)(u);
    },
    loop: (time, duration) => {
      if (!duration) return 0;
      return ((time % duration) + duration) % duration;
    },
    pingpong: (time, duration) => {
      if (!duration) return 0;
      const u = (((time % (duration * 2)) + duration * 2) % (duration * 2)) / duration;
      return u <= 1 ? u : 2 - u;
    },
    wiggle: (freq = 1, amp = 10, seed = 1) => noise1D(scope.lt * freq, seed) * amp,
    noise: (x, seed = 1) => noise1D(Number(x), seed),
    random: (seed = 1, i = 0) => randomSeeded(seed, i),
    seedRandom: (seed, timeless = false) => {
      let i = 0;
      const fixed = Math.floor(randomSeeded(seed, 0) * 1e9);
      return () => randomSeeded(timeless ? fixed : fixed + i++, 0);
    },
    valueAt: (otherPath, time = scope.t) => {
      const layer = scope.layer;
      if (!layer) return undefined;
      const other = getPath(layer, otherPath);
      const kfs = layer.keyframes?.[otherPath];
      return Array.isArray(kfs) && kfs.length ? sampleKeyframes(kfs, time) : other;
    },
  };

  const comp = scope.comp;
  const currentLayer = scope.layer;
  const compLayer = (ref) => findCompLayer(comp, ref);
  const markerList = (currentLayer?.markers?.length ? currentLayer.markers : comp?.markers) || [];
  const marker = makeMarkerApi(markerList);
  helpers.thisComp = comp;
  helpers.thisLayer = currentLayer;
  helpers.compLayer = compLayer;
  helpers.otherLayer = compLayer;
  helpers.marker = marker;
  helpers.markers = markerList;

  try {
    return roundValue(fn(helpers));
  } catch (e) {
    throw new LogicError(
      `expression failed on ${scope.layer?.name ? `layer "${scope.layer.name}"` : "layer"} at t=${round(scope.t, 3)}: ${e.message}`,
    );
  }
}

function findCompLayer(comp, ref) {
  if (!comp?.layers) return null;
  const key = String(ref);
  return comp.layers.find((l) => l.id === key)
    || comp.layers.find((l) => String(l.name).toLowerCase() === key.toLowerCase())
    || (/^#?\d+$/.test(key) ? comp.layers[Number(key.replace("#", "")) - 1] || null : null);
}

function makeMarkerApi(list) {
  const sorted = [...(list || [])].sort((a, b) => a.time - b.time);
  const nearest = (time = 0) => {
    let best = null;
    for (const m of sorted) {
      if (!best || Math.abs(m.time - time) < Math.abs(best.time - time)) best = m;
    }
    return best;
  };
  const before = (time = 0) => [...sorted].reverse().find((m) => m.time <= time) || null;
  const after = (time = 0) => sorted.find((m) => m.time >= time) || null;
  const at = (time) => sorted.find((m) => Math.abs(m.time - time) < 1e-6) || null;
  const named = (name) => sorted.find((m) => String(m.name).toLowerCase() === String(name).toLowerCase()) || null;
  return { nearest, before, after, at, named, list: sorted };
}

function roundValue(v) {
  if (typeof v === "number") return Number.isFinite(v) ? round(v, 5) : 0;
  if (Array.isArray(v)) return v.map(roundValue);
  return v;
}

/** All animatable property paths for a layer, with defaults. */
export function animatablePaths(layer) {
  const list = [
    "transform.position",
    "transform.anchor",
    "transform.scale",
    "transform.rotation",
    "transform.opacity",
    "transform.z",
  ];
  if (layer.type === "shape") {
    list.push("shape.width", "shape.height", "shape.radius", "shape.strokeWidth");
    if (layer.shape?.trim) list.push("shape.trim.start", "shape.trim.end", "shape.trim.offset");
    if (layer.shape?.repeat) list.push("shape.repeat.opacity");
  }
  if (layer.type === "solid") {
    list.push("solid.width", "solid.height", "solid.radius");
  }
  if (layer.type === "text") {
    list.push("text.size", "text.letterSpacing", "text.lineHeight", "text.maxWidth", "text.pathOffset");
    layer.text?.animators?.forEach((a, i) => {
      list.push(
        `text.animators[${i}].range.start`,
        `text.animators[${i}].range.end`,
        `text.animators[${i}].range.offset`,
        `text.animators[${i}].properties.position`,
        `text.animators[${i}].properties.scale`,
        `text.animators[${i}].properties.rotation`,
        `text.animators[${i}].properties.opacity`,
        `text.animators[${i}].properties.tracking`,
        `text.animators[${i}].properties.blur`,
      );
    });
  }
  if (layer.type === "camera") list.push("camera.zoom", "camera.focus", "camera.aperture");
  if (layer.type === "particles") {
    list.push("particles.count", "particles.life", "particles.size", "particles.sizeVariance", "particles.opacity", "particles.spread", "particles.jitter", "particles.rotation");
  }
  if (layer.type === "audio") list.push("audio.volume");
  if (layer.type === "video" || layer.type === "image") list.push("media.width", "media.height");
  layer.masks?.forEach((m, i) => {
    list.push(`masks[${i}].feather`, `masks[${i}].opacity`);
    if (m.width !== undefined) list.push(`masks[${i}].width`, `masks[${i}].height`);
  });
  layer.effects?.forEach((fx, i) => {
    for (const [k, v] of Object.entries(fx)) {
      if (typeof v === "number") list.push(`effects[${i}].${k}`);
    }
  });
  return list;
}

export const ALIASES = {
  position: "transform.position",
  anchor: "transform.anchor",
  scale: "transform.scale",
  rotation: "transform.rotation",
  opacity: "transform.opacity",
  volume: "audio.volume",
  size: "text.size",
  radius: "shape.radius",
  width: "shape.width",
  height: "shape.height",
  color: "text.color",
  z: "transform.z",
  zoom: "camera.zoom",
  focus: "camera.focus",
  aperture: "camera.aperture",
};

export function canonicalPath(layer, path) {
  if (ALIASES[path]) return ALIASES[path];
  if (path === "start" || path === "end" || path === "duration" || path === "in" || path === "speed" || path === "name" || path === "blend" || path === "enabled") {
    return path;
  }
  return path;
}
