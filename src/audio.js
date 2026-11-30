import fs from "node:fs";
import path from "node:path";
import { runFfmpegSync } from "./ffmpeg.js";
import { LogicError, round } from "./util.js";

/** Chained atempo that stays inside ffmpeg's 0.5–2.0 per-stage range. */
export function atempoChain(speed) {
  const out = [];
  let s = Number(speed) || 1;
  while (s < 0.5 - 1e-9) {
    out.push("atempo=0.5");
    s /= 0.5;
  }
  while (s > 2 + 1e-9) {
    out.push("atempo=2");
    s /= 2;
  }
  if (Math.abs(s - 1) > 1e-6) out.push(`atempo=${s.toFixed(6)}`);
  return out;
}

/** True if this composition contributes any audible track. */
export function hasAudio(comp) {
  return comp.layers.some((layer) => {
    if (layer.enabled === false) return false;
    if (layer.type === "audio") return layer.audio?.enabled !== false;
    if (layer.type === "video") return layer.media?.hasAudio && layer.audio?.enabled !== false;
    return false;
  });
}

function volumeExpression(layer, compDuration, offset) {
  const base = Number(layer.audio?.volume ?? 1);
  const kfs = layer.keyframes?.["audio.volume"];
  const time = offset > 0 ? `(t+${num(offset)})` : "t";
  let expr = num(base);
  if (Array.isArray(kfs) && kfs.length) {
    expr = piecewise(kfs, time);
  }
  const parts = [`(${expr})`];
  const start = Number(layer.start);
  const end = start + Number(layer.duration);
  const fadeIn = Number(layer.audio?.fadeIn || 0);
  const fadeOut = Number(layer.audio?.fadeOut || 0);
  if (fadeIn > 0) {
    parts.push(`if(lt(${time},${num(start + fadeIn)}),max(0,min(1,(${time}-${num(start)})/${num(fadeIn)})),1)`);
  }
  if (fadeOut > 0) {
    parts.push(`if(gt(${time},${num(end - fadeOut)}),max(0,min(1,(${num(end)}-${time})/${num(fadeOut)})),1)`);
  }
  return parts.join("*");
}

function piecewise(kfs, time) {
  if (!kfs.length) return "1";
  const list = [...kfs].sort((a, b) => a.t - b.t);
  let expr = num(list[list.length - 1].v);
  for (let i = list.length - 2; i >= 0; i--) {
    const a = list[i];
    const b = list[i + 1];
    const span = b.t - a.t;
    const inner = span > 0
      ? `${num(safe(a.v))}+(${num(safe(b.v))}-${num(safe(a.v))})*(${time}-${num(a.t)})/${num(span)}`
      : num(safe(a.v));
    expr = `if(lt(${time},${num(b.t)}),${inner},${expr})`;
  }
  return expr;
}

function safe(v) {
  return typeof v === "number" ? v : Array.isArray(v) ? v[0] : 0;
}

function num(n) {
  return String(round(Number(n) || 0, 6));
}

function escapeFilterExpr(expr) {
  return expr.replace(/,/g, "\\,");
}

/**
 * Mix every audio-producing layer into a WAV at composition duration.
 * Returns true when a file was written.
 */
export function buildAudio(project, comp, outFile, { normalize = false, onLog } = {}) {
  const tracks = [];
  for (const layer of comp.layers) {
    if (layer.enabled === false) continue;
    if (layer.type === "audio" && layer.audio?.enabled !== false) {
      tracks.push({ layer, src: project.resolve(layer.audio.src), kind: "audio" });
    } else if (layer.type === "video" && layer.media?.hasAudio && layer.audio?.enabled !== false) {
      tracks.push({ layer, src: project.resolve(layer.media.src), kind: "video" });
    }
  }
  if (!tracks.length) return false;

  fs.mkdirSync(path.dirname(outFile), { recursive: true });
  const compDur = Number(comp.duration);
  const args = ["-y", "-hide_banner", "-nostdin", "-v", "error"];
  args.push("-f", "lavfi", "-t", String(compDur), "-i", "anullsrc=r=48000:cl=stereo");

  const chains = [];
  const mixLabels = ["[0:a]"];
  let inputIndex = 1;

  for (const track of tracks) {
    const layer = track.layer;
    if (!fs.existsSync(track.src)) throw new LogicError(`audio file not found: ${track.src} (layer "${layer.name}")`);
    let start = Number(layer.start);
    let inPoint = Number(layer.in || 0);
    let duration = Number(layer.duration);
    let skip = 0;
    if (start < 0) {
      skip = -start;
      if (skip >= duration) continue;
      inPoint += skip * Number(layer.speed || 1);
      duration -= skip;
      start = 0;
    }
    const consumed = duration * Number(layer.speed || 1);
    if (consumed <= 0) continue;

    onLog?.(`mixing audio: ${layer.name}`);
    args.push("-ss", String(round(inPoint, 6)), "-t", String(round(consumed + 0.05, 6)), "-i", track.src);
    const idx = inputIndex++;
    const label = `[a${mixLabels.length - 1}]`;
    const chain = [
      `[${idx}:a]atrim=start=0:duration=${round(consumed, 6)}`,
      "asetpts=PTS-STARTPTS",
      ...atempoChain(layer.speed),
    ];
    const vol = escapeFilterExpr(volumeExpression(layer, compDur, start));
    chain.push(`volume=volume='${vol}':eval=frame`);
    if (start > 0) chain.push(`adelay=${Math.round(start * 1000)}:all=1`);
    chain.push("apad", `atrim=start=0:duration=${round(compDur, 6)}`);
    chain.push("aformat=sample_fmts=fltp:channel_layouts=stereo:sample_rates=48000");
    chains.push(chain.join(",") + label);
    mixLabels.push(label);
  }

  if (mixLabels.length === 1) return false;

  const mix = `${mixLabels.join("")}amix=inputs=${mixLabels.length}:normalize=0:dropout_transition=0`;
  chains.push(`${mix}[mixed]`);
  chains.push(`[mixed]${normalize ? "loudnorm=I=-14:TP=-1.5:LRA=11" : "alimiter=limit=0.95"},atrim=start=0:duration=${round(compDur, 6)}[aout]`);

  args.push("-filter_complex", chains.join(";"));
  args.push("-map", "[aout]", "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2", outFile);
  runFfmpegSync(args);
  return true;
}
