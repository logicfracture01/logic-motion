import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { FFMPEG, RSVG, assertTools, encodeStill, probe, runFfmpegSync } from "./ffmpeg.js";
import { renderFrameSvg } from "./scene.js";
import { prepareAssets, prepareStillAssets } from "./assets.js";
import { buildAudio } from "./audio.js";
import { ensureFontConfig } from "./fonts.js";
import { LogicError, clamp, even, round } from "./util.js";

function defaultJobs(project) {
  const configured = Number(project.data.settings?.jobs || 0);
  if (configured > 0) return configured;
  const cores = typeof os.availableParallelism === "function" ? os.availableParallelism() : os.cpus().length;
  return clamp(cores - 1, 1, 4);
}

let rasterCounter = 0;

function rasterize(svg, fontConfig, tempDir) {
  return new Promise((resolve, reject) => {
    const env = { ...process.env };
    if (fontConfig) env.FONTCONFIG_FILE = fontConfig;
    const file = path.join(tempDir, `r${process.pid}-${rasterCounter++}.png`);
    const p = spawn(RSVG, ["-o", file], { env, stdio: ["pipe", "ignore", "pipe"] });
    let err = "";
    p.stderr.on("data", (d) => {
      err += d.toString();
      if (err.length > 8000) err = err.slice(-8000);
    });
    p.on("error", (e) => {
      try { fs.rmSync(file, { force: true }); } catch {}
      reject(new LogicError(`could not start ${RSVG}: ${e.message}`));
    });
    p.on("close", (code) => {
      let buf = null;
      try {
        buf = fs.readFileSync(file);
      } catch {}
      try { fs.rmSync(file, { force: true }); } catch {}
      if (code !== 0) {
        reject(new LogicError(`${RSVG} failed (exit ${code})\n${err.trim().split("\n").slice(-6).join("\n")}`, 2));
      } else if (!buf || !buf.length || buf[0] !== 0x89 || buf.toString("latin1", 1, 4) !== "PNG") {
        reject(new LogicError(`${RSVG} produced no PNG data\n${err.trim().split("\n").slice(-4).join("\n")}`, 2));
      } else {
        resolve(buf);
      }
    });
    p.stdin.on("error", () => {});
    p.stdin.end(svg);
  });
}

function writeAsync(stream, buf) {
  // The write callback fires once the chunk is flushed; using it avoids
  // stacking a new drain/error listener on the pipe for every frame.
  return new Promise((resolve, reject) => {
    const onError = (e) => reject(e);
    stream.once("error", onError);
    stream.write(buf, (e) => {
      stream.off("error", onError);
      if (e) reject(e);
      else resolve();
    });
  });
}

function encoderArgs({ encoder, crf, preset, bitrate }) {
  const enc = encoder || "libx264";
  if (/^libx26/.test(enc)) {
    return ["-c:v", enc, "-preset", preset || "veryfast", "-crf", String(crf ?? 20)];
  }
  if (/mediacodec/.test(enc)) {
    return ["-c:v", enc, "-b:v", String(bitrate || "8M")];
  }
  return ["-c:v", enc, "-q:v", String(crf ?? 3)];
}

/**
 * Render a composition to a video file.
 * options: out, width, height, fps, crf, preset, encoder, jobs, audio, normalizeAudio,
 *          onProgress({frame,total,percent}), onLog(message)
 */
export async function renderVideo(project, comp, options) {
  assertTools();
  const out = path.resolve(options.out);
  fs.mkdirSync(path.dirname(out), { recursive: true });

  const fps = Number(options.fps || comp.fps);
  const width = even(options.width || comp.width);
  const height = even(options.height || comp.height);
  const total = Math.max(1, Math.ceil(Number(comp.duration) * fps - 1e-9));
  const jobs = clamp(Number(options.jobs || defaultJobs(project)), 1, 8);
  const fontConfig = ensureFontConfig(project);
  const tmpDir = path.join(project.cacheDir(), "tmp", `render-${process.pid}-${Date.now()}`);
  fs.mkdirSync(tmpDir, { recursive: true });

  const log = options.onLog || (() => {});
  let audioFile = null;
  try {
    const assets = prepareAssets(project, comp, fps, { onLog: log });
    if (options.audio !== false) {
      const wav = path.join(tmpDir, "audio.wav");
      if (buildAudio(project, comp, wav, { normalize: !!options.normalizeAudio, onLog: log })) {
        audioFile = wav;
      }
    }

    const videoTarget = audioFile ? path.join(tmpDir, "video.mp4") : out;
    const args = [
      "-y", "-hide_banner", "-nostdin", "-v", "error",
      "-f", "image2pipe", "-framerate", String(fps), "-i", "-",
      "-an",
      ...encoderArgs(options),
      "-pix_fmt", "yuv420p",
      "-movflags", "+faststart",
      videoTarget,
    ];

    const ff = spawn(FFMPEG, args, { stdio: ["pipe", "ignore", "pipe"], env: { ...process.env } });
    let ffErr = "";
    ff.stderr.on("data", (d) => {
      ffErr += d.toString();
      if (ffErr.length > 20000) ffErr = ffErr.slice(-20000);
    });
    const closed = new Promise((resolve, reject) => {
      ff.on("error", (e) => reject(new LogicError(`could not start ffmpeg: ${e.message}`)));
      ff.on("close", (code) => {
        if (code === 0) resolve();
        else reject(new LogicError(`ffmpeg failed (exit ${code})\n${ffErr.trim().split("\n").slice(-8).join("\n")}`, 2));
      });
    });

    let done = 0;
    try {
    for (let startFrame = 0; startFrame < total; startFrame += jobs) {
      const count = Math.min(jobs, total - startFrame);
      const tasks = [];
      for (let k = 0; k < count; k++) {
        const frameIndex = startFrame + k;
        const t = frameIndex / fps;
        let svg;
        try {
          svg = renderFrameSvg(project, comp, t, {
            assets,
            frameIndex,
            fps,
            width,
            height,
          });
        } catch (e) {
          const debug = path.join(project.cacheDir(), "error-frame.svg");
          fs.mkdirSync(path.dirname(debug), { recursive: true });
          try {
            fs.writeFileSync(debug, svg || `<error>${e.message}</error>`);
          } catch {}
          throw new LogicError(`frame ${frameIndex} (t=${round(t, 3)}s) failed: ${e.message}`, 1);
        }
        tasks.push(rasterize(svg, fontConfig, tmpDir));
      }
      const buffers = await Promise.all(tasks);
      for (const buf of buffers) {
        await writeAsync(ff.stdin, buf);
        done++;
        options.onProgress?.({ frame: done, total, percent: (done / total) * 100 });
      }
    }

    ff.stdin.end();
    await closed;
    } catch (e) {
      try { ff.kill("SIGKILL"); } catch {}
      throw e;
    }

    if (audioFile) {
      log("muxing audio");
      runFfmpegSync([
        "-y", "-hide_banner", "-v", "error",
        "-i", videoTarget,
        "-i", audioFile,
        "-map", "0:v:0", "-map", "1:a:0",
        "-c:v", "copy",
        "-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2",
        "-shortest", "-movflags", "+faststart",
        out,
      ]);
    }

    const info = probe(out);
    return {
      out,
      width: info.width || width,
      height: info.height || height,
      fps,
      frames: total,
      duration: info.duration,
      size: fs.statSync(out).size,
      audio: !!audioFile,
    };
  } finally {
    if (!options.keepTemp) fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

/** Render one frame to a PNG (or JPG). */
export async function renderStill(project, comp, options) {
  assertTools();
  const time = Number(options.at ?? options.time ?? 0);
  if (!Number.isFinite(time) || time < 0 || time > Number(comp.duration) + 1e-9) {
    throw new LogicError(`time must be between 0 and ${comp.duration}s`);
  }
  const scale = Number(options.scale ?? 1);
  const width = even(options.width || comp.width * scale);
  const height = even(options.height || comp.height * scale);
  const out = path.resolve(options.out || path.join(project.cacheDir(), "stills", `${comp.id}-${round(time, 3)}s.png`));
  fs.mkdirSync(path.dirname(out), { recursive: true });

  const assets = prepareStillAssets(project, comp, comp.fps, time, { onLog: options.onLog });
  const svg = renderFrameSvg(project, comp, time, {
    assets,
    frameIndex: Math.round(time * comp.fps),
    fps: comp.fps,
    width,
    height,
  });
  const rasterTmp = path.join(project.cacheDir(), "tmp", `still-${process.pid}-${Date.now()}`);
  fs.mkdirSync(rasterTmp, { recursive: true });
  let png;
  try {
    png = await rasterize(svg, ensureFontConfig(project), rasterTmp);
  } finally {
    fs.rmSync(rasterTmp, { recursive: true, force: true });
  }

  if (/\.jpe?g$/i.test(out)) {
    encodeStill(png, out, { jpeg: true });
  } else {
    fs.writeFileSync(out, png);
  }
  return { out, width, height, time, size: fs.statSync(out).size };
}

export function frameCount(comp, fps = comp.fps) {
  return Math.max(1, Math.ceil(Number(comp.duration) * Number(fps) - 1e-9));
}
