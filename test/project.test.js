import assert from "node:assert/strict";
import test from "node:test";
import { sampleProperty } from "../src/anim.js";
import { LogicError } from "../src/util.js";
import {
  addEffect,
  addLayer,
  addMask,
  createProject,
  duplicateLayer,
  findProjectFile,
  makeComp,
  makeLayer,
  moveLayer,
  removeEffect,
  removeExpression,
  removeKeyframe,
  removeLayer,
  removeMask,
  resolveComp,
  resolveLayer,
  setExpression,
  setKeyframe,
  setLayerProperty,
  validateProject,
} from "../src/project.js";
import { cleanup, smallProject, tmpDir } from "./helpers.js";

test("creates, saves and reopens a project", () => {
  const { dir, project, comp } = smallProject({ width: 640, height: 360, fps: 30, duration: 2 });
  try {
    assert.equal(comp.width, 640);
    assert.equal(comp.height, 360);
    assert.equal(comp.fps, 30);
    assert.equal(comp.duration, 2);
    assert.ok(findProjectFile(dir));
    const reopened = JSON.parse(JSON.stringify(project.data));
    assert.equal(validateProject(reopened), true);
    assert.equal(resolveComp(project.data, "main"), comp);
    assert.throws(() => createProject(dir, {}), LogicError);
  } finally {
    cleanup(dir);
  }
});

test("layers default to the remaining composition time", () => {
  const { dir, project, comp } = smallProject({ duration: 3 });
  try {
    const a = makeLayer(project, comp, { type: "shape", shape: "rect", width: 10, height: 10, start: 1 });
    addLayer(project, comp, a);
    assert.equal(a.duration, 2);
    assert.equal(a.name, "Rectangle");
    const b = makeLayer(project, comp, { type: "text", text: "Hi", size: 20, position: "10,20", font: "Arvo" });
    addLayer(project, comp, b);
    assert.equal(b.text.value, "Hi");
    assert.deepEqual(b.transform.position, [10, 20]);
    assert.equal(b.duration, 3);
    assert.equal(resolveLayer(comp, "Hi"), b);
    assert.equal(resolveLayer(comp, 2), b);
    assert.equal(resolveLayer(comp, b.id), b);
  } finally {
    cleanup(dir);
  }
});

test("solid layers accept the nested solid form", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, {
      type: "solid", solid: { width: 120, height: 80, color: "#123456", radius: 6 },
    });
    assert.deepEqual(layer.solid, { width: 120, height: 80, color: "#123456", radius: 6 });
  } finally {
    cleanup(dir);
  }
});

test("layer order, duplication, moves and removal", () => {
  const { dir, project, comp } = smallProject();
  try {
    const a = makeLayer(project, comp, { type: "solid", name: "a", color: "#111111" });
    const b = makeLayer(project, comp, { type: "solid", name: "b", color: "#222222" });
    addLayer(project, comp, a);
    addLayer(project, comp, b);
    assert.deepEqual(comp.layers.map((l) => l.name), ["a", "b"]);
    moveLayer(comp, 0, 1);
    assert.deepEqual(comp.layers.map((l) => l.name), ["b", "a"]);
    const copy = duplicateLayer(comp, a);
    assert.notEqual(copy.id, a.id);
    assert.equal(copy.name, "a copy");
    removeLayer(comp, copy);
    assert.equal(comp.layers.length, 2);
  } finally {
    cleanup(dir);
  }
});

test("properties, keyframes and expressions", () => {
  const { dir, project, comp } = smallProject({ duration: 2 });
  try {
    const layer = makeLayer(project, comp, { type: "shape", shape: "rect", width: 100, height: 50, fill: "#ff0000" });
    addLayer(project, comp, layer);
    setKeyframe(layer, "rotation", 0, -8, "easeOut");
    setKeyframe(layer, "rotation", 2, 12);
    assert.equal(layer.keyframes["transform.rotation"].length, 2);
    assert.equal(sampleProperty(layer, "transform.rotation", 0), -8);
    assert.equal(sampleProperty(layer, "transform.rotation", 2), 12);
    setKeyframe(layer, "transform.position", 0, "10,20");
    assert.deepEqual(sampleProperty(layer, "transform.position", 0), [10, 20]);
    assert.equal(removeKeyframe(layer, "rotation", 0), 1);
    assert.equal(layer.keyframes["transform.rotation"].length, 1);
    removeKeyframe(layer, "transform.position");
    assert.equal(layer.keyframes["transform.position"], undefined);

    setExpression(layer, "transform.opacity", "clamp(t, 0, 1)");
    assert.equal(layer.expressions["transform.opacity"], "clamp(t, 0, 1)");
    assert.equal(sampleProperty(layer, "transform.opacity", 0.5), 0.5);
    removeExpression(layer, "transform.opacity");
    assert.equal(layer.expressions["transform.opacity"], undefined);
    assert.throws(() => setExpression(layer, "no.such.prop", "1"), LogicError);

    assert.equal(setLayerProperty(layer, "shape.fill", "#00ff00"), "#00ff00");
    assert.equal(setLayerProperty(layer, "opacity", "0.5"), 0.5);
    assert.throws(() => setLayerProperty(layer, "blend", "wobble"), LogicError);
    assert.throws(() => setLayerProperty(layer, "position", "10"), LogicError);
  } finally {
    cleanup(dir);
  }
});

test("effects and masks can be added and removed", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, { type: "shape", shape: "star", width: 100, height: 100, fill: "#ffcc00" });
    addLayer(project, comp, layer);
    const fx = addEffect(layer, "glow", { radius: 12 });
    assert.equal(fx.type, "glow");
    assert.equal(fx.radius, 12);
    addEffect(layer, "brightness", { amount: 0.2 });
    assert.equal(layer.effects.length, 2);
    removeEffect(layer, "glow");
    assert.deepEqual(layer.effects.map((e) => e.type), ["brightness"]);
    assert.throws(() => addEffect(layer, "nonexistent", {}), LogicError);

    const mask = addMask(layer, { kind: "ellipse", width: 80, height: 40, feather: 4, mode: "intersect" });
    assert.equal(mask.kind, "ellipse");
    assert.equal(mask.mode, "intersect");
    assert.equal(layer.masks.length, 1);
    removeMask(layer, 1);
    assert.equal(layer.masks.length, 0);
  } finally {
    cleanup(dir);
  }
});

test("precomp layers anchor at the nested composition centre", () => {
  const { dir, project, comp } = smallProject();
  try {
    const sub = makeComp(project.data, { id: "sub", name: "Sub", width: 200, height: 100, duration: 1 });
    project.data.comps.push(sub);
    const layer = makeLayer(project, comp, { type: "precomp", precomp: "sub" });
    assert.deepEqual(layer.transform.anchor, [100, 50]);
    addLayer(project, comp, layer);
    assert.equal(validateProject(project.data), true);
  } finally {
    cleanup(dir);
  }
});

test("validation rejects broken projects", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, { type: "shape", shape: "rect", width: 10, height: 10 });
    addLayer(project, comp, layer);

    const badType = structuredClone(project.data);
    badType.comps[0].layers[0].type = "wormhole";
    assert.throws(() => validateProject(badType), /unknown type/);

    const dupId = structuredClone(project.data);
    dupId.comps[0].layers.push(structuredClone(dupId.comps[0].layers[0]));
    assert.throws(() => validateProject(dupId), /duplicate layer id/);

    const badParent = structuredClone(project.data);
    badParent.comps[0].layers[0].parent = "missing";
    assert.throws(() => validateProject(badParent), /parent/);

    const badEffect = structuredClone(project.data);
    badEffect.comps[0].effects = [{ type: "warp" }];
    assert.throws(() => validateProject(badEffect), /unknown effect/);

    const badSize = structuredClone(project.data);
    badSize.comps[0].width = 1;
    assert.throws(() => validateProject(badSize), /at least 2x2/);
  } finally {
    cleanup(dir);
  }
});

test("undo restores the previous project state", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, { type: "solid", name: "bg", color: "#000000" });
    addLayer(project, comp, layer);
    project.save();
    project.snapshot("edit");
    project.data.name = "Changed";
    project.save();
    assert.equal(project.data.name, "Changed");
    project.undo();
    assert.equal(project.data.name, "Test");
    assert.equal(project.data.comps[0].layers.length, 1);
  } finally {
    cleanup(dir);
  }
});
