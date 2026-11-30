import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { LogicError, hasBinary, round } from "./util.js";

export const FFMPEG = process.env.LOGIC_MOTION_FFMPEG || "ffmpeg";
export const FFPROBE = process.env.LOGIC_MOTION_FFPROBE || "ffprobe";
export const RSVG = process.env.LOGIC_MOTION_RSVG || "rsvg-convert";

export function missingTools() {
  const missing = [];
  if (!hasBinary(FFMPEG)) missing.push(FFMPEG);
  if (!hasBinary(FFPROBE)) missing.push(FFPROBE);
  if (!hasBinary(RSVG)) missing.push(RSVG);
  return missing;
}

export function assertTools() {
  const missing = missingTools();
  if (missing.length) {
    throw new LogicError(
      `missing required tools: ${missing.join(", ")}\n` +
        `  Termux:  pkg install ffmpeg librsvg\n` +
        `  Or set:  LOGIC_MOTION_FFMPEG, LOGIC_MOTION_FFPROBE, LOGIC_MOTION_RSVG`,
    );
  }
}

const CACHE = new Map();

/** Probe a media file; results are cached by path+size+mtime. */
export function probe(file) {
  if (!fs.existsSync(file)) throw new LogicError(`file not found: ${file}`);
  const abs = fs.realpathSync(file);
  const st = fs.statSync(abs);
  const key = `${abs}:${st.size}:${st.mtimeMs}`;
  if (CACHE.has(key)) return CACHE.get(key);

  const res = spawnSync(
    FFPROBE,
    ["-v", "error", "-print_format", "json", "-show_format", "-show_streams", abs],
    { encoding: "utf8", maxBuffer: 32 * 1024 * 1024 },
  );
  if (res.error) {
    throw new LogicError(`could not run ffprobe: ${res.error.message}. Install ffmpeg (pkg install ffmpeg).`);
  }
  if (res.status !== 0) {
    throw new LogicError(
      `could not read ${path.basename(file)}: ${(res.stderr || "").trim().split("\n")[0] || "unknown error"}`,
    );
  }
  let raw;
  try {
    raw = JSON.parse(res.stdout);
  } catch {
    throw new LogicError(`could not parse ffprobe output for ${path.basename(file)}`);
  }

  const streams = raw.streams || [];
  const video = streams.find((s) => s.codec_type === "video" && s.disposition?.attached_pic !== 1);
  const audio = streams.find((s) => s.codec_type === "audio");
  const fmt = raw.format || {};
  const duration = Number(fmt.duration) || Number(video?.duration) || Number(audio?.duration) || 0;

  let fps = 0;
  if (video) {
    const rate = video.avg_frame_rate || video.r_frame_rate;
    if (rate && rate !== "0/0") {
      const [a, b] = String(rate).split("/").map(Number);
      fps = b ? a / b : Number(rate) || 0;
    }
  }

  const info = {
    path: abs,
    size: st.size,
    duration: round(duration, 3),
    bitrate: Number(fmt.bit_rate) || 0,
    format: fmt.format_name || "",
    hasVideo: !!video,
    hasAudio: !!audio,
    width: video ? Number(video.width) || 0 : 0,
    height: video ? Number(video.height) || 0 : 0,
    fps: round(fps, 3),
    videoCodec: video?.codec_name || null,
    audioCodec: audio?.codec_name || null,
    sampleRate: audio ? Number(audio.sample_rate) || 0 : 0,
    channels: audio ? Number(audio.channels) || 0 : 0,
    rotation: Number(video?.tags?.rotate) || 0,
    isImage: !!video && !Number(fmt.duration) && video.codec_name !== undefined && /image/.test(fmt.format_name || ""),
  };
  info.isImage = info.isImage || (!!video && !audio && !Number(fmt.duration));
  CACHE.set(key, info);
  return info;
}

export function clearProbeCache() {
  CACHE.clear();
}

/** Run ffmpeg and collect stderr; rejects with a readable tail on failure. */
export function runFfmpeg(args, { cwd, onLine } = {}) {
  return new Promise((resolve, reject) => {
    const p = spawn(FFMPEG, args, { cwd, stdio: ["ignore", "ignore", "pipe"], env: { ...process.env } });
    let tail = [];
    let buf = "";
    p.stderr.on("data", (d) => {
      buf += d.toString();
      const lines = buf.split(/\r?\n|\r/);
      buf = lines.pop() || "";
      for (const line of lines) {
        if (!line.trim()) continue;
        tail.push(line);
        if (tail.length > 60) tail = tail.slice(-60);
        onLine?.(line);
      }
    });
    p.on("error", (e) => reject(new LogicError(`failed to start ffmpeg: ${e.message}`)));
    p.on("close", (code) => {
      if (code === 0) return resolve({ code });
      reject(new LogicError(`ffmpeg failed (exit ${code})\n${tail.slice(-8).join("\n")}`, 2));
    });
  });
}

export function runFfmpegSync(args, { cwd } = {}) {
  const res = spawnSync(FFMPEG, args, { cwd, encoding: "utf8", maxBuffer: 32 * 1024 * 1024 });
  if (res.error) throw new LogicError(`failed to start ffmpeg: ${res.error.message}`);
  if (res.status !== 0) {
    throw new LogicError(`ffmpeg failed (exit ${res.status})\n${(res.stderr || "").trim().split("\n").slice(-8).join("\n")}`, 2);
  }
  return res;
}

/**
 * Extract a video layer's span to a PNG sequence at comp frame rate, with
 * speed baked in. Frames are numbered from 0.
 */
export function extractFrames({ src, inPoint, duration, speed, fps, width, height, outDir, onLine }) {
  fs.mkdirSync(outDir, { recursive: true });
  for (const f of fs.readdirSync(outDir)) {
    if (/^f\d{6}\.png$/.test(f)) fs.rmSync(path.join(outDir, f), { force: true });
  }
  const consumed = duration * speed;
  const vf = [
    `setpts=(PTS-STARTPTS)/${Number(speed).toFixed(6)}`,
    `fps=${Number(fps).toFixed(6)}`,
    `scale=${width}:${height}:force_original_aspect_ratio=decrease:flags=lanczos`,
  ].join(",");
  const args = [
    "-y", "-hide_banner", "-nostdin", "-v", "error",
    "-ss", String(inPoint || 0),
    "-t", String(consumed + 0.05),
    "-i", src,
    "-an", "-sn", "-dn",
    "-vf", vf,
    "-start_number", "0",
    path.join(outDir, "f%06d.png"),
  ];
  runFfmpegSync(args);
  const files = fs.readdirSync(outDir).filter((f) => /^f\d{6}\.png$/.test(f)).sort();
  if (!files.length) throw new LogicError(`no video frames could be read from ${path.basename(src)}`);
  return files.length;
}

/** Render one still from a PNG buffer. */
export function encodeStill(pngBuffer, outFile, { crf = 4, jpeg = false } = {}) {
  fs.mkdirSync(path.dirname(outFile), { recursive: true });
  const args = ["-y", "-hide_banner", "-v", "error", "-f", "image2pipe", "-i", "-"];
  if (jpeg || /\.jpe?g$/i.test(outFile)) args.push("-q:v", String(crf));
  args.push("-frames:v", "1", outFile);
  const res = spawnSync(FFMPEG, args, { input: pngBuffer, maxBuffer: 32 * 1024 * 1024 });
  if (res.status !== 0) throw new LogicError(`could not write ${outFile}: ${(res.stderr || "").toString().trim()}`);
  return outFile;
}

export function ffmpegVersion() {
  const res = spawnSync(FFMPEG, ["-version"], { encoding: "utf8" });
  return (res.stdout || "").split("\n")[0] || "unknown";
}
