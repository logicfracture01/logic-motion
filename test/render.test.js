import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { FFMPEG, missingTools, probe } from "../src/ffmpeg.js";
import { addLayer, makeLayer } from "../src/project.js";
import { buildAudio } from "../src/audio.js";
import { renderStill, renderVideo } from "../src/render.js";
import { cleanup, pngSize, smallProject } from "./helpers.js";

const missing = missingTools();
const skip = missing.length ? `missing tools: ${missing.join(", ")}` : false;

/** Read one RGB pixel out of a rendered still. */
function pixelAt(file, x, y) {
  const r = spawnSync(
    FFMPEG,
    ["-v", "error", "-i", file, "-vf", `crop=1:1:${x}:${y}`, "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
    { maxBuffer: 16 },
  );
  assert.equal(r.status, 0, r.stderr?.toString());
  return [r.stdout[0], r.stdout[1], r.stdout[2]];
}

test("renders stills as PNG and JPEG", { skip }, async () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180 });
  try {
    const bg = makeLayer(project, comp, { type: "solid", width: 320, height: 180, color: "#101020" });
    addLayer(project, comp, bg);
    const shape = makeLayer(project, comp, {
      type: "shape",
      shape: "rect",
      width: 120,
      height: 60,
      radius: 10,
      fill: "#ff3366",
      position: [160, 90],
      rotation: 12,
    });
    addLayer(project, comp, shape);

    const png = await renderStill(project, comp, { at: 0.5, out: path.join(dir, "still.png") });
    assert.equal(png.width, 320);
    assert.equal(png.height, 180);
    const buf = fs.readFileSync(png.out);
    assert.deepEqual(pngSize(buf), { width: 320, height: 180 });

    const half = await renderStill(project, comp, { at: 0.5, scale: 0.5, out: path.join(dir, "half.png") });
    assert.equal(half.width, 160);
    assert.equal(half.height, 90);
    assert.deepEqual(pngSize(fs.readFileSync(half.out)), { width: 160, height: 90 });

    const jpg = await renderStill(project, comp, { at: 0.5, out: path.join(dir, "still.jpg") });
    const jpgBuf = fs.readFileSync(jpg.out);
    assert.equal(jpgBuf[0], 0xff);
    assert.equal(jpgBuf[1], 0xd8);
    assert.ok(jpg.size > 100);
  } finally {
    cleanup(dir);
  }
});

test("renders a video with progress and probes cleanly", { skip }, async () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, fps: 12, duration: 0.5 });
  try {
    const bg = makeLayer(project, comp, { type: "solid", width: 320, height: 180, color: "#081018" });
    addLayer(project, comp, bg);
    const shape = makeLayer(project, comp, {
      type: "shape",
      shape: "star",
      width: 90,
      height: 90,
      fill: "#ffcc00",
      position: [160, 90],
    });
    addLayer(project, comp, shape);

    const progress = [];
    const out = path.join(dir, "clip.mp4");
    const result = await renderVideo(project, comp, {
      out,
      crf: 30,
      preset: "ultrafast",
      jobs: 2,
      onProgress: (p) => progress.push(p.frame),
    });
    assert.equal(result.frames, 6);
    assert.equal(result.width, 320);
    assert.equal(result.height, 180);
    assert.equal(result.fps, 12);
    assert.equal(progress.at(-1), 6);
    const info = probe(out);
    assert.equal(info.hasVideo, true);
    assert.equal(info.videoCodec, "h264");
    assert.ok(Math.abs(info.duration - 0.5) < 0.15, `duration ${info.duration}`);
  } finally {
    cleanup(dir);
  }
});

test("renders image layers", { skip }, async () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180 });
  try {
    const src = path.join(dir, "logo.png");
    const make = spawnSync(FFMPEG, ["-y", "-v", "error", "-f", "lavfi", "-i", "color=c=#22cc88:s=64x64", "-frames:v", "1", src], { encoding: "utf8" });
    assert.equal(make.status, 0, make.stderr);
    const img = makeLayer(project, comp, { type: "image", src, width: 100, height: 100, fit: "cover", position: [160, 90] });
    addLayer(project, comp, img);
    const still = await renderStill(project, comp, { at: 0.2, out: path.join(dir, "image.png") });
    assert.ok(fs.statSync(still.out).size > 100);
    // The center must be the image's green, not the black composition background.
    const [r, g, b] = pixelAt(still.out, 160, 90);
    assert.ok(g > 150 && b > 90 && r < 90, `expected embedded image pixels, got rgb(${r},${g},${b})`);
  } finally {
    cleanup(dir);
  }
});

test("adjustment opacity mixes the grade with the untouched frame", { skip }, async () => {
  const { dir, project, comp } = smallProject({ width: 32, height: 18 });
  try {
    addLayer(project, comp, makeLayer(project, comp, {
      type: "solid", width: 32, height: 18, color: "#ff0000",
    }));
    const grade = makeLayer(project, comp, {
      type: "adjustment", name: "Half grade",
      effects: [{ type: "brightness", amount: 0.5 }],
      opacity: 1,
    });
    addLayer(project, comp, grade);

    const full = await renderStill(project, comp, { at: 0.2, out: path.join(dir, "grade-full.png") });
    const fullRed = pixelAt(full.out, 16, 9)[0];
    grade.transform.opacity = 0.5;
    const half = await renderStill(project, comp, { at: 0.2, out: path.join(dir, "grade-half.png") });
    const [r, g, b] = pixelAt(half.out, 16, 9);
    // Half a grade must land halfway between the graded and untouched red,
    // not fade the whole frame toward black.
    const expected = (fullRed + 255) / 2;
    assert.ok(Math.abs(r - expected) <= 3, `expected ~${expected}, got ${r}`);
    assert.ok(g < 8 && b < 8, `expected red only, got ${g},${b}`);
  } finally {
    cleanup(dir);
  }
});

test("audio layers are mixed into the video", { skip }, async () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, fps: 12, duration: 0.5 });
  try {
    const tone = path.join(dir, "tone.wav");
    const make = spawnSync(FFMPEG, ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-c:a", "pcm_s16le", tone], { encoding: "utf8" });
    assert.equal(make.status, 0, make.stderr);
    addLayer(project, comp, makeLayer(project, comp, { type: "solid", width: 320, height: 180, color: "#000000" }));
    addLayer(project, comp, makeLayer(project, comp, { type: "audio", src: tone, start: 0, duration: 0.5, fadeIn: 0.1, fadeOut: 0.1, volume: 0.7 }));

    const wav = path.join(dir, "mix.wav");
    assert.equal(buildAudio(project, comp, wav), true);
    const mixed = probe(wav);
    assert.equal(mixed.hasAudio, true);
    assert.equal(mixed.sampleRate, 48000);
    assert.equal(mixed.channels, 2);

    const out = path.join(dir, "with-audio.mp4");
    const result = await renderVideo(project, comp, { out, crf: 32, preset: "ultrafast", jobs: 2 });
    assert.equal(result.audio, true);
    const info = probe(out);
    assert.equal(info.hasVideo, true);
    assert.equal(info.hasAudio, true);
    assert.equal(info.audioCodec, "aac");
  } finally {
    cleanup(dir);
  }
});

test("buildAudio reports when there is no audio", { skip }, () => {
  const { dir, project, comp } = smallProject();
  try {
    addLayer(project, comp, makeLayer(project, comp, { type: "solid", width: 10, height: 10 }));
    assert.equal(buildAudio(project, comp, path.join(dir, "none.wav")), false);
  } finally {
    cleanup(dir);
  }
});
