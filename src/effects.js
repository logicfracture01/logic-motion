import { LogicError, clamp } from "./util.js";

/*
 * Colour matrices are 4x5 (RGBA + offset) applied by SVG feColorMatrix.
 * effect:  out = M * in
 */

export const IDENTITY = [
  1, 0, 0, 0, 0,
  0, 1, 0, 0, 0,
  0, 0, 1, 0, 0,
  0, 0, 0, 1, 0,
];

export function multiply(a, b) {
  // Apply b first, then a. Both are 4x5 affine matrices.
  const out = new Array(20).fill(0);
  for (let r = 0; r < 4; r++) {
    for (let col = 0; col < 4; col++) {
      let sum = 0;
      for (let k = 0; k < 4; k++) sum += a[r * 5 + k] * b[k * 5 + col];
      out[r * 5 + col] = sum;
    }
    let sum = a[r * 5 + 4];
    for (let k = 0; k < 4; k++) sum += a[r * 5 + k] * b[k * 5 + 4];
    out[r * 5 + 4] = sum;
  }
  return out;
}

export function saturateMatrix(s) {
  const m = [
    0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0, 0,
    0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0, 0,
    0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s, 0, 0,
    0, 0, 0, 1, 0,
  ];
  return m;
}

export function hueRotateMatrix(deg) {
  const rad = (deg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  return [
    0.213 + cos * 0.787 - sin * 0.213, 0.715 - cos * 0.715 - sin * 0.715, 0.072 - cos * 0.072 + sin * 0.928, 0, 0,
    0.213 - cos * 0.213 + sin * 0.143, 0.715 + cos * 0.285 + sin * 0.14, 0.072 - cos * 0.072 - sin * 0.283, 0, 0,
    0.213 - cos * 0.213 - sin * 0.787, 0.715 - cos * 0.715 + sin * 0.715, 0.072 + cos * 0.928 + sin * 0.072, 0, 0,
    0, 0, 0, 1, 0,
  ];
}

export function brightnessContrastMatrix(brightness = 1, contrast = 1) {
  const slope = brightness * contrast;
  const offset = 0.5 * (1 - contrast);
  return [
    slope, 0, 0, 0, offset,
    0, slope, 0, 0, offset,
    0, 0, slope, 0, offset,
    0, 0, 0, 1, 0,
  ];
}

export function tintMatrix(color, amount) {
  const rgb = hexRgb(color);
  const a = clamp(amount, 0, 1);
  return [
    1 - a + a * rgb[0], a * rgb[1], a * rgb[2], 0, 0,
    a * rgb[0], 1 - a + a * rgb[1], a * rgb[2], 0, 0,
    a * rgb[0], a * rgb[1], 1 - a + a * rgb[2], 0, 0,
    0, 0, 0, 1, 0,
  ];
}

export function sepiaMatrix(amount) {
  const a = clamp(amount, 0, 1);
  return blendMatrix(IDENTITY, [
    0.393, 0.769, 0.189, 0, 0,
    0.349, 0.686, 0.168, 0, 0,
    0.272, 0.534, 0.131, 0, 0,
    0, 0, 0, 1, 0,
  ], a);
}

export function invertMatrix(amount) {
  const a = clamp(amount, 0, 1);
  return [
    1 - 2 * a, 0, 0, 0, a,
    0, 1 - 2 * a, 0, 0, a,
    0, 0, 1 - 2 * a, 0, a,
    0, 0, 0, 1, 0,
  ];
}

export function blendMatrix(a, b, t) {
  return a.map((v, i) => v + (b[i] - v) * t);
}

export function hexRgb(color) {
  const m = String(color).match(/^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})/i);
  if (!m) return [1, 1, 1];
  return [parseInt(m[1], 16) / 255, parseInt(m[2], 16) / 255, parseInt(m[3], 16) / 255];
}

/**
 * Effect catalogue: parameters, defaults and how the scene compiles them.
 * kind: "color" effects fold into one feColorMatrix; "filter" effects are
 * separate SVG filter primitives (order preserved).
 */
export const EFFECTS = {
  blur: { kind: "filter", params: { amount: 12 }, help: "Gaussian blur in pixels" },
  shadow: {
    kind: "filter",
    params: { dx: 8, dy: 8, blur: 8, color: "#000000", opacity: 0.55 },
    help: "Drop shadow",
  },
  glow: {
    kind: "filter",
    params: { radius: 14, color: "#66ccff", opacity: 0.9 },
    help: "Outer glow around the layer's alpha",
  },
  brightness: { kind: "color", params: { amount: 1.15 }, help: "1 = normal, 0 = black, 2 = double" },
  contrast: { kind: "color", params: { amount: 1.2 }, help: "1 = normal" },
  saturation: { kind: "color", params: { amount: 1.4 }, help: "0 = greyscale, 1 = normal, 2 = vivid" },
  hue: { kind: "color", params: { degrees: 30 }, help: "Hue rotation in degrees" },
  grayscale: { kind: "color", params: { amount: 1 }, help: "0..1" },
  sepia: { kind: "color", params: { amount: 1 }, help: "0..1" },
  invert: { kind: "color", params: { amount: 1 }, help: "0..1" },
  tint: { kind: "color", params: { color: "#ff0066", amount: 0.4 }, help: "Mix a colour into the layer" },
  grain: { kind: "filter", params: { amount: 0.25, seed: 7 }, help: "Film grain" },
  outline: {
    kind: "filter",
    params: { width: 3, color: "#ffffff", opacity: 1 },
    help: "Stroke around the layer's alpha (layer style)",
  },
  innerShadow: {
    kind: "filter",
    params: { dx: 4, dy: 4, blur: 5, color: "#000000", opacity: 0.6 },
    help: "Shadow inside the layer's alpha (layer style)",
  },
  posterize: {
    kind: "filter",
    params: { levels: 6 },
    help: "Reduce each colour channel to N levels",
  },
};

export function effectDefaults(type) {
  const def = EFFECTS[type];
  if (!def) throw new LogicError(`unknown effect "${type}". Known: ${Object.keys(EFFECTS).join(", ")}`);
  return { type, ...structuredClone(def.params) };
}

/** Fold one colour effect into a running 4x5 matrix. */
export function applyColorEffect(matrix, effect, params) {
  const p = { ...EFFECTS[effect].params, ...params };
  switch (effect) {
    case "brightness":
    case "contrast":
      return matrix;
    case "saturation":
      return multiply(matrix, saturateMatrix(Number(p.amount)));
    case "hue":
      return multiply(matrix, hueRotateMatrix(Number(p.degrees)));
    case "grayscale":
      return multiply(matrix, blendMatrix(IDENTITY, saturateMatrix(0), clamp(Number(p.amount), 0, 1)));
    case "sepia":
      return multiply(matrix, sepiaMatrix(Number(p.amount)));
    case "invert":
      return multiply(matrix, invertMatrix(Number(p.amount)));
    case "tint":
      return multiply(matrix, tintMatrix(p.color, Number(p.amount)));
    default:
      return matrix;
  }
}

/** Apply a folded matrix plus independent brightness/contrast values. */
export function buildColorMatrix(effects) {
  let matrix = IDENTITY;
  let brightness = 1;
  let contrast = 1;
  for (const fx of effects) {
    if (fx.type === "brightness") brightness *= Number(fx.amount ?? 1);
    else if (fx.type === "contrast") contrast *= Number(fx.amount ?? 1);
    else matrix = applyColorEffect(matrix, fx.type, fx);
  }
  if (brightness !== 1 || contrast !== 1) {
    matrix = multiply(matrix, brightnessContrastMatrix(brightness, contrast));
  }
  return matrix;
}

export function isColorEffect(type) {
  return EFFECTS[type]?.kind === "color";
}
