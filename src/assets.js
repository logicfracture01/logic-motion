import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { FFMPEG, extractFrames } from "./ffmpeg.js";
import { LogicError, even, hashString, round } from "./util.js";
import { resolveComp } from "./project.js";

export function assetKey(comp, layer) {
  return `${comp.id}:${layer.id}`;
}

/** Extract every video layer's span (recursively through precomps). */
export function prepareAssets(project, comp, fps, { onLog } = {}) {
  const assets = new Map();
  const visited = new Set();

  const walk = (current, depth) => {
    if (depth > 8) throw new LogicError("compositions are nested more than 8 levels deep");
    if (visited.has(current.id)) return;
    visited.add(current.id);
    for (const layer of current.layers) {
      if (layer.type === "video" && layer.enabled !== false) {
        const key = assetKey(current, layer);
        assets.set(key, prepareVideo(project, comp, current, layer, fps, onLog));
      } else if (layer.type === "precomp" && layer.enabled !== false) {
        const sub = resolveComp(project.data, layer.precomp.comp);
        walk(sub, depth + 1);
      }
    }
  };
  walk(comp, 0);
  return assets;
}

function prepareVideo(project, rootComp, comp, layer, fps, onLog) {
  const src = project.resolve(layer.media.src);
  if (!fs.existsSync(src)) throw new LogicError(`video file not found: ${layer.media.src} (layer "${layer.name}")`);
  const st = fs.statSync(src);
  const target = targetSize(rootComp, layer);
  const key = [
    src, st.size, Math.round(st.mtimeMs), layer.in, layer.duration, layer.speed,
    fps, target.width, target.height,
  ].join("|");
  const hash = hashString(key).toString(16);
  const dir = path.join(project.cacheDir(), "frames", `${comp.id}-${layer.id}-${hash}`);
  const metaFile = path.join(dir, "meta.json");

  if (fs.existsSync(metaFile)) {
    try {
      const meta = JSON.parse(fs.readFileSync(metaFile, "utf8"));
      if (meta.key === key && meta.count > 0 && fs.existsSync(path.join(dir, "f000000.png"))) {
        return { kind: "sequence", ...meta };
      }
    } catch {}
  }

  onLog?.(`extracting ${layer.name} (${round(layer.duration, 2)}s @ ${fps}fps)`);
  const count = extractFrames({
    src,
    inPoint: layer.in,
    duration: layer.duration,
    speed: layer.speed,
    fps,
    width: target.width,
    height: target.height,
    outDir: dir,
    onLine: onLog,
  });
  const meta = { key, count, fps, width: target.width, height: target.height, dir };
  fs.writeFileSync(metaFile, JSON.stringify(meta, null, 2));
  return { kind: "sequence", ...meta };
}

function targetSize(rootComp, layer) {
  const naturalW = Number(layer.media.sourceWidth || layer.media.width || 640);
  const naturalH = Number(layer.media.sourceHeight || layer.media.height || 360);
  const maxW = Math.max(rootComp.width * 1.25, 640);
  let width = Math.min(naturalW, maxW);
  let height = (naturalH * width) / naturalW;
  width = even(width);
  height = even(height);
  return { width, height };
}

/** Extract only the frame needed for a still, per video layer. */
export function prepareStillAssets(project, comp, fps, time, { onLog } = {}) {
  const assets = new Map();
  const visited = new Set();

  const walk = (current, t, depth) => {
    if (depth > 8) throw new LogicError("compositions are nested more than 8 levels deep");
    const visitKey = `${current.id}@${round(t, 4)}`;
    if (visited.has(visitKey)) return;
    visited.add(visitKey);
    for (const layer of current.layers) {
      if (layer.enabled === false) continue;
      if (layer.type === "video") {
        const local = t - layer.start;
        if (local < -1e-6 || local > layer.duration + 1e-6) continue;
        const sourceTime = layer.in + Math.max(0, Math.min(layer.duration, local)) * layer.speed;
        assets.set(assetKey(current, layer), extractStill(project, comp, current, layer, sourceTime, onLog));
      } else if (layer.type === "precomp") {
        const local = t - layer.start;
        if (local < -1e-6 || local > layer.duration + 1e-6) continue;
        const sub = resolveComp(project.data, layer.precomp.comp);
        const subT = layer.in + Math.max(0, Math.min(layer.duration, local)) * layer.speed;
        walk(sub, subT, depth + 1);
      }
    }
  };
  walk(comp, time, 0);
  return assets;
}

function extractStill(project, rootComp, comp, layer, sourceTime, onLog) {
  const src = project.resolve(layer.media.src);
  if (!fs.existsSync(src)) throw new LogicError(`video file not found: ${layer.media.src} (layer "${layer.name}")`);
  const st = fs.statSync(src);
  const target = targetSize(rootComp, layer);
  const key = [src, st.size, Math.round(st.mtimeMs), round(sourceTime, 4), target.width, target.height].join("|");
  const hash = hashString(key).toString(16);
  const dir = path.join(project.cacheDir(), "stills", `${comp.id}-${layer.id}-${hash}`);
  const file = path.join(dir, "frame.png");
  if (fs.existsSync(file)) return { kind: "single", path: file, width: target.width, height: target.height };

  fs.mkdirSync(dir, { recursive: true });
  onLog?.(`extracting still from ${layer.name} at ${round(sourceTime, 2)}s`);
  const args = [
    "-y", "-hide_banner", "-v", "error",
    "-ss", String(sourceTime),
    "-i", src,
    "-frames:v", "1",
    "-vf", `scale=${target.width}:${target.height}:flags=lanczos`,
    file,
  ];
  const res = spawnSync(FFMPEG, args, { encoding: "utf8" });
  if (res.status !== 0) {
    throw new LogicError(`could not extract a still from ${path.basename(src)}: ${(res.stderr || "").trim().split("\n").pop()}`);
  }
  return { kind: "single", path: file, width: target.width, height: target.height };
}

export function frameFile(asset, index) {
  if (asset.kind === "single") return asset.path;
  const i = Math.max(0, Math.min(asset.count - 1, index));
  return path.join(asset.dir, `f${String(i).padStart(6, "0")}.png`);
}
