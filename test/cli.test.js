import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { missingTools } from "../src/ffmpeg.js";
import { cleanup, tmpDir } from "./helpers.js";

const BIN = fileURLToPath(new URL("../bin/logic-motion.js", import.meta.url));
const missing = missingTools();

function run(args, cwd) {
  const res = spawnSync(process.execPath, [BIN, ...args], { cwd, encoding: "utf8", timeout: 120000 });
  return res;
}

test("init, inspect and edit a project through the CLI", () => {
  const dir = tmpDir();
  try {
    let res = run(["init", "--name", "CLI Film", "--size", "320x180", "--fps", "12", "--duration", "1"], dir);
    assert.equal(res.status, 0, res.stderr);
    assert.ok(fs.existsSync(path.join(dir, "project.json")));

    res = run(["info", "--json"], dir);
    assert.equal(res.status, 0, res.stderr);
    const info = JSON.parse(res.stdout);
    assert.equal(info.name, "CLI Film");
    assert.equal(info.comps[0].width, 320);
    assert.equal(info.comps[0].height, 180);

    res = run(["layer", "add", "shape", "--name", "Card", "--kind", "rect", "--width", "80", "--height", "40", "--fill", "#ff3366", "--position", "160,90"], dir);
    assert.equal(res.status, 0, res.stderr);
    assert.match(res.stdout, /Card/);
    const layerId = fs.readFileSync(path.join(dir, "project.json"), "utf8").match(/"id": "(l_[a-z0-9]+)"/)[1];

    const ops = path.join(dir, "ops.json");
    fs.writeFileSync(ops, JSON.stringify({
      ops: [
        { op: "keyframe.set", layer: layerId, property: "transform.rotation", time: 0, value: -10, ease: "easeOut" },
        { op: "keyframe.set", layer: layerId, property: "transform.rotation", time: 1, value: 10 },
        { op: "expression.set", layer: layerId, property: "transform.opacity", expression: "clamp(t/0.5, 0, 1)" },
        { op: "effect.add", layer: layerId, type: "glow", params: { radius: 6, color: "#ffcc00" } },
        { op: "mask.add", layer: layerId, kind: "ellipse", width: 70, height: 70, feather: 2 },
      ],
    }));
    res = run(["batch", ops], dir);
    assert.equal(res.status, 0, res.stderr);

    res = run(["layer", "get", layerId, "--json"], dir);
    assert.equal(res.status, 0, res.stderr);
    const layer = JSON.parse(res.stdout);
    assert.equal(layer.keyframes["transform.rotation"].length, 2);
    assert.equal(layer.expressions["transform.opacity"], "clamp(t/0.5, 0, 1)");
    assert.equal(layer.effects[0].type, "glow");
    assert.equal(layer.masks.length, 1);

    res = run(["layer", "add", "camera", "Cam", "--zoom", "900", "--focus", "850", "--aperture", "12"], dir);
    assert.equal(res.status, 0, res.stderr);
    res = run(["layer", "add", "particles", "Sparks", "--count", "8", "--life", "1", "--particle-color", "#ffcc00"], dir);
    assert.equal(res.status, 0, res.stderr);
    res = run(["layer", "add", "shape", "Ring", "--kind", "ellipse", "--width", "50", "--height", "50",
      "--stroke", "#fff", "--stroke-width", "2", "--trim", "0,60", "--repeat", "3"], dir);
    assert.equal(res.status, 0, res.stderr);
    const saved = JSON.parse(fs.readFileSync(path.join(dir, "project.json"), "utf8"));
    const ring = saved.comps[0].layers.find((l) => l.name === "Ring");
    assert.equal(ring.shape.trim.end, 60);
    assert.equal(ring.shape.repeat.count, 3);

    res = run(["marker", "add", "0.5", "--name", "Beat"], dir);
    assert.equal(res.status, 0, res.stderr);
    res = run(["marker", "ls", "--json"], dir);
    assert.equal(res.status, 0, res.stderr);
    assert.equal(JSON.parse(res.stdout).markers[0].name, "Beat");

    res = run(["layer", "set", layerId, "transform.z", "40"], dir);
    assert.equal(res.status, 0, res.stderr);
    res = run(["validate"], dir);
    assert.equal(res.status, 0, res.stderr);
    assert.match(res.stdout, /valid/);

  } finally {
    cleanup(dir);
  }
});

test("CLI renders a still and a batch of operations", { skip: missing.length ? "missing render tools" : false }, () => {
  const dir = tmpDir();
  try {
    assert.equal(run(["init", "--size", "160x90", "--fps", "12", "--duration", "0.5"], dir).status, 0);
    const batch = {
      ops: [
        { op: "layer.add", type: "solid", name: "BG", color: "#101020", width: 160, height: 90 },
        { op: "layer.add", type: "shape", name: "Dot", shape: "ellipse", width: 40, height: 40, fill: "#00ccff", position: [80, 45] },
        { op: "keyframe.set", layer: "Dot", property: "transform.scale", time: 0, value: [0.2, 0.2], ease: "expoOut" },
        { op: "keyframe.set", layer: "Dot", property: "transform.scale", time: 0.5, value: [1, 1] },
      ],
    };
    const file = path.join(dir, "ops.json");
    fs.writeFileSync(file, JSON.stringify(batch));
    const batchRes = run(["batch", file], dir);
    assert.equal(batchRes.status, 0, batchRes.stderr);

    const still = run(["still", "--at", "0.25", "-o", "frame.png"], dir);
    assert.equal(still.status, 0, still.stderr);
    const buf = fs.readFileSync(path.join(dir, "frame.png"));
    assert.equal(buf.toString("hex", 0, 8), "89504e470d0a1a0a");
    assert.equal(buf.readUInt32BE(16), 160);
    assert.equal(buf.readUInt32BE(20), 90);
  } finally {
    cleanup(dir);
  }
});

test("CLI reports clear errors and exits non-zero", () => {
  const dir = tmpDir();
  try {
    const res = run(["info"], dir);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr, /no project/);

    assert.equal(run(["init"], dir).status, 0);
    const bad = run(["layer", "add", "image"], dir);
    assert.notEqual(bad.status, 0);
    assert.match(bad.stderr, /needs a source file/);

    const unknown = run(["frobnicate"], dir);
    assert.notEqual(unknown.status, 0);
    assert.match(unknown.stderr, /unknown command/);

    const empty = tmpDir();
    try {
      const badJson = run(["info", "--json"], empty);
      assert.notEqual(badJson.status, 0);
      const parsed = JSON.parse(badJson.stdout);
      assert.equal(parsed.ok, false);
      assert.match(parsed.error, /no project/);
    } finally {
      cleanup(empty);
    }
  } finally {
    cleanup(dir);
  }
});
