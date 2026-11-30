import assert from "node:assert/strict";
import test from "node:test";
import {
  addLayer,
  addMarker,
  makeLayer,
  removeMarker,
  setLayerProperty,
  validateProject,
} from "../src/project.js";
import { sampleProperty } from "../src/anim.js";
import { SCHEMA } from "../src/schema.js";
import { LogicError } from "../src/util.js";
import { renderFrameSvg } from "../src/scene.js";
import { cleanup, smallProject } from "./helpers.js";

function scene(project, comp, t = 0.5) {
  return renderFrameSvg(project, comp, t, { fps: 24, frameIndex: Math.round(t * 24) });
}

test("camera layers project depth, sort layers and add depth of field", () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, duration: 2 });
  try {
    addLayer(project, comp, makeLayer(project, comp, {
      type: "shape", name: "Back", shape: "rect", width: 80, height: 40, fill: "#ff3366", z: -150,
    }));
    addLayer(project, comp, makeLayer(project, comp, {
      type: "shape", name: "Front", shape: "rect", width: 80, height: 40, fill: "#3366ff", z: 150,
    }));
    addLayer(project, comp, makeLayer(project, comp, {
      type: "camera", name: "Cam", camera: { zoom: 800, focus: 900, aperture: 24 }, position: [160, 90],
    }));

    const svg = scene(project, comp);
    assert.match(svg, /id="dof/);
    assert.match(svg, /<feGaussianBlur stdDeviation="[0-9.]+"/);
    // Back (z -150) is painted before Front (z +150).
    assert.ok(svg.indexOf('fill="#ff3366"') < svg.indexOf('fill="#3366ff"'));
    // The projector scales by zoom / (camera.z - depth); front layers grow.
    assert.match(svg, /matrix\(/);
  } finally {
    cleanup(dir);
  }
});

test("adjustment layers grade the stack below them", () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, duration: 2 });
  try {
    addLayer(project, comp, makeLayer(project, comp, {
      type: "shape", name: "Card", shape: "rect", width: 100, height: 60, fill: "#ff3366",
    }));
    addLayer(project, comp, makeLayer(project, comp, {
      type: "adjustment", name: "Grade", effects: [{ type: "brightness", amount: 0.3 }],
    }));
    const svg = scene(project, comp);
    const at = svg.indexOf('<g filter="url(#fx');
    assert.ok(at >= 0, "adjustment layer creates a filter group");
    assert.ok(svg.indexOf('fill="#ff3366"') > at, "the layer below is inside the adjustment group");
  } finally {
    cleanup(dir);
  }
});

test("particle layers are deterministic and animate over time", () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, duration: 3 });
  try {
    addLayer(project, comp, makeLayer(project, comp, {
      type: "particles", name: "Sparks", position: [160, 120],
      particles: {
        count: 24, life: 1.5, size: 3, spread: 30, velocity: [0, -90],
        gravity: [0, 40], emitter: [0, 30], color: "#ffcc00", seed: 4,
      },
    }));
    const a = scene(project, comp, 0.5);
    const b = scene(project, comp, 0.5);
    const c = scene(project, comp, 1.1);
    assert.equal((a.match(/<circle /g) || []).length, 24);
    assert.equal(a, b, "the same time renders the same particles");
    assert.notEqual(a, c, "particles move over time");
  } finally {
    cleanup(dir);
  }
});

test("text on path and per-character animators compile to SVG text", () => {
  const { dir, project, comp } = smallProject({ width: 400, height: 200, duration: 2 });
  try {
    addLayer(project, comp, makeLayer(project, comp, {
      type: "text", name: "Arc",
      text: { value: "AROUND", size: 24, path: "M 20 160 Q 200 40 380 160", pathOffset: 8 },
    }));
    const pathSvg = scene(project, comp, 0.2);
    assert.match(pathSvg, /<textPath href="#textpath\d+" startOffset="8%">AROUND<\/textPath>/);

    const animated = makeLayer(project, comp, {
      type: "text", name: "Wave", text: {
        value: "WAVE", size: 40,
        animators: [{
          basedOn: "characters",
          range: { start: 0, end: 50, ease: "easeOut" },
          properties: { position: [0, -20], rotation: 15, opacity: 0.2, blur: 1 },
        }],
      },
    });
    addLayer(project, comp, animated);
    const svg = scene(project, comp, 0.6);
    assert.equal((svg.match(/<text x=/g) || []).length, 4);
    assert.match(svg, /rotate\(/);
  } finally {
    cleanup(dir);
  }
});

test("trim paths and shape repeaters build repeated draw-on geometry", () => {
  const { dir, project, comp } = smallProject({ width: 320, height: 180, duration: 2 });
  try {
    addLayer(project, comp, makeLayer(project, comp, {
      type: "shape", name: "Ring",
      shape: {
        kind: "ellipse", width: 80, height: 80, stroke: "#ffffff", strokeWidth: 4,
        trim: { start: 10, end: 70 }, repeat: { count: 3, offset: [30, 0], opacity: 0.7 },
      },
    }));
    const svg = scene(project, comp, 0.1);
    assert.match(svg, /pathLength="100"/);
    assert.match(svg, /stroke-dasharray="60 100"/);
    assert.equal((svg.match(/<ellipse /g) || []).length, 3);
  } finally {
    cleanup(dir);
  }
});

test("markers and composition/layer expressions are available", () => {
  const { dir, project, comp } = smallProject({ duration: 2 });
  try {
    const layer = makeLayer(project, comp, { type: "shape", shape: "rect", width: 20, height: 20, fill: "#fff" });
    addLayer(project, comp, layer);
    addMarker(comp, { time: 0.5, name: "Intro" });
    addMarker(comp, { time: 1.5, name: "Outro", duration: 0.4 });
    addMarker(layer, { time: 0.25, name: "Layer beat" });

    assert.equal(comp.markers.length, 2);
    assert.equal(layer.markers.length, 1);
    assert.equal(removeMarker(comp, "Intro").name, "Intro");
    assert.throws(() => removeMarker(comp, "missing"), LogicError);

    layer.expressions["transform.rotation"] = "marker.nearest(0).time * 90";
    assert.equal(sampleProperty(layer, "transform.rotation", 0, { comp }), 22.5);
    layer.expressions["transform.scale"] = "compLayer('1').id === layer.id ? [2, 2] : [1, 1]";
    assert.deepEqual(sampleProperty(layer, "transform.scale", 0, { comp }), [2, 2]);
  } finally {
    cleanup(dir);
  }
});

test("new layer properties normalise and validate", () => {
  const { dir, project, comp } = smallProject();
  try {
    const camera = makeLayer(project, comp, {
      type: "camera", camera: { zoom: 500, focus: 600, aperture: 8 }, z: 900,
    });
    assert.equal(camera.camera.zoom, 500);
    assert.equal(camera.transform.z, 900);

    const nullLayer = makeLayer(project, comp, { type: "null", guide: true, solo: true });
    assert.equal(nullLayer.guide, true);
    assert.equal(nullLayer.solo, true);

    const particles = makeLayer(project, comp, {
      type: "particles", particles: { count: 10, shape: "star", colors: ["#fff", "#000"] },
    });
    assert.equal(particles.particles.count, 10);
    assert.equal(particles.particles.colors.length, 2);

    const text = makeLayer(project, comp, {
      type: "text", text: { value: "x", animators: [{ basedOn: "words", range: { start: 0, end: 100 } }] },
    });
    assert.equal(text.text.animators[0].basedOn, "words");

    const shape = makeLayer(project, comp, {
      type: "shape", shape: { kind: "rect", width: 10, height: 10, trim: { end: 50 }, repeat: { count: 4 } },
    });
    assert.equal(shape.shape.trim.end, 50);
    assert.equal(shape.shape.repeat.count, 4);

    const blurred = makeLayer(project, comp, {
      type: "solid", width: 10, height: 10, motionBlur: { shutter: 0.4, samples: 3 }, posterizeTime: 12,
    });
    assert.equal(blurred.motionBlur.samples, 3);
    assert.equal(blurred.posterizeTime, 12);

    assert.throws(() => makeLayer(project, comp, { type: "camera", camera: { zoom: 0 } }), LogicError);
    assert.throws(() => makeLayer(project, comp, { type: "particles", particles: { count: 0 } }), LogicError);
    assert.throws(() => makeLayer(project, comp, { type: "solid", motionBlur: { samples: 1 } }), LogicError);
    assert.throws(() => makeLayer(project, comp, { type: "shape", shape: "rect", trim: { end: "x" } }), LogicError);
    assert.throws(() => makeLayer(project, comp, { type: "text", textPath: "M0 0", animators: [{ properties: { opacity: 0.5 } }] }), LogicError);

    const projectCopy = JSON.parse(JSON.stringify(project.data));
    projectCopy.comps[0].layers.push(camera, nullLayer, particles, text, shape, blurred);
    assert.equal(validateProject(projectCopy), true);
  } finally {
    cleanup(dir);
  }
});

test("layer.set accepts the new AE-style properties", () => {
  const { dir, project, comp } = smallProject();
  try {
    const layer = makeLayer(project, comp, { type: "solid", width: 20, height: 20 });
    assert.equal(setLayerProperty(layer, "posterizeTime", 10), 10);
    assert.equal(setLayerProperty(layer, "transform.z", 120), 120);
    assert.equal(setLayerProperty(layer, "guide", true), true);
    assert.equal(setLayerProperty(layer, "solo", true), true);
    assert.deepEqual(setLayerProperty(layer, "motionBlur", { shutter: 0.5, samples: 4 }), {
      enabled: true, shutter: 0.5, samples: 4,
    });
    assert.equal(setLayerProperty(layer, "camera.focus", 800), 800);
    assert.throws(() => setLayerProperty(layer, "transform.z", "x"), LogicError);
  } finally {
    cleanup(dir);
  }
});

test("schema advertises the new layers, effects and expression API", () => {
  for (const type of ["null", "adjustment", "camera", "particles"]) {
    assert.ok(SCHEMA.layer.types.includes(type));
  }
  assert.ok(SCHEMA.layer.camera);
  assert.ok(SCHEMA.layer.particles);
  assert.ok(SCHEMA.effects.outline);
  assert.ok(SCHEMA.effects.innerShadow);
  assert.ok(SCHEMA.effects.posterize);
  assert.ok(SCHEMA.animatable_properties.camera.includes("camera.zoom"));
  assert.ok(SCHEMA.animatable_properties.shape.some((p) => p.startsWith("shape.trim")));
  assert.ok(SCHEMA.expressions.variables.marker);
});
