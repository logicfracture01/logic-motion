import { spawnSync } from "node:child_process";

export class LogicError extends Error {
  constructor(message, exitCode = 1) {
    super(message);
    this.exitCode = exitCode;
  }
}

/** True if `bin` can be executed. */
export function hasBinary(bin) {
  const res = spawnSync(bin, ["--version"], { stdio: "ignore" });
  return res.error === undefined || res.status !== null;
}

/**
 * Parse a human time into seconds.
 * Accepts: 12, 1.5, "12s", "1m30s", "1h2m3s", "01:30", "00:01:30.5", "-3s"
 */
export function parseTime(input) {
  if (typeof input === "number") {
    if (!Number.isFinite(input)) throw new LogicError(`invalid time: ${input}`);
    return input;
  }
  let s = String(input).trim();
  if (!s) throw new LogicError("empty time value");

  let sign = 1;
  if (s.startsWith("-")) {
    sign = -1;
    s = s.slice(1);
  }

  if (s.includes(":")) {
    const parts = s.split(":");
    if (parts.length > 3) throw new LogicError(`invalid time: ${input}`);
    const nums = parts.map((p) => {
      const n = Number(p);
      if (!Number.isFinite(n) || n < 0) throw new LogicError(`invalid time: ${input}`);
      return n;
    });
    while (nums.length < 3) nums.unshift(0);
    const [h, m, sec] = nums;
    return sign * (h * 3600 + m * 60 + sec);
  }

  const unitRe = /^(\d+(?:\.\d+)?)(ms|h|m|s)$/i;
  if (/^(?:\d+(?:\.\d+)?(?:ms|h|m|s))+$/i.test(s)) {
    let total = 0;
    for (const tok of s.match(/\d+(?:\.\d+)?(?:ms|h|m|s)/gi) || []) {
      const m = tok.match(unitRe);
      const v = Number(m[1]);
      const u = m[2].toLowerCase();
      total += u === "ms" ? v / 1000 : u === "h" ? v * 3600 : u === "m" ? v * 60 : v;
    }
    return sign * total;
  }

  const n = Number(s);
  if (!Number.isFinite(n)) throw new LogicError(`invalid time: ${input}`);
  return sign * n;
}

/** Format seconds as HH:MM:SS.mmm */
export function formatTime(sec) {
  if (!Number.isFinite(sec)) return "??:??:??.???";
  const neg = sec < 0;
  sec = Math.abs(sec);
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = Math.floor(sec % 60);
  const ms = Math.round((sec - Math.floor(sec)) * 1000);
  const pad = (n, w = 2) => String(n).padStart(w, "0");
  return `${neg ? "-" : ""}${pad(h)}:${pad(m)}:${pad(s)}.${pad(ms, 3)}`;
}

/** Compact duration: 1:23 or 1:02:03 */
export function formatDuration(sec) {
  if (!Number.isFinite(sec)) return "--:--";
  const neg = sec < 0;
  sec = Math.abs(sec);
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = Math.floor(sec % 60);
  const pad = (n) => String(n).padStart(2, "0");
  const body = h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
  return neg ? `-${body}` : body;
}

/** Seconds -> ffmpeg timestamp (no unit suffix). */
export function ffTime(sec) {
  return Math.max(0, sec).toFixed(6).replace(/0+$/, "").replace(/\.$/, "") || "0";
}

export function shortId(len = 6) {
  const abc = "abcdefghijklmnopqrstuvwxyz0123456789";
  let s = "";
  for (let i = 0; i < len; i++) s += abc[Math.floor(Math.random() * abc.length)];
  return s;
}

export function clamp(v, lo, hi) {
  return Math.min(hi, Math.max(lo, v));
}

export function lerp(a, b, t) {
  if (Array.isArray(a) || Array.isArray(b)) {
    const aa = Array.isArray(a) ? a : [a];
    const bb = Array.isArray(b) ? b : [b];
    const n = Math.max(aa.length, bb.length);
    const out = [];
    for (let i = 0; i < n; i++) out.push(lerp(aa[i] ?? aa[aa.length - 1] ?? 0, bb[i] ?? bb[bb.length - 1] ?? 0, t));
    return out;
  }
  return a + (b - a) * t;
}

/** Round to N decimals without float dust. */
export function round(v, n = 4) {
  if (Array.isArray(v)) return v.map((x) => round(x, n));
  const f = 10 ** n;
  return Math.round(v * f) / f;
}

export function clone(obj) {
  return JSON.parse(JSON.stringify(obj));
}

export function isNumericValue(v) {
  if (typeof v === "number") return Number.isFinite(v);
  if (Array.isArray(v)) return v.length > 0 && v.every((x) => typeof x === "number" && Number.isFinite(x));
  return false;
}

const PATH_RE = /^(?:[^.[\]]+|\[(?:\d+|"[^"]*"|'[^']*')\])+/;

/** Split a dot/bracket path into keys: "a.b[0].c" -> ["a","b",0,"c"] */
export function splitPath(p) {
  const s = String(p).trim();
  if (!s || !PATH_RE.test(s)) throw new LogicError(`invalid property path: ${p}`);
  const parts = [];
  s.replace(/\[\s*(?:"([^"]*)"|'([^']*)'|(\d+))\s*\]|([^.[\]]+)/g, (_, q1, q2, idx, key) => {
    if (idx !== undefined) parts.push(Number(idx));
    else if (q1 !== undefined) parts.push(q1);
    else if (q2 !== undefined) parts.push(q2);
    else parts.push(key.replace(/\s+/g, ""));
    return "";
  });
  return parts;
}

export function getPath(obj, path, fallback) {
  let cur = obj;
  for (const key of splitPath(path)) {
    if (cur === null || cur === undefined) return fallback;
    cur = cur[key];
  }
  return cur === undefined ? fallback : cur;
}

export function hasPath(obj, path) {
  let cur = obj;
  for (const key of splitPath(path)) {
    if (cur === null || cur === undefined || !(key in Object(cur))) return false;
    cur = cur[key];
  }
  return true;
}

export function setPath(obj, path, value) {
  const parts = splitPath(path);
  if (!parts.length) throw new LogicError("empty property path");
  let cur = obj;
  for (let i = 0; i < parts.length - 1; i++) {
    const key = parts[i];
    if (cur[key] === undefined || cur[key] === null) {
      cur[key] = typeof parts[i + 1] === "number" ? [] : {};
    }
    cur = cur[key];
  }
  cur[parts[parts.length - 1]] = value;
  return obj;
}

export function deletePath(obj, path) {
  const parts = splitPath(path);
  const last = parts.pop();
  let cur = obj;
  for (const key of parts) {
    if (cur === null || cur === undefined) return false;
    cur = cur[key];
  }
  if (cur && typeof cur === "object" && last in cur) {
    delete cur[last];
    return true;
  }
  return false;
}

/* ---------------- colour ---------------- */

const NAMED = {
  transparent: "#00000000",
  black: "#000000",
  white: "#ffffff",
  red: "#ff0000",
  green: "#008000",
  blue: "#0000ff",
  yellow: "#ffff00",
  cyan: "#00ffff",
  magenta: "#ff00ff",
  gray: "#808080",
  grey: "#808080",
  orange: "#ffa500",
  purple: "#800080",
  pink: "#ffc0cb",
};

/** Normalise a colour to #rrggbb / #rrggbbaa. Named CSS colours pass through. */
export function normColor(input, fallback = "#000000") {
  if (input === undefined || input === null || input === "") return fallback;
  let s = String(input).trim();
  const named = NAMED[s.toLowerCase()];
  if (named) s = named;
  if (/^#[0-9a-f]{3,8}$/i.test(s)) {
    const h = s.slice(1);
    if (h.length === 3 || h.length === 4) {
      return "#" + [...h].map((c) => c + c).join("").toLowerCase();
    }
    if (h.length === 6 || h.length === 8) return "#" + h.toLowerCase();
  }
  if (/^[a-z]+$/i.test(s)) return s.toLowerCase();
  throw new LogicError(`invalid colour: ${input}`);
}

/** A fill is either a colour string or {type, angle, stops}. */
export function normFill(input, fallback = "#ffffff") {
  if (!input) return fallback;
  if (typeof input === "string" && ["none", "transparent", "inherit"].includes(input.trim().toLowerCase())) {
    return input.trim().toLowerCase();
  }
  if (typeof input === "object") {
    const type = input.type || "linear";
    if (!["solid", "linear", "radial"].includes(type)) throw new LogicError(`invalid gradient type: ${type}`);
    if (type === "solid") return normColor(input.color, fallback);
    const stops = Array.isArray(input.stops) ? input.stops : [];
    if (stops.length < 2) throw new LogicError("a gradient needs at least two stops");
    return {
      type,
      angle: Number(input.angle ?? 90),
      stops: stops.map((st, i) => ({
        at: clamp(Number(st.at ?? i / (stops.length - 1)), 0, 1),
        color: normColor(st.color, "#000000"),
        opacity: st.opacity === undefined ? 1 : clamp(Number(st.opacity), 0, 1),
      })),
    };
  }
  return normColor(input, fallback);
}

/** Parse shorthand "linear:#f06,#0cf" or "radial:#fff,#000@1". */
export function parseFillShorthand(str) {
  if (typeof str !== "string") return str;
  const m = str.match(/^(linear|radial)\s*:\s*(.+)$/i);
  if (!m) return normColor(str);
  const stops = m[2].split(",").map((tok, i, all) => {
    const [color, at] = tok.trim().split("@");
    return { color: normColor(color.trim()), at: at !== undefined ? Number(at) : i / Math.max(1, all.length - 1) };
  });
  return { type: m[1].toLowerCase(), angle: 90, stops };
}

/* ---------------- easing ---------------- */

const EASES = {
  linear: [0, 0, 1, 1],
  ease: [0.25, 0.1, 0.25, 1],
  easein: [0.42, 0, 1, 1],
  easeout: [0, 0, 0.58, 1],
  easeinout: [0.42, 0, 0.58, 1],
  smooth: [0.42, 0, 0.58, 1],
  in: [0.42, 0, 1, 1],
  out: [0, 0, 0.58, 1],
  inout: [0.42, 0, 0.58, 1],
  expoout: [0.16, 1, 0.3, 1],
  expoin: [0.7, 0, 0.84, 0],
  backout: [0.34, 1.56, 0.64, 1],
  backin: [0.36, 0, 0.66, -0.56],
  bounce: [0.34, 1.56, 0.64, 1],
};

function bezier(x1, y1, x2, y2) {
  const cx = 3 * x1;
  const bx = 3 * (x2 - x1) - cx;
  const ax = 1 - cx - bx;
  const cy = 3 * y1;
  const by = 3 * (y2 - y1) - cy;
  const ay = 1 - cy - by;
  const sampleX = (t) => ((ax * t + bx) * t + cx) * t;
  const sampleY = (t) => ((ay * t + by) * t + cy) * t;
  const sampleDX = (t) => (3 * ax * t + 2 * bx) * t + cx;
  return (x) => {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    let t = x;
    for (let i = 0; i < 8; i++) {
      const dx = sampleX(t) - x;
      if (Math.abs(dx) < 1e-7) return sampleY(t);
      const d = sampleDX(t);
      if (Math.abs(d) < 1e-7) break;
      t -= dx / d;
    }
    let lo = 0;
    let hi = 1;
    t = x;
    for (let i = 0; i < 30; i++) {
      const v = sampleX(t);
      if (Math.abs(v - x) < 1e-7) break;
      if (v < x) lo = t;
      else hi = t;
      t = (lo + hi) / 2;
    }
    return sampleY(t);
  };
}

const easeCache = new Map();

/** Get an easing function. Accepts a name, "hold", or [x1,y1,x2,y2]. */
export function easingFor(ease) {
  if (ease === undefined || ease === null || ease === "linear") return (x) => x;
  if (typeof ease === "function") return ease;
  if (ease === "hold" || ease === "step" || ease === "none") return () => 0;
  let spec = ease;
  if (typeof spec === "string") {
    const key = spec.toLowerCase().replace(/[\s_-]/g, "");
    if (key === "hold" || key === "step") return () => 0;
    spec = EASES[key] || EASES[key.replace(/^(ease)/, "")] || null;
    if (!spec) throw new LogicError(`unknown easing "${ease}". Try linear, easeIn, easeOut, easeInOut, expoOut, backOut, hold, or [x1,y1,x2,y2]`);
  }
  if (Array.isArray(spec)) {
    if (spec.length !== 4 || spec.some((n) => !Number.isFinite(Number(n)))) {
      throw new LogicError("bezier easing needs four numbers: [x1,y1,x2,y2]");
    }
    const key = spec.join(",");
    if (!easeCache.has(key)) {
      const [x1, y1, x2, y2] = spec.map(Number);
      easeCache.set(key, bezier(clamp(x1, 0, 1), y1, clamp(x2, 0, 1), y2));
    }
    return easeCache.get(key);
  }
  throw new LogicError(`invalid easing: ${JSON.stringify(ease)}`);
}

/* ---------------- deterministic randomness ---------------- */

export function mulberry32(seed) {
  let a = seed >>> 0;
  return function random() {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function hashString(str) {
  let h = 2166136261 >>> 0;
  for (let i = 0; i < str.length; i++) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

export function hashSeed(seed) {
  if (typeof seed === "number" && Number.isFinite(seed)) return seed >>> 0;
  return hashString(String(seed ?? "logic-motion"));
}

/** Smooth 1-D value noise in [-1,1]. */
export function noise1D(x, seed = 0) {
  const xi = Math.floor(x);
  const xf = x - xi;
  const rand = mulberry32(hashSeed(seed) + xi * 374761393);
  const a = rand() * 2 - 1;
  const b = rand() * 2 - 1;
  const s = xf * xf * (3 - 2 * xf);
  return a + (b - a) * s;
}

export function randomSeeded(seed, index = 0) {
  return mulberry32(hashSeed(seed) + Math.floor(index) * 1013904223)();
}

/* ---------------- misc ---------------- */

export function bytes(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function even(n) {
  return n % 2 === 0 ? Math.round(n) : Math.round(n) + 1;
}

/** Parse "1920x1080" / "1920:1080" / "1920×1080". */
export function parseSize(str, what = "size") {
  const m = String(str).match(/^(\d+)\s*[x×:]\s*(\d+)$/i);
  if (!m) throw new LogicError(`invalid ${what} "${str}" (expected WxH, e.g. 1920x1080)`);
  const width = Number(m[1]);
  const height = Number(m[2]);
  if (width < 2 || height < 2) throw new LogicError(`${what} must be at least 2x2`);
  return { width, height };
}

/** Parse "0,0" / "[10,20]" / "10" into a number or array of numbers. */
export function parseNumberish(input, what = "value") {
  if (typeof input === "number") {
    if (!Number.isFinite(input)) throw new LogicError(`invalid ${what}: ${input}`);
    return input;
  }
  if (Array.isArray(input)) return input.map((n) => parseNumberish(n, what));
  let s = String(input).trim();
  if (!s) throw new LogicError(`empty ${what}`);
  if (s.startsWith("[") || s.startsWith("{")) {
    let parsed;
    try {
      parsed = JSON.parse(s);
    } catch {
      throw new LogicError(`invalid JSON ${what}: ${input}`);
    }
    if (typeof parsed === "number" || Array.isArray(parsed)) return parseNumberish(parsed, what);
    return parsed;
  }
  const parts = s.split(",").map((p) => p.trim()).filter((p) => p !== "");
  if (parts.length > 1) return parts.map((p) => parseNumberish(p, what));
  const n = Number(s);
  if (!Number.isFinite(n)) throw new LogicError(`invalid ${what}: ${input}`);
  return n;
}

/** Parse an arbitrary CLI value: JSON, number/array, boolean, else string. */
export function parseValue(input) {
  if (typeof input !== "string") return input;
  const s = input.trim();
  if (/^(true|false)$/i.test(s)) return /^true$/i.test(s);
  if (s === "null") return null;
  if (s.startsWith("[") || s.startsWith("{")) {
    try {
      return JSON.parse(s);
    } catch {
      return s;
    }
  }
  if (/^-?\d+(\.\d+)?$/.test(s)) return Number(s);
  if (/^-?\d+(\.\d+)?(\s*,\s*-?\d+(\.\d+)?)+$/.test(s)) {
    return s.split(",").map((p) => Number(p.trim()));
  }
  return s;
}

export function plural(n, one, many = one + "s") {
  return `${n} ${n === 1 ? one : many}`;
}

export function escapeRegExp(s) {
  return String(s).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}
