import assert from "node:assert/strict";
import test from "node:test";
import {
  checkExpression,
  normalizeKeyframes,
  sampleKeyframes,
  sampleProperty,
} from "../src/anim.js";
import { LogicError } from "../src/util.js";
import { makeLayer } from "../src/project.js";
import { cleanup, smallProject } from "./helpers.js";

test("keyframes normalise, sort and sample", () => {
  const list = normalizeKeyframes([
    { t: 2, v: 100 },
    { t: 0, v: 0, ease: "easeInOut" },
  ]);
  assert.deepEqual(list.map((k) => k.t), [0, 2]);
  assert.equal(sampleKeyframes(list, -1), 0);
  assert.equal(sampleKeyframes(list, 0), 0);
  assert.equal(sampleKeyframes(list, 1), 50);
  assert.equal(sampleKeyframes(list, 3), 100);
  assert.deepEqual(sampleKeyframes(normalizeKeyframes([{ t: 0, v: [0, 0] }, { t: 1, v: [10, 20] }]), 0.5), [5, 10]);
  assert.throws(() => normalizeKeyframes([{ t: 0, v: 0 }, { t: 0, v: 1 }]), /duplicate/);
  assert.throws(() => normalizeKeyframes([{ t: 0, v: "x" }]), LogicError);
});

test("hold easing keeps the previous value", () => {
  const list = normalizeKeyframes([{ t: 0, v: 0, ease: "hold" }, { t: 1, v: 100 }]);
  assert.equal(sampleKeyframes(list, 0.2), 0);
  assert.equal(sampleKeyframes(list, 0.9), 0);
  assert.equal(sampleKeyframes(list, 1), 100);
});

test("expressions use time, value and helpers", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, { type: "shape", shape: "rect", width: 100, height: 50, fill: "#fff" });
    layer.keyframes["transform.position"] = normalizeKeyframes([
      { t: 0, v: [0, 0] },
      { t: 1, v: [100, 50] },
    ]);
    const env = { comp, fps: 24 };
    layer.expressions["transform.opacity"] = "clamp(t / 2, 0, 1)";
    assert.equal(sampleProperty(layer, "transform.opacity", 0.5, env), 0.25);
    assert.equal(sampleProperty(layer, "transform.opacity", 4, env), 1);

    layer.expressions["transform.rotation"] = "t * 90";
    assert.equal(sampleProperty(layer, "transform.rotation", 2, env), 180);

    layer.expressions["transform.rotation"] = "value + 10";
    assert.equal(sampleProperty(layer, "transform.rotation", 2, env), 10);

    layer.expressions["transform.scale"] = "valueAt('transform.position')[1] / 50 + 1";
    assert.equal(sampleProperty(layer, "transform.scale", 1, env), 2);

    layer.expressions["transform.anchor"] = "wiggle(2, 5, 7)";
    const a = sampleProperty(layer, "transform.anchor", 0.4, env);
    const b = sampleProperty(layer, "transform.anchor", 0.4, env);
    assert.deepEqual(a, b);
    assert.ok(Number.isFinite(a));

    layer.expressions["transform.anchor"] = "loop(t, 2)";
    assert.equal(sampleProperty(layer, "transform.anchor", 3, env), 1);
    layer.expressions["transform.anchor"] = "pingpong(t, 2)";
    assert.equal(sampleProperty(layer, "transform.anchor", 3, env), 0.5);
  } finally {
    cleanup(dir);
  }
});

test("bad expressions fail with readable errors", () => {
  assert.throws(() => checkExpression("1 +"), /syntax error/);
  assert.throws(() => checkExpression(""), LogicError);

  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, { type: "solid", width: 10, height: 10 });
    layer.expressions["transform.opacity"] = "missingFunction(t)";
    assert.throws(() => sampleProperty(layer, "transform.opacity", 0, { comp }), /missingFunction/);
  } finally {
    cleanup(dir);
  }
});
