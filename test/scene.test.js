import assert from "node:assert/strict";
import test from "node:test";
import {
  addEffect,
  addLayer,
  addMask,
  makeComp,
  makeLayer,
  setKeyframe,
} from "../src/project.js";
import { renderFrameSvg } from "../src/scene.js";
import { cleanup, smallProject } from "./helpers.js";

function svgFor(project, comp, t = 0.5, options = {}) {
  return renderFrameSvg(project, comp, t, options);
}

test("scene renders a background and a gradient shape with keyframes", () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, duration: 2 });
  try {
    comp.background = "#101020";
    const layer = makeLayer(project, comp, {
      type: "shape",
      name: "Card",
      shape: "rect",
      width: 120,
      height: 60,
      radius: 12,
      fill: { type: "linear", angle: 30, stops: [{ at: 0, color: "#ff0066" }, { at: 1, color: "#00ccff" }] },
      position: [160, 90],
      rotation: -8,
      blend: "multiply",
    });
    addLayer(project, comp, layer);
    setKeyframe(layer, "transform.rotation", 0, -8, "easeOut");
    setKeyframe(layer, "transform.rotation", 2, 12);

    const mid = svgFor(project, comp, 1);
    assert.match(mid, /^<svg xmlns="http:\/\/www.w3.org\/2000\/svg"/);
    assert.match(mid, /width="320" height="180" viewBox="0 0 320 180"/);
    assert.match(mid, /fill="#101020"/);
    assert.match(mid, /<linearGradient /);
    assert.match(mid, /<rect /);
    assert.match(mid, /mix-blend-mode:multiply/);
    assert.match(mid, /matrix\(/);

    const early = svgFor(project, comp, 0);
    const late = svgFor(project, comp, 2);
    assert.notEqual(early, late);
  } finally {
    cleanup(dir);
  }
});

test("scene output scales through the viewBox", () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180 });
  try {
    const svg = svgFor(project, comp, 0.2, { width: 160, height: 90 });
    assert.match(svg, /width="160" height="90" viewBox="0 0 320 180"/);
  } finally {
    cleanup(dir);
  }
});

test("text layers escape markup and support alignment", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, {
      type: "text",
      text: "A & B <C>",
      size: 24,
      font: "Arvo",
      color: "#ffffff",
      align: "center",
      position: [160, 90],
    });
    addLayer(project, comp, layer);
    const svg = svgFor(project, comp, 0.1);
    assert.match(svg, /<text /);
    assert.match(svg, /A &amp; B &lt;C&gt;/);
    assert.doesNotMatch(svg, /<C>/);
  } finally {
    cleanup(dir);
  }
});

test("effects compile into SVG filters", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, {
      type: "shape",
      shape: "star",
      width: 80,
      height: 80,
      fill: "#ffcc00",
      position: [160, 90],
    });
    addLayer(project, comp, layer);
    addEffect(layer, "glow", { radius: 6, color: "#ffcc00", opacity: 0.8 });
    addEffect(layer, "brightness", { amount: 1.2 });
    addEffect(layer, "shadow", { dx: 2, dy: 3, blur: 4, color: "#000000", opacity: 0.5 });

    const svg = svgFor(project, comp, 0.1);
    assert.match(svg, /<filter id="fx/);
    assert.match(svg, /feGaussianBlur/);
    assert.match(svg, /feFlood/);
    assert.match(svg, /feDropShadow/);
    assert.match(svg, /feColorMatrix/);
  } finally {
    cleanup(dir);
  }
});

test("masks and track mattes become SVG masks", () => {
  const { dir, project, comp } = smallProject();
  try {
    const shape = makeLayer(project, comp, {
      type: "shape",
      shape: "ellipse",
      width: 120,
      height: 60,
      fill: "#66ccff",
      position: [160, 90],
    });
    addLayer(project, comp, shape);
    addMask(shape, { kind: "rect", width: 100, height: 40, feather: 2, mode: "subtract" });
    addMask(shape, { kind: "ellipse", width: 80, height: 80, mode: "intersect" });

    const matte = makeLayer(project, comp, {
      type: "solid",
      width: 320,
      height: 180,
      color: "#ffffff",
      position: [160, 90],
    });
    addLayer(project, comp, matte);
    const target = makeLayer(project, comp, {
      type: "solid",
      width: 200,
      height: 100,
      color: "#ff0066",
      position: [160, 90],
    });
    target.matte = { source: matte.id, mode: "alpha" };
    addLayer(project, comp, target);

    const svg = svgFor(project, comp, 0.1);
    assert.match(svg, /<mask id="mask/);
    assert.match(svg, /mask="url\(#mask/);
    assert.match(svg, /feColorMatrix type="matrix"/);
  } finally {
    cleanup(dir);
  }
});

test("precompositions render nested content", () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, duration: 2 });
  try {
    const sub = makeComp(project.data, { id: "intro", name: "Intro", width: 100, height: 50, duration: 1 });
    sub.background = "#003344";
    project.data.comps.push(sub);
    const inner = makeLayer(project, sub, { type: "solid", width: 100, height: 50, color: "#00ff88" });
    addLayer(project, sub, inner);

    const pre = makeLayer(project, comp, { type: "precomp", precomp: "intro", position: [160, 90], duration: 1.5 });
    addLayer(project, comp, pre);
    assert.deepEqual(pre.transform.anchor, [50, 25]);

    const svg = svgFor(project, comp, 0.5);
    assert.match(svg, /fill="#003344"/);
    assert.match(svg, /fill="#00ff88"/);
  } finally {
    cleanup(dir);
  }
});

test("vignette and grain add overlay defs", () => {
  const { dir, project, comp } = smallProject();
  try {
    comp.vignette = { amount: 0.7, color: "#000000", start: 0.4 };
    comp.grain = { amount: 0.2, seed: 3 };
    const svg = svgFor(project, comp, 0.1);
    assert.match(svg, /<radialGradient id="vig/);
    assert.match(svg, /<filter id="grain/);
    assert.match(svg, /feTurbulence/);
  } finally {
    cleanup(dir);
  }
});

test("time gating hides layers outside their range", () => {
  const { dir, project, comp } = smallProject({ duration: 3 });
  try {
    const layer = makeLayer(project, comp, {
      type: "solid",
      width: 100,
      height: 100,
      color: "#ff0000",
      start: 1,
      duration: 1,
    });
    addLayer(project, comp, layer);
    assert.doesNotMatch(svgFor(project, comp, 0.5), /#ff0000/);
    assert.match(svgFor(project, comp, 1.5), /#ff0000/);
    assert.doesNotMatch(svgFor(project, comp, 2.5), /#ff0000/);

    layer.transform.opacity = 0;
    assert.doesNotMatch(svgFor(project, comp, 1.5), /#ff0000/);
  } finally {
    cleanup(dir);
  }
});
