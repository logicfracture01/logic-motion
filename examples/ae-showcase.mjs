#!/usr/bin/env node
/**
 * AE-style showcase: 2.5D camera + depth of field, adjustment layer, particles,
 * text animators, text on a path, trim paths, shape repeater, motion blur,
 * posterize time and markers.
 *
 *   node examples/ae-showcase.mjs           # still only
 *   node examples/ae-showcase.mjs --video   # still + MP4
 */
import path from "node:path";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import {
  addLayer,
  addMarker,
  createProject,
  makeLayer,
  setKeyframe,
  setExpression,
} from "../src/project.js";
import { renderStill, renderVideo } from "../src/render.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const dir = path.join(here, "ae-showcase");
if (fs.existsSync(path.join(dir, "project.json"))) fs.rmSync(dir, { recursive: true, force: true });

const project = createProject(dir, { name: "AE showcase", width: 960, height: 540, fps: 30, duration: 6 });
const comp = project.comps[0];
comp.background = { type: "radial", stops: [{ at: 0, color: "#1b2140" }, { at: 1, color: "#080810" }] };
comp.posterizeTime = 30;

addMarker(comp, { time: 1.5, name: "intro" });
addMarker(comp, { time: 3.0, name: "drop", color: "#ffcc00" });
addMarker(comp, { time: 5.2, name: "outro", duration: 0.5 });

// --- 2.5D camera ---------------------------------------------------------
const camera = makeLayer(project, comp, {
  type: "camera",
  name: "Camera",
  camera: { zoom: 1000, focus: 940, aperture: 16 },
  position: [480, 270],
  z: 1000,
});
addLayer(project, comp, camera);
setKeyframe(camera, "camera.zoom", 0, 1120, "easeInOut");
setKeyframe(camera, "camera.zoom", 6, 880);
setKeyframe(camera, "transform.position", 0, [440, 260]);
setKeyframe(camera, "transform.position", 6, [520, 280]);
setExpression(camera, "camera.aperture", "12 + sin(t * 0.9) * 6");

// --- back layer, far from focus -----------------------------------------
const back = makeLayer(project, comp, {
  type: "text",
  name: "Depth",
  text: { value: "DEPTH", font: "Droid Sans", size: 190, weight: "bold", color: "#26305a" },
  transform: { position: [480, 290], z: -260, opacity: 0.9 },
});
addLayer(project, comp, back);
setExpression(back, "transform.position", "[480 + sin(t * 0.5) * 30, 290]");

// --- trim-path ring and repeater chips ----------------------------------
const ring = makeLayer(project, comp, {
  type: "shape",
  name: "Ring",
  shape: {
    kind: "ellipse", width: 330, height: 330, fill: "none",
    stroke: "#66ccff", strokeWidth: 6, linecap: "round",
    trim: { start: 0, end: 0 },
  },
  transform: { position: [480, 270], z: -40 },
});
addLayer(project, comp, ring);
setKeyframe(ring, "shape.trim.end", 0.2, 0, "expoOut");
setKeyframe(ring, "shape.trim.end", 1.4, 100);
setExpression(ring, "transform.rotation", "t * 22");

const chips = makeLayer(project, comp, {
  type: "shape",
  name: "Chips",
  shape: {
    kind: "rect", width: 18, height: 64, fill: "#ff3366", radius: 9,
    repeat: { count: 14, offset: [32, 0], rotation: 8, scale: [0.94, 0.94], opacity: 0.86 },
  },
  transform: { position: [215, 270], z: 40 },
});
addLayer(project, comp, chips);
setExpression(chips, "transform.scale", "[1, 0.6 + 0.4 * (0.5 + 0.5 * sin(t * 3))]");

// --- kinetic text -------------------------------------------------------
const wave = makeLayer(project, comp, {
  type: "text",
  name: "Wave",
  text: {
    value: "MOTION", font: "Droid Sans", size: 116, weight: "bold", color: "#ffffff",
    animators: [{
      basedOn: "characters",
      range: { start: 0, end: 65, ease: "easeOut" },
      properties: { position: [0, -54], rotation: 16, opacity: 0.1, tracking: 5, blur: 2 },
    }],
  },
  transform: { position: [480, 300], z: 100 },
  motionBlur: { shutter: 0.5, samples: 4 },
});
addLayer(project, comp, wave);
setKeyframe(wave, "text.animators[0].range.offset", 0.6, -25);
setKeyframe(wave, "text.animators[0].range.offset", 1.8, 125);

const arc = makeLayer(project, comp, {
  type: "text",
  name: "Arc",
  text: {
    value: "ALONG A PATH  ·  ALONG A PATH", size: 24, color: "#9fe8ff",
    path: "M 110 445 Q 480 330 850 445", pathOffset: 3,
  },
  transform: { position: [480, 270], z: 20 },
});
addLayer(project, comp, arc);
setKeyframe(arc, "text.pathOffset", 0, 18);
setKeyframe(arc, "text.pathOffset", 6, -22);

// --- particles ----------------------------------------------------------
const sparks = makeLayer(project, comp, {
  type: "particles",
  name: "Sparks",
  particles: {
    count: 150, seed: 5, life: 2.2, size: 4.5, sizeVariance: 0.6,
    colors: ["#ffcc00", "#ff5a66", "#66ccff"], velocity: [0, -130],
    spread: 40, gravity: [0, 210], emitter: [0, 40], jitter: 4, shape: "circle",
  },
  transform: { position: [480, 470], z: 150 },
});
addLayer(project, comp, sparks);

// --- adjustment layer ---------------------------------------------------
const grade = makeLayer(project, comp, {
  type: "adjustment",
  name: "Grade",
  effects: [
    { type: "brightness", amount: 1.04 },
    { type: "saturation", amount: 1.12 },
  ],
  transform: { opacity: 0.9, z: 500 },
});
addLayer(project, comp, grade);

project.save();

const still = path.join(dir, "frame-2.0s.png");
await renderStill(project, comp, { at: 2.0, out: still });
console.log(`still: ${still}`);

if (process.argv.includes("--video")) {
  const out = path.join(dir, "showcase.mp4");
  const result = await renderVideo(project, comp, { out, crf: 20, preset: "veryfast" });
  console.log(`video: ${result.out} (${result.frames} frames)`);
}
