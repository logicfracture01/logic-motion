#!/usr/bin/env node
/**
 * Build and render the logic-motion demo.
 *
 *   node examples/make-demo.js            full 960x540 render
 *   node examples/make-demo.js --fast     640x360, quicker
 *   node examples/make-demo.js --still-only
 *   node examples/make-demo.js --no-audio
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import {
  addEffect,
  addLayer,
  addMask,
  createProject,
  makeComp,
  makeLayer,
  setExpression,
  setKeyframe,
} from "../src/project.js";
import { renderStill, renderVideo } from "../src/render.js";
import { FFMPEG, missingTools } from "../src/ffmpeg.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const args = new Set(process.argv.slice(2));
const fast = args.has("--fast");
const stillOnly = args.has("--still-only");
const noAudio = args.has("--no-audio");
const width = fast ? 640 : 960;
const height = fast ? 360 : 540;
const fps = fast ? 24 : 30;
const duration = 8;
const font = process.env.LOGIC_MOTION_FONT || "Droid Sans";
const dir = path.join(here, "demo");

if (fs.existsSync(path.join(dir, "project.json"))) fs.rmSync(dir, { recursive: true, force: true });
const project = createProject(dir, { name: "Signal", width, height, fps, duration });
const comp = project.comps[0];
comp.background = "#07070d";
comp.vignette = { amount: 0.55, start: 0.42 };
comp.grain = { amount: 0.09, seed: 5 };

const cx = width / 2;
const cy = height * 0.55;

/* backdrop */
addLayer(project, comp, makeLayer(project, comp, {
  type: "solid", name: "Backdrop", width, height, color: "#07070d",
}));

for (let i = 0; i < 9; i++) {
  const line = makeLayer(project, comp, {
    type: "shape", shape: "rect", name: `Guide ${i + 1}`,
    width: 1, height: height * 0.72, fill: "#ffffff",
    position: [width * 0.1 + i * (width * 0.8) / 8, height * 0.5],
    opacity: 0.035,
  });
  addLayer(project, comp, line);
}

/* orbit rings */
const halo = makeLayer(project, comp, {
  type: "shape", shape: "ellipse", name: "Halo",
  width: 310, height: 310, fill: "none", stroke: "#26263a", strokeWidth: 1.5,
  position: [cx, cy],
});
addLayer(project, comp, halo);
setKeyframe(halo, "transform.scale", 0, [0.6, 0.6], "expoOut");
setKeyframe(halo, "transform.scale", 1.4, [1, 1], "easeOut");

const dashed = makeLayer(project, comp, {
  type: "shape", shape: "ellipse", name: "Dashed ring",
  width: 250, height: 250, fill: "none", stroke: "#ff3366", strokeWidth: 2,
  dash: "2 14", linecap: "round", position: [cx, cy],
});
addLayer(project, comp, dashed);
setExpression(dashed, "transform.rotation", "-t * 21");
setKeyframe(dashed, "transform.opacity", 0, 0);
setKeyframe(dashed, "transform.opacity", 1, 0.85, "easeOut");

/* orbiting lights */
for (let i = 0; i < 3; i++) {
  const phase = (i / 3) * Math.PI * 2;
  const dot = makeLayer(project, comp, {
    type: "shape", shape: "ellipse", name: `Orbit ${i + 1}`,
    width: 9, height: 9, fill: i === 0 ? "#ffcc00" : "#66ccff", position: [cx, cy],
  });
  addLayer(project, comp, dot);
  setExpression(dot, "transform.position", `[${cx} + cos(t * 0.9 + ${phase}) * 158, ${cy} + sin(t * 0.9 + ${phase}) * 158]`);
  setExpression(dot, "transform.opacity", "clamp((t - 0.8) / 0.6, 0, 1)");
}

/* core */
const core = makeLayer(project, comp, {
  type: "shape", shape: "rect", name: "Core",
  width: 96, height: 96, radius: 18, position: [cx, cy],
  fill: {
    type: "linear", angle: 45,
    stops: [{ at: 0, color: "#ff3366" }, { at: 0.55, color: "#ff8a3d" }, { at: 1, color: "#ffcc00" }],
  },
});
addLayer(project, comp, core);
setExpression(core, "transform.rotation", "45 + t * 18");
setKeyframe(core, "transform.scale", 0.6, [0.4, 0.4], "backOut");
setKeyframe(core, "transform.scale", 1.5, [1, 1], "easeOut");
addEffect(core, "glow", { radius: 18, color: "#ff5a66", opacity: 0.65 });

/* title with an animated mask reveal */
const title = makeLayer(project, comp, {
  type: "text", name: "Title", text: "LOGIC MOTION",
  font, size: fast ? 54 : 68, weight: "bold", color: "#ffffff",
  letterSpacing: 7, align: "center", baseline: "middle",
  position: [cx, height * 0.2],
});
addLayer(project, comp, title);
addMask(title, { kind: "rect", mode: "add", width: 10, height: fast ? 90 : 120, feather: 14 });
setKeyframe(title, "masks[0].width", 0.2, 10, "expoOut");
setKeyframe(title, "masks[0].width", 1.5, width * 0.92, "easeOut");

const subtitle = makeLayer(project, comp, {
  type: "text", name: "Subtitle", text: "MOTION GRAPHICS FOR MACHINES THAT THINK",
  font, size: fast ? 13 : 16, color: "#8b8ba7", letterSpacing: 4,
  align: "center", baseline: "middle", position: [cx, height * 0.285],
});
addLayer(project, comp, subtitle);
setExpression(subtitle, "transform.opacity", "clamp((t - 1.1) / 0.9, 0, 1)");

/* kinetic bars along the baseline */
for (let i = 0; i < 14; i++) {
  const h = 18 + Math.round((Math.sin(i * 1.7) * 0.5 + 0.5) * 46);
  const x = width * 0.1 + i * (width * 0.8) / 13;
  const y = height * 0.96;
  const bar = makeLayer(project, comp, {
    type: "shape", shape: "rect", name: `Bar ${i + 1}`,
    width: fast ? 6 : 8, height: h, radius: 3,
    fill: i % 4 === 0 ? "#ff3366" : "#2a2a44",
    anchor: [0, h / 2], position: [x, y],
  });
  addLayer(project, comp, bar);
  const at = 0.35 + i * 0.055;
  setKeyframe(bar, "transform.scale", at, [1, 0.06], "expoOut");
  setKeyframe(bar, "transform.scale", at + 0.55, [1, 1], "easeOut");
}

/* precomposed badge */
const badgeComp = makeComp(project.data, {
  id: "badge", name: "Badge", width: 420, height: 84, fps, duration,
});
badgeComp.background = "none";
project.data.comps.push(badgeComp);
addLayer(project, badgeComp, makeLayer(project, badgeComp, {
  type: "shape", shape: "rect", name: "Pill", width: 420, height: 84, radius: 42,
  fill: "#ffffff", position: [210, 42], opacity: 0.92,
}));
addLayer(project, badgeComp, makeLayer(project, badgeComp, {
  type: "text", name: "Badge text", text: "CLI  ·  MCP  ·  AGENTS",
  font, size: 22, weight: "bold", color: "#07070d", letterSpacing: 5,
  align: "center", baseline: "middle", position: [210, 42],
}));
const badge = makeLayer(project, comp, {
  type: "precomp", name: "Badge", precomp: "badge",
  position: [cx, height * 0.9], duration,
});
addLayer(project, comp, badge);
setKeyframe(badge, "transform.scale", 1.6, [0.85, 0.85], "backOut");
setKeyframe(badge, "transform.scale", 2.4, [1, 1], "easeOut");
setExpression(badge, "transform.opacity", "clamp((t - 1.6) / 0.7, 0, 1)");

/* soundtrack generated with ffmpeg — no external assets needed */
const toolsMissing = missingTools();
let audioNote = "none";
if (!noAudio && !toolsMissing.length) {
  const wav = path.join(dir, "soundtrack.wav");
  const tone =
    "aevalsrc=0.10*sin(2*PI*110*t)+0.065*sin(2*PI*164.81*t)+0.035*sin(2*PI*220*t)*(0.55+0.45*sin(2*PI*0.125*t))" +
    `:d=${duration}:s=48000`;
  const made = spawnSync(FFMPEG, [
    "-y", "-hide_banner", "-v", "error",
    "-f", "lavfi", "-i", tone,
    "-af", "lowpass=f=1200,afade=t=in:st=0:d=1.2,afade=t=out:st=6.8:d=1.2",
    "-c:a", "pcm_s16le", wav,
  ], { encoding: "utf8" });
  if (made.status === 0) {
    addLayer(project, comp, makeLayer(project, comp, {
      type: "audio", name: "Soundtrack", src: wav, duration, volume: 0.75, fadeIn: 0.4, fadeOut: 1.2,
    }));
    audioNote = "generated pad";
  }
}

project.save();
console.log(`built ${path.relative(process.cwd(), project.file)} · ${comp.layers.length} layers · audio: ${audioNote}`);
if (toolsMissing.length) {
  console.log(`missing ${toolsMissing.join(", ")}; install ffmpeg + librsvg to render`);
  process.exit(0);
}

const progress = (p) => {
  if (p.frame % 12 === 0 || p.frame === p.total) process.stderr.write(`\r  frame ${String(p.frame).padStart(4)} / ${p.total}`);
};

const stillA = await renderStill(project, comp, { at: 1.2, out: path.join(dir, "frame-1.2s.png") });
const stillB = await renderStill(project, comp, { at: 4.2, out: path.join(dir, "frame-4.2s.png") });
console.log(`\nstill ${path.basename(stillA.out)} and ${path.basename(stillB.out)}`);

if (!stillOnly) {
  const out = path.join(dir, "demo.mp4");
  const result = await renderVideo(project, comp, {
    out,
    crf: fast ? 28 : 22,
    preset: "veryfast",
    jobs: fast ? 2 : 3,
    onProgress: progress,
  });
  console.log(`\nvideo ${path.relative(process.cwd(), result.out)} · ${result.width}x${result.height} · ${result.frames} frames · ${(result.size / 1024 / 1024).toFixed(2)} MB`);
} else {
  console.log("still-only: skipped video");
}
