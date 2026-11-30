#!/usr/bin/env node
/**
 * Use logic-motion as a library: build a composition in code, then render it.
 *
 *   node examples/programmatic.mjs
 */
import path from "node:path";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import {
  addEffect,
  addLayer,
  addMask,
  createProject,
  makeLayer,
  setExpression,
  setKeyframe,
} from "../src/project.js";
import { renderStill, renderVideo } from "../src/render.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const dir = path.join(here, "api-demo");
if (fs.existsSync(path.join(dir, "project.json"))) fs.rmSync(dir, { recursive: true, force: true });

const project = createProject(dir, { name: "API Demo", width: 480, height: 270, fps: 24, duration: 2 });
const comp = project.comps[0];
comp.background = { type: "linear", angle: 110, stops: [{ at: 0, color: "#0d0d18" }, { at: 1, color: "#1b1030" }] };

const ring = makeLayer(project, comp, {
  type: "shape",
  shape: "ellipse",
  name: "Ring",
  width: 150,
  height: 150,
  fill: "none",
  stroke: "#66ccff",
  strokeWidth: 3,
  position: [240, 135],
});
addLayer(project, comp, ring);
setExpression(ring, "transform.rotation", "t * 120");
setKeyframe(ring, "transform.scale", 0, [0.2, 0.2], "expoOut");
setKeyframe(ring, "transform.scale", 0.9, [1, 1], "easeOut");

const dot = makeLayer(project, comp, {
  type: "shape",
  shape: "rect",
  name: "Dot",
  width: 48,
  height: 48,
  radius: 14,
  fill: "#ff3366",
  position: [240, 135],
});
addLayer(project, comp, dot);
setExpression(dot, "transform.rotation", "45 + t * 60");
addEffect(dot, "glow", { radius: 10, color: "#ff3366", opacity: 0.8 });

const title = makeLayer(project, comp, {
  type: "text",
  name: "Title",
  text: "HELLO, AGENT",
  font: process.env.LOGIC_MOTION_FONT || "Droid Sans",
  size: 34,
  weight: "bold",
  color: "#ffffff",
  letterSpacing: 3,
  position: [240, 215],
});
addLayer(project, comp, title);
addMask(title, { kind: "rect", width: 10, height: 60, feather: 6 });
setKeyframe(title, "masks[0].width", 0.2, 10, "expoOut");
setKeyframe(title, "masks[0].width", 1.1, 320, "easeOut");
setExpression(title, "transform.opacity", "clamp((t - 0.3) / 0.4, 0, 1)");

project.save();

const still = await renderStill(project, comp, { at: 1.2, out: path.join(dir, "still.png") });
const video = await renderVideo(project, comp, {
  out: path.join(dir, "api-demo.mp4"),
  crf: 26,
  preset: "veryfast",
  jobs: 2,
  onProgress: (p) => process.stderr.write(`\r  ${p.frame}/${p.total} frames`),
});

console.log(`\nstill  ${path.relative(process.cwd(), still.out)}`);
console.log(`video  ${path.relative(process.cwd(), video.out)} · ${video.frames} frames · ${(video.size / 1024).toFixed(0)} KB`);
