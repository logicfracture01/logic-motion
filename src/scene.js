import fs from "node:fs";
import path from "node:path";
import { sampleProperty } from "./anim.js";
import { buildColorMatrix, EFFECTS, hexRgb } from "./effects.js";
import { clamp, easingFor, normFill, randomSeeded, round } from "./util.js";
import { assetKey, frameFile } from "./assets.js";
import { resolveComp } from "./project.js";

/* ---------------- matrices ---------------- */

const IDENTITY = [1, 0, 0, 1, 0, 0];

function multiply(m1, m2) {
  return [
    m1[0] * m2[0] + m1[2] * m2[1],
    m1[1] * m2[0] + m1[3] * m2[1],
    m1[0] * m2[2] + m1[2] * m2[3],
    m1[1] * m2[2] + m1[3] * m2[3],
    m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
    m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
  ];
}

function matrixFor(position, scale, rotation) {
  const rad = (Number(rotation) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const sx = Number(scale[0]);
  const sy = Number(scale[1]);
  return [sx * cos, sx * sin, -sy * sin, sy * cos, Number(position[0]), Number(position[1])];
}

function matrixAttr(m) {
  return `matrix(${m.map((n) => round(n, 5)).join(" ")})`;
}

/* ---------------- scene builder ---------------- */

class Scene {
  constructor(project, assets, frameIndex, fps) {
    this.project = project;
    this.assets = assets || new Map();
    this.frameIndex = frameIndex;
    this.fps = Number(fps) || 0;
    this.uid = 0;
    this.defs = [];
    this.alphaMatteFilter = null;
  }

  nextId(prefix = "id") {
    return `${prefix}${this.uid++}`;
  }

  sample(layer, prop, t, comp) {
    const time = this.layerTime(layer, t, comp);
    const env = {
      comp,
      fps: this.fps || comp.fps,
      w: comp.width,
      h: comp.height,
      index: this.frameIndex,
    };
    const v = sampleProperty(layer, prop, time, env);
    return v;
  }

  build(comp, t, depth = 0, stack = []) {
    if (depth > 8) throw new Error("composition nesting is too deep");
    if (stack.includes(comp.id)) throw new Error(`composition cycle: ${[...stack, comp.id].join(" -> ")}`);

    const W = comp.width;
    const H = comp.height;
    const body = [];

    const bgId = this.paint(comp.background || "#000000", `${comp.id}_bg`);
    body.push(`<rect width="${W}" height="${H}" fill="${bgId}" />`);

    const matteSources = new Set(
      comp.layers.filter((l) => l.matte?.source && l.enabled !== false).map((l) => l.matte.source),
    );

    const anySolo = comp.layers.some((l) => l.solo === true && l.enabled !== false && this.isVisual(l));

    const depthCtx = { depth, stack, camera: null, worldCache: new Map(), depthCache: new Map() };
    const anyDepth = comp.layers.some((l) => l.type !== "camera" && this.depthFor(comp, l, t, depthCtx) !== 0);
    let camera = this.cameraFor(comp, t);
    if (!camera && anyDepth) camera = this.defaultCamera(comp);
    const ctx = { depth, stack, camera, worldCache: new Map(), depthCache: depthCtx.depthCache };

    let layers = [...comp.layers];
    if (camera) {
      const order = new Map(comp.layers.map((l, i) => [l.id, i]));
      layers.sort((a, b) => {
        const za = this.depthFor(comp, a, t, ctx);
        const zb = this.depthFor(comp, b, t, ctx);
        return za - zb || order.get(a.id) - order.get(b.id);
      });
    }

    const stackSvg = [];
    for (const layer of layers) {
      if (layer.enabled === false || layer.type === "audio" || layer.type === "camera") continue;
      if (matteSources.has(layer.id)) continue; // rendered only as a matte
      if (layer.guide === true) continue;
      if (anySolo && layer.solo !== true && !matteSources.has(layer.id)) continue;

      if (layer.type === "adjustment") {
        const end = Number(layer.start) + Number(layer.duration);
        if (t < Number(layer.start) - 1e-9 || t > end + 1e-9) continue;
        const filter = this.layerFilter(layer, t, comp);
        const opacity = clamp(Number(this.sample(layer, "transform.opacity", t, comp) ?? 1), 0, 1);
        if (filter && opacity > 0.0005) {
          // An adjustment layer is a partial grade: composite the filtered copy
          // over the untouched one instead of fading the whole stack to black.
          const base = stackSvg.join("\n");
          if (opacity >= 0.999) {
            stackSvg.splice(0, stackSvg.length, `<g filter="url(#${filter})">${base}</g>`);
          } else {
            stackSvg.splice(
              0,
              stackSvg.length,
              base,
              `<g opacity="${round(opacity, 4)}" filter="url(#${filter})">${base}</g>`,
            );
          }
        }
        continue;
      }

      const svg = this.layer(comp, layer, t, ctx, false);
      if (svg) stackSvg.push(svg);
    }

    body.push(stackSvg.join("\n"));
    let content = body.join("\n");

    if (Array.isArray(comp.effects) && comp.effects.length) {
      const filter = this.effectFilter(comp.effects, t, comp, null, "compfx");
      if (filter) content = `<g filter="url(#${filter})">${content}</g>`;
    }

    const overlays = [];
    if (comp.vignette) {
      const v = comp.vignette === true ? {} : comp.vignette;
      const amount = clamp(Number(v.amount ?? 0.6), 0, 1);
      if (amount > 0) {
        const id = this.nextId("vig");
        const color = v.color || "#000000";
        this.defs.push(
          `<radialGradient id="${id}" cx="50%" cy="50%" r="72%">` +
            `<stop offset="${Math.round((v.start ?? 0.45) * 100)}%" stop-color="${color}" stop-opacity="0"/>` +
            `<stop offset="100%" stop-color="${color}" stop-opacity="${amount}"/>` +
            `</radialGradient>`,
        );
        overlays.push(`<rect width="${W}" height="${H}" fill="url(#${id})" />`);
      }
    }
    if (comp.grain) {
      const g = comp.grain === true ? {} : comp.grain;
      const amount = clamp(Number(g.amount ?? 0.12), 0, 1);
      if (amount > 0) {
        const id = this.nextId("grain");
        const seed = Math.floor(Number(g.seed ?? 7));
        this.defs.push(
          `<filter id="${id}" x="0" y="0" width="100%" height="100%">` +
            `<feTurbulence type="fractalNoise" baseFrequency="${Number(g.scale ?? 0.9)}" numOctaves="2" seed="${seed}" result="n"/>` +
            `<feColorMatrix in="n" type="saturate" values="0" result="g"/>` +
            `<feComponentTransfer in="g"><feFuncR type="linear" slope="0.5"/><feFuncG type="linear" slope="0.5"/><feFuncB type="linear" slope="0.5"/></feComponentTransfer>` +
            `</filter>`,
        );
        overlays.push(`<rect width="${W}" height="${H}" filter="url(#${id})" opacity="${amount}" style="mix-blend-mode:overlay" />`);
      }
    }
    if (overlays.length) content += `\n<g>${overlays.join("\n")}</g>`;

    return content;
  }

  isVisual(layer) {
    return layer.type !== "audio" && layer.type !== "camera" && layer.type !== "null" && layer.type !== "adjustment";
  }

  layerTime(layer, t, comp) {
    const fps = Number(layer.posterizeTime ?? comp.posterizeTime ?? 0);
    if (!(fps > 0)) return t;
    return Math.floor(t * fps + 1e-6) / fps;
  }

  depthFor(comp, layer, t, ctx) {
    if (ctx.depthCache?.has(layer.id)) return ctx.depthCache.get(layer.id);
    const byId = new Map(comp.layers.map((l) => [l.id, l]));
    const computing = new Set();
    const calc = (l) => {
      if (ctx.depthCache?.has(l.id)) return ctx.depthCache.get(l.id);
      if (computing.has(l.id)) throw new Error(`parent cycle at layer ${l.id}`);
      computing.add(l.id);
      const own = Number(this.sample(l, "transform.z", t, comp) ?? 0);
      const parent = l.parent ? byId.get(l.parent) : null;
      const z = own + (parent ? calc(parent) : 0);
      computing.delete(l.id);
      ctx.depthCache?.set(l.id, z);
      return z;
    };
    return calc(layer);
  }

  worldFor(comp, layer, t, ctx) {
    const base = this.localWorld(comp, layer, t, ctx);
    if (!ctx.camera) return base;
    const depth = this.depthFor(comp, layer, t, ctx);
    return multiply(this.cameraMatrix(ctx.camera, depth, comp), base);
  }

  localWorld(comp, layer, t, ctx) {
    if (ctx.worldCache.has(layer.id)) return ctx.worldCache.get(layer.id);
    const byId = new Map(comp.layers.map((l) => [l.id, l]));
    const computing = new Set();
    const calc = (l) => {
      if (ctx.worldCache.has(l.id)) return ctx.worldCache.get(l.id);
      if (computing.has(l.id)) throw new Error(`parent cycle at layer ${l.id}`);
      computing.add(l.id);
      const position = this.sample(l, "transform.position", t, comp) || [0, 0];
      const scale = this.sample(l, "transform.scale", t, comp) || [1, 1];
      const rotation = this.sample(l, "transform.rotation", t, comp) ?? 0;
      const local = matrixFor(position, scale, rotation);
      const parent = l.parent ? byId.get(l.parent) : null;
      const world = parent ? multiply(calc(parent), local) : local;
      computing.delete(l.id);
      ctx.worldCache.set(l.id, world);
      return world;
    };
    return calc(layer);
  }

  defaultCamera(comp) {
    return {
      x: comp.width / 2,
      y: comp.height / 2,
      z: 1000,
      zoom: 1000,
      focus: 1000,
      aperture: 0,
      roll: 0,
    };
  }

  cameraFor(comp, t) {
    const layer = comp.layers.find((l) => l.type === "camera" && l.enabled !== false && t >= Number(l.start) - 1e-9 && t <= Number(l.start) + Number(l.duration) + 1e-9);
    if (!layer) return null;
    const position = this.sample(layer, "transform.position", t, comp) || [comp.width / 2, comp.height / 2];
    const z = Number(this.sample(layer, "transform.z", t, comp) ?? 1000);
    const zoom = Number(this.sample(layer, "camera.zoom", t, comp) ?? 1000);
    const focus = Number(this.sample(layer, "camera.focus", t, comp) ?? 1000);
    const aperture = Number(this.sample(layer, "camera.aperture", t, comp) ?? 0);
    const roll = Number(this.sample(layer, "transform.rotation", t, comp) ?? 0);
    return {
      x: Number(position[0]),
      y: Number(position[1]),
      z: Number.isFinite(z) ? z : 1000,
      zoom: zoom > 0 ? zoom : 1000,
      focus: focus > 0 ? focus : 1000,
      aperture: aperture > 0 ? aperture : 0,
      roll,
    };
  }

  cameraMatrix(camera, depth, comp) {
    const d = Math.max(1, camera.z - depth);
    const s = camera.zoom / d;
    const rad = (camera.roll * Math.PI) / 180;
    const cos = Math.cos(rad);
    const sin = Math.sin(rad);
    return [
      s * cos, s * sin, -s * sin, s * cos,
      comp.width / 2 + (-s * cos * camera.x + s * sin * camera.y),
      comp.height / 2 + (-s * sin * camera.x - s * cos * camera.y),
    ];
  }

  motionBlurFor(layer) {
    const m = layer.motionBlur;
    if (!m) return null;
    if (m === true) return { enabled: true, shutter: 0.5, samples: 5 };
    if (m.enabled === false) return null;
    const samples = Math.round(Number(m.samples ?? 5));
    if (!(samples >= 2) || samples > 16) return null;
    return { enabled: true, shutter: Number(m.shutter ?? 0.5), samples };
  }

  layer(comp, layer, t, ctx, skipMatte) {
    const end = Number(layer.start) + Number(layer.duration);
    if (t < Number(layer.start) - 1e-9 || t > end + 1e-9) return "";
    if (layer.enabled === false || layer.guide === true) return "";
    if (!this.isVisual(layer) && layer.type !== "camera") return "";

    const motion = this.motionBlurFor(layer);
    if (motion && this.fps) {
      const count = Math.max(2, Math.round(motion.samples));
      const span = (motion.shutter / this.fps) * Number(layer.speed || 1);
      const parts = [];
      for (let i = 0; i < count; i++) {
        const offset = count === 1 ? 0 : (i / (count - 1) - 0.5) * span;
        const ti = clamp(t + offset, Number(layer.start), end);
        const sub = {
          ...ctx,
          camera: ctx.camera ? this.cameraFor(comp, ti) : null,
          worldCache: new Map(),
          depthCache: new Map(),
        };
        parts.push(this.layerOnce(comp, layer, ti, sub, skipMatte));
      }
      return `<g opacity="${round(1 / count, 4)}">${parts.join("")}</g>`;
    }
    return this.layerOnce(comp, layer, t, ctx, skipMatte);
  }

  layerOnce(comp, layer, t, ctx, skipMatte) {
    const time = this.layerTime(layer, t, comp);
    const anchor = this.sample(layer, "transform.anchor", time, comp) || [0, 0];
    const opacity = clamp(Number(this.sample(layer, "transform.opacity", time, comp) ?? 1), 0, 1);
    if (opacity <= 0.0001) return "";

    const content = this.content(comp, layer, time, ctx, anchor);
    if (!content) return "";

    const world = this.worldFor(comp, layer, time, ctx);
    const filter = this.layerFilter(layer, time, comp);
    const { mainMask, intersects } = this.layerMasks(layer, time, comp);

    let inner = content;
    for (const id of intersects) inner = `<g mask="url(#${id})">${inner}</g>`;
    if (filter) inner = `<g filter="url(#${filter})">${inner}</g>`;

    if (ctx.camera?.aperture > 0) {
      const depth = this.depthFor(comp, layer, time, ctx);
      const blur = Math.min(64, ctx.camera.aperture * Math.abs((ctx.camera.z - depth) - ctx.camera.focus) / 1000);
      if (blur > 0.1) {
        const id = this.nextId("dof");
        this.defs.push(`<filter id="${id}" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="${round(blur, 3)}"/></filter>`);
        inner = `<g filter="url(#${id})">${inner}</g>`;
      }
    }

    if (mainMask) inner = `<g mask="url(#${mainMask})">${inner}</g>`;
    inner = `<g transform="${matrixAttr(world)}">${inner}</g>`;

    const blend = layer.blend && layer.blend !== "normal" ? ` style="mix-blend-mode:${layer.blend}"` : "";
    let out = `<g opacity="${round(opacity, 4)}"${blend}>${inner}</g>`;

    if (layer.matte?.source && !skipMatte) {
      const source = comp.layers.find((l) => l.id === layer.matte.source);
      if (source) {
        const matteCtx = { ...ctx, worldCache: new Map() };
        const matteSvg = this.layer(comp, source, time, matteCtx, true);
        const maskId = this.nextId("matte");
        let matteContent = matteSvg || "";
        if ((layer.matte.mode || "alpha") === "alpha") {
          matteContent = `<g filter="url(#${this.alphaFilter()})">${matteContent}</g>`;
        }
        this.defs.push(
          `<mask id="${maskId}" maskUnits="userSpaceOnUse" x="0" y="0" width="${comp.width}" height="${comp.height}">${matteContent}</mask>`,
        );
        out = `<g mask="url(#${maskId})">${out}</g>`;
      }
    }
    return out;
  }

  alphaFilter() {
    if (this.alphaMatteFilter) return this.alphaMatteFilter;
    const id = this.nextId("alphamatte");
    this.defs.push(
      `<filter id="${id}" x="-20%" y="-20%" width="140%" height="140%">` +
        `<feColorMatrix type="matrix" values="0 0 0 1 0  0 0 0 1 0  0 0 0 1 0  0 0 0 1 0"/>` +
        `</filter>`,
    );
    this.alphaMatteFilter = id;
    return id;
  }

  content(comp, layer, t, ctx, anchor) {
    switch (layer.type) {
      case "solid":
        return this.solid(comp, layer, t, anchor);
      case "shape":
        return this.shape(comp, layer, t, anchor);
      case "text":
        return this.text(comp, layer, t, anchor);
      case "image":
        return this.image(comp, layer, t, anchor);
      case "video":
        return this.video(comp, layer, t, anchor);
      case "precomp":
        return this.precomp(comp, layer, t, ctx, anchor);
      case "particles":
        return this.particles(comp, layer, t, anchor);
      default:
        return "";
    }
  }

  paint(value, prefix) {
    if (typeof value === "string") return value;
    const fill = normFill(value);
    if (typeof fill === "string") return fill;
    const id = this.nextId(prefix);
    if (fill.type === "radial") {
      const stops = fill.stops
        .map((s) => `<stop offset="${round(s.at, 4)}" stop-color="${s.color}" stop-opacity="${s.opacity}"/>`)
        .join("");
      this.defs.push(`<radialGradient id="${id}" cx="50%" cy="50%" r="60%">${stops}</radialGradient>`);
    } else {
      const rad = (Number(fill.angle ?? 90) * Math.PI) / 180;
      const dx = Math.cos(rad) / 2;
      const dy = Math.sin(rad) / 2;
      const x1 = 0.5 - dx;
      const y1 = 0.5 - dy;
      const x2 = 0.5 + dx;
      const y2 = 0.5 + dy;
      const stops = fill.stops
        .map((s) => `<stop offset="${round(s.at, 4)}" stop-color="${s.color}" stop-opacity="${s.opacity}"/>`)
        .join("");
      this.defs.push(
        `<linearGradient id="${id}" x1="${round(x1, 4)}" y1="${round(y1, 4)}" x2="${round(x2, 4)}" y2="${round(y2, 4)}">${stops}</linearGradient>`,
      );
    }
    return `url(#${id})`;
  }

  solid(comp, layer, t, anchor) {
    const w = Number(this.sample(layer, "solid.width", t, comp) ?? layer.solid.width);
    const h = Number(this.sample(layer, "solid.height", t, comp) ?? layer.solid.height);
    const r = Number(this.sample(layer, "solid.radius", t, comp) ?? layer.solid.radius ?? 0);
    const fill = this.paint(layer.solid.color, "solid");
    const x = -anchor[0];
    const y = -anchor[1];
    return `<rect x="${round(x, 3)}" y="${round(y, 3)}" width="${round(w, 3)}" height="${round(h, 3)}" rx="${round(r, 3)}" fill="${fill}" />`;
  }

  shape(comp, layer, t, anchor) {
    const sh = layer.shape;
    const w = Number(this.sample(layer, "shape.width", t, comp) ?? sh.width);
    const h = Number(this.sample(layer, "shape.height", t, comp) ?? sh.height);
    const radius = Number(this.sample(layer, "shape.radius", t, comp) ?? sh.radius ?? 0);
    const strokeWidth = Number(this.sample(layer, "shape.strokeWidth", t, comp) ?? sh.strokeWidth ?? 0);
    const x = -anchor[0] + Number(sh.offset?.[0] || 0);
    const y = -anchor[1] + Number(sh.offset?.[1] || 0);
    const fill = this.paint(sh.fill, "shapefill");
    const stroke = sh.stroke || "none";

    let dash = sh.dash ? ` stroke-dasharray="${esc(String(sh.dash))}"` : "";
    if (sh.trim) {
      const start = Number(this.sample(layer, "shape.trim.start", t, comp) ?? sh.trim.start ?? 0);
      const finish = Number(this.sample(layer, "shape.trim.end", t, comp) ?? sh.trim.end ?? 100);
      const offset = Number(this.sample(layer, "shape.trim.offset", t, comp) ?? sh.trim.offset ?? 0);
      const span = clamp(finish - start, 0, 100);
      dash = ` pathLength="100" stroke-dasharray="${round(span, 4)} 100" stroke-dashoffset="${round(-start + offset, 4)}"`;
    }
    const strokeAttrs = strokeWidth > 0 && stroke !== "none"
      ? ` stroke="${stroke}" stroke-width="${round(strokeWidth, 3)}"${dash} stroke-linecap="${sh.linecap || "round"}"`
      : "";

    let element = "";
    if (sh.kind === "rect") {
      element = `<rect x="${round(x, 3)}" y="${round(y, 3)}" width="${round(w, 3)}" height="${round(h, 3)}" rx="${round(radius, 3)}" fill="${fill}"${strokeAttrs} />`;
    } else if (sh.kind === "ellipse") {
      element = `<ellipse cx="${round(x + w / 2, 3)}" cy="${round(y + h / 2, 3)}" rx="${round(w / 2, 3)}" ry="${round(h / 2, 3)}" fill="${fill}"${strokeAttrs} />`;
    } else if (sh.kind === "polygon") {
      const points = sh.points || regularPolygon(w, h, Math.max(3, Number(sh.sides) || 6));
      element = `<polygon points="${offsetPoints(points, x, y)}" fill="${fill}"${strokeAttrs} />`;
    } else if (sh.kind === "star") {
      const points = sh.points || starPoints(w, h, Math.max(3, Number(sh.sides) || 5), Number(sh.innerRadius ?? 0.5));
      element = `<polygon points="${offsetPoints(points, x, y)}" fill="${fill}"${strokeAttrs} />`;
    } else if (sh.kind === "line") {
      const points = sh.points || [[0, h / 2], [w, h / 2]];
      const [a, b] = points;
      element = `<line x1="${round(x + a[0], 3)}" y1="${round(y + a[1], 3)}" x2="${round(x + b[0], 3)}" y2="${round(y + b[1], 3)}" stroke="${stroke === "none" ? fill : stroke}" stroke-width="${round(Math.max(strokeWidth, 1), 3)}"${dash} stroke-linecap="${sh.linecap || "round"}" />`;
    } else if (sh.kind === "path") {
      const k = w / 100;
      const ky = h / 100;
      element = `<g transform="translate(${round(x, 3)},${round(y, 3)}) scale(${round(k, 6)},${round(ky, 6)})"><path d="${esc(sh.path)}" fill="${fill}"${strokeAttrs} /></g>`;
    }
    if (!element) return "";
    return this.repeatShape(layer, sh, element, t, comp, x + w / 2, y + h / 2);
  }

  repeatShape(layer, sh, element, t, comp, cx, cy) {
    const repeat = sh.repeat;
    if (!repeat) return element;
    const count = clamp(Math.round(Number(repeat.count ?? 1)), 1, 200);
    if (count <= 1) return element;
    const parts = [];
    for (let i = 0; i < count; i++) {
      const dx = Number(repeat.offset?.[0] || 0) * i;
      const dy = Number(repeat.offset?.[1] || 0) * i;
      const rot = Number(repeat.rotation || 0) * i;
      const sx = 1 + (Number(repeat.scale?.[0] ?? 1) - 1) * i;
      const sy = 1 + (Number(repeat.scale?.[1] ?? 1) - 1) * i;
      const opacity = Math.pow(clamp(Number(this.sample(layer, "shape.repeat.opacity", t, comp) ?? repeat.opacity ?? 1), 0, 1), i);
      const transform = `translate(${round(cx + dx, 3)},${round(cy + dy, 3)}) rotate(${round(rot, 3)}) scale(${round(sx, 4)},${round(sy, 4)}) translate(${round(-cx, 3)},${round(-cy, 3)})`;
      parts.push(`<g transform="${transform}" opacity="${round(opacity, 4)}">${element}</g>`);
    }
    return parts.join("");
  }

  text(comp, layer, t, anchor) {
    const text = layer.text;
    const size = Number(this.sample(layer, "text.size", t, comp) ?? text.size);
    const tracking = Number(this.sample(layer, "text.letterSpacing", t, comp) ?? text.letterSpacing ?? 0);
    const lineHeight = Number(this.sample(layer, "text.lineHeight", t, comp) ?? text.lineHeight ?? 1.2);
    const maxWidth = text.maxWidth ? Number(this.sample(layer, "text.maxWidth", t, comp) ?? text.maxWidth) : null;

    if (text.path) return this.textOnPath(layer, t, comp, size, tracking);
    if (Array.isArray(text.animators) && text.animators.length) {
      return this.animatedText(layer, t, comp, anchor, size, tracking, lineHeight, maxWidth);
    }

    const lines = wrapText(text.value, maxWidth, size, text.weight, tracking);
    const blockH = (lines.length - 1) * size * lineHeight;
    const x = -anchor[0];
    const y = -anchor[1];
    let startY = 0;
    if (text.baseline === "top") startY = size / 2;
    else if (text.baseline === "bottom") startY = -blockH - size / 2;
    else startY = -blockH / 2;

    const anchorAttr = text.align === "left" ? "start" : text.align === "right" ? "end" : "middle";
    const filterAttr = this.textShadowFilter(text);
    const strokeAttrs = this.textStrokeAttrs(text);
    const tspans = lines
      .map((line, i) => `<tspan x="${round(x, 3)}"${i === 0 ? ` y="${round(y + startY, 3)}"` : ` dy="${round(size * lineHeight, 3)}"`}>${esc(line) || " "}</tspan>`)
      .join("");
    return (
      `<text font-family="${esc(text.font)}" font-size="${round(size, 3)}" font-weight="${esc(text.weight || "normal")}"` +
      ` font-style="${esc(text.style || "normal")}" fill="${text.color}" text-anchor="${anchorAttr}"` +
      ` dominant-baseline="central" letter-spacing="${round(tracking, 3)}"${strokeAttrs}${filterAttr}>` +
      tspans +
      `</text>`
    );
  }

  textShadowFilter(text) {
    if (!text.shadow) return "";
    const s = text.shadow;
    const id = this.nextId("textshadow");
    this.defs.push(
      `<filter id="${id}" x="-40%" y="-40%" width="180%" height="180%">` +
        `<feDropShadow dx="${s.dx}" dy="${s.dy}" stdDeviation="${s.blur}" flood-color="${s.color}" flood-opacity="${s.opacity}"/>` +
        `</filter>`,
    );
    return ` filter="url(#${id})"`;
  }

  textStrokeAttrs(text) {
    return text.stroke
      ? ` stroke="${text.stroke.color}" stroke-width="${text.stroke.width}" paint-order="stroke fill" stroke-linejoin="round"`
      : "";
  }

  textOnPath(layer, t, comp, size, tracking) {
    const text = layer.text;
    const id = this.nextId("textpath");
    this.defs.push(`<path id="${id}" d="${esc(text.path)}" fill="none"/>`);
    const offset = Number(this.sample(layer, "text.pathOffset", t, comp) ?? text.pathOffset ?? 0);
    const anchorAttr = text.align === "left" ? "start" : text.align === "right" ? "end" : "middle";
    const filterAttr = this.textShadowFilter(text);
    const strokeAttrs = this.textStrokeAttrs(text);
    const content = esc(String(text.value).replace(/\n/g, " "));
    return (
      `<text font-family="${esc(text.font)}" font-size="${round(size, 3)}" font-weight="${esc(text.weight || "normal")}"` +
      ` font-style="${esc(text.style || "normal")}" fill="${text.color}" text-anchor="${anchorAttr}"` +
      ` dominant-baseline="central" letter-spacing="${round(tracking, 3)}"${strokeAttrs}${filterAttr}>` +
      `<textPath href="#${id}" startOffset="${round(clamp(offset, -200, 200), 4)}%">${content}</textPath>` +
      `</text>`
    );
  }

  animatedText(layer, t, comp, anchor, size, tracking, lineHeight, maxWidth) {
    const text = layer.text;
    const lines = wrapText(text.value, maxWidth, size, text.weight, tracking);
    const records = [];
    let index = 0;
    for (let li = 0; li < lines.length; li++) {
      const chars = [...lines[li]];
      const advances = chars.map((ch) => estimateWidth(ch, size, text.weight, 0) + tracking);
      const width = advances.reduce((a, b) => a + b, 0);
      let start = -anchor[0];
      if (text.align === "center") start -= width / 2;
      else if (text.align === "right") start -= width;
      let cursor = 0;
      for (let ci = 0; ci < chars.length; ci++) {
        records.push({ ch: chars[ci], line: li, x: start + cursor, advance: advances[ci], index: index++ });
        cursor += advances[ci];
      }
    }

    const blockH = (lines.length - 1) * size * lineHeight;
    let startY = 0;
    if (text.baseline === "top") startY = size / 2;
    else if (text.baseline === "bottom") startY = -blockH - size / 2;
    else startY = -blockH / 2;
    const y0 = -anchor[1] + startY;

    const animators = text.animators.map((animator, i) => {
      const properties = { ...animator.properties };
      for (const key of ["position", "scale", "rotation", "opacity", "tracking", "blur"]) {
        const sampled = this.sample(layer, `text.animators[${i}].properties.${key}`, t, comp);
        if (sampled !== undefined) properties[key] = sampled;
      }
      return {
        ...animator,
        properties,
        range: {
          start: Number(this.sample(layer, `text.animators[${i}].range.start`, t, comp) ?? animator.range.start),
          end: Number(this.sample(layer, `text.animators[${i}].range.end`, t, comp) ?? animator.range.end),
          offset: Number(this.sample(layer, `text.animators[${i}].range.offset`, t, comp) ?? animator.range.offset),
          ease: animator.range.ease,
        },
      };
    });

    const groupInfo = new Map();
    const groupFor = (basedOn) => {
      if (groupInfo.has(basedOn)) return groupInfo.get(basedOn);
      let groups;
      if (basedOn === "lines") {
        groups = records.map((r) => r.line);
      } else if (basedOn === "words") {
        groups = [];
        let word = -1;
        let lastSpace = true;
        for (const r of records) {
          const space = /\s/.test(r.ch);
          if (!space && lastSpace) word++;
          groups.push(Math.max(0, word));
          lastSpace = space;
        }
      } else {
        groups = records.map((r) => r.index);
      }
      const total = Math.max(1, ...groups.map((g) => g + 1));
      const info = { groups, total };
      groupInfo.set(basedOn, info);
      return info;
    };

    const parts = [];
    for (const animator of animators) {
      const { groups, total } = groupFor(animator.basedOn);
      const ease = easingFor(animator.range.ease);
      const hold = /hold|step|none/i.test(String(animator.range.ease));
      animator.__weights = groups.map((g) => {
        const p = ((g + 0.5) / total) * 100;
        const a = animator.range.start + animator.range.offset;
        const b = animator.range.end;
        if (Math.abs(b - a) < 1e-9) return p >= a ? 1 : 0;
        let u = clamp((p - a) / (b - a), 0, 1);
        if (hold) return u >= 0.5 ? 1 : 0;
        return clamp(ease(u), 0, 1);
      });
    }

    const filterAttr = this.textShadowFilter(text);
    const strokeAttrs = this.textStrokeAttrs(text);
    parts.push(
      `<g font-family="${esc(text.font)}" font-size="${round(size, 3)}" font-weight="${esc(text.weight || "normal")}"` +
        ` font-style="${esc(text.style || "normal")}" dominant-baseline="central"${strokeAttrs}${filterAttr}>`,
    );

    for (let ri = 0; ri < records.length; ri++) {
      const r = records[ri];
      const state = { dx: 0, dy: 0, sx: 1, sy: 1, rotation: 0, opacity: 1, color: null, colorW: 0, tracking: 0, blur: 0 };
      for (const animator of animators) {
        const w = animator.__weights[ri];
        if (w <= 0) continue;
        const p = animator.properties;
        state.dx += Number(p.position[0] || 0) * w;
        state.dy += Number(p.position[1] || 0) * w;
        state.sx *= 1 + (Number(p.scale[0] ?? 1) - 1) * w;
        state.sy *= 1 + (Number(p.scale[1] ?? 1) - 1) * w;
        state.rotation += Number(p.rotation || 0) * w;
        state.opacity *= 1 + (Number(p.opacity ?? 1) - 1) * w;
        state.tracking += Number(p.tracking || 0) * w;
        state.blur += Number(p.blur || 0) * w;
        if (p.color) {
          state.color = p.color;
          state.colorW = Math.max(state.colorW, w);
        }
      }
      if (r.ch === " " && Math.abs(state.dx) < 1e-9 && Math.abs(state.dy) < 1e-9) continue;

      const x = r.x + state.dx;
      const y = y0 + r.line * size * lineHeight + state.dy;
      const cx = x + r.advance / 2;
      const cy = y;
      const transforms = [];
      if (Math.abs(state.rotation) > 1e-6 || Math.abs(state.sx - 1) > 1e-6 || Math.abs(state.sy - 1) > 1e-6) {
        transforms.push(`translate(${round(cx, 3)},${round(cy, 3)}) rotate(${round(state.rotation, 3)}) scale(${round(state.sx, 4)},${round(state.sy, 4)}) translate(${round(-cx, 3)},${round(-cy, 3)})`);
      }
      let fill = text.color;
      if (state.color) fill = mixColor(text.color, state.color, state.colorW);
      let blurAttr = "";
      if (state.blur > 0.05) {
        const id = this.nextId("textblur");
        this.defs.push(`<filter id="${id}" x="-40%" y="-40%" width="180%" height="180%"><feGaussianBlur stdDeviation="${round(state.blur, 3)}"/></filter>`);
        blurAttr = ` filter="url(#${id})"`;
      }
      const attrs = [
        `x="${round(x, 3)}"`,
        `y="${round(y, 3)}"`,
        `fill="${fill}"`,
        `opacity="${round(clamp(state.opacity, 0, 1), 4)}"`,
        transforms.length ? `transform="${transforms.join(" ")}"` : "",
        blurAttr,
      ].filter(Boolean).join(" ");
      parts.push(`<text ${attrs}>${esc(r.ch)}</text>`);
    }
    parts.push("</g>");
    return parts.join("");
  }

  image(comp, layer, t, anchor) {
    const media = layer.media;
    const w = Number(this.sample(layer, "media.width", t, comp) ?? media.width);
    const h = Number(this.sample(layer, "media.height", t, comp) ?? media.height);
    const abs = this.project.resolve(media.src);
    if (!fs.existsSync(abs)) throw new Error(`image not found: ${media.src} (layer "${layer.name}")`);
    const href = esc(imageDataUri(abs));
    const x = -anchor[0];
    const y = -anchor[1];
    const fit = media.fit || "contain";
    if (fit === "none") {
      const nw = Number(media.sourceWidth || w);
      const nh = Number(media.sourceHeight || h);
      return `<image href="${href}" x="${round(x, 3)}" y="${round(y, 3)}" width="${round(nw, 3)}" height="${round(nh, 3)}" preserveAspectRatio="none" />`;
    }
    const par = fit === "cover" ? "xMidYMid slice" : fit === "fill" ? "none" : "xMidYMid meet";
    return `<image href="${href}" x="${round(x, 3)}" y="${round(y, 3)}" width="${round(w, 3)}" height="${round(h, 3)}" preserveAspectRatio="${par}" />`;
  }

  video(comp, layer, t, anchor) {
    const media = layer.media;
    const key = assetKey(comp, layer);
    const asset = this.assets.get(key);
    if (!asset) throw new Error(`video layer "${layer.name}" has no prepared frames`);
    const local = t - Number(layer.start);
    const index = Math.floor(local * (this.fps || comp.fps) + 1e-6);
    const file = frameFile(asset, index);
    if (!fs.existsSync(file)) throw new Error(`missing video frame: ${file}`);
    const href = esc(dataUri(file));
    const w = Number(this.sample(layer, "media.width", t, comp) ?? media.width);
    const h = Number(this.sample(layer, "media.height", t, comp) ?? media.height);
    const x = -anchor[0];
    const y = -anchor[1];
    const fit = media.fit || "contain";
    if (fit === "none") {
      const nw = Number(media.sourceWidth || w);
      const nh = Number(media.sourceHeight || h);
      return `<image href="${href}" x="${round(x, 3)}" y="${round(y, 3)}" width="${round(nw, 3)}" height="${round(nh, 3)}" preserveAspectRatio="none" />`;
    }
    const par = fit === "cover" ? "xMidYMid slice" : fit === "fill" ? "none" : "xMidYMid meet";
    return `<image href="${href}" x="${round(x, 3)}" y="${round(y, 3)}" width="${round(w, 3)}" height="${round(h, 3)}" preserveAspectRatio="${par}" />`;
  }

  precomp(comp, layer, t, ctx, anchor) {
    const sub = resolveComp(this.project.data, layer.precomp.comp);
    const subT = Number(layer.in) + (t - Number(layer.start)) * Number(layer.speed);
    const clamped = clamp(subT, 0, sub.duration);
    const body = this.build(sub, clamped, ctx.depth + 1, [...ctx.stack, comp.id]);
    const x = -anchor[0];
    const y = -anchor[1];
    return `<g transform="translate(${round(x, 3)},${round(y, 3)})">${body}</g>`;
  }

  particles(comp, layer, t, anchor) {
    const p = layer.particles;
    if (!p) return "";
    const num = (key) => Number(this.sample(layer, `particles.${key}`, t, comp) ?? p[key]);
    const count = clamp(Math.round(num("count")), 1, 1000);
    const life = Math.max(0.001, num("life"));
    const baseSize = Math.max(0.01, num("size"));
    const variance = clamp(num("sizeVariance"), 0, 1);
    const baseOpacity = clamp(num("opacity"), 0, 1);
    const spread = (num("spread") * Math.PI) / 180;
    const jitter = num("jitter");
    const gravity = p.gravity || [0, 0];
    const emitter = p.emitter || [0, 0];
    const baseAngle = Math.atan2(p.velocity?.[1] ?? 0, p.velocity?.[0] ?? 0);
    const speed = Math.hypot(p.velocity?.[0] ?? 0, p.velocity?.[1] ?? 0);
    const colors = p.colors?.length ? p.colors : ["#66ccff"];
    const shape = p.shape || "circle";
    const spin = num("rotation");
    const ox = -anchor[0];
    const oy = -anchor[1];
    const clock = Math.max(0, t - Number(layer.start ?? 0));
    const out = [];
    for (let i = 0; i < count; i++) {
      const r = (k) => randomSeeded((p.seed ?? 1) + i * 131, k);
      const phase = r(1) * life;
      const age = (clock + phase) % life;
      const angle = baseAngle + (r(2) - 0.5) * 2 * spread;
      const v = speed * (0.55 + 0.9 * r(3));
      const px = ox + Number(emitter[0] || 0) + Math.cos(angle) * v * age + 0.5 * Number(gravity[0] || 0) * age * age + (r(4) - 0.5) * jitter;
      const py = oy + Number(emitter[1] || 0) + Math.sin(angle) * v * age + 0.5 * Number(gravity[1] || 0) * age * age + (r(5) - 0.5) * jitter;
      const size = baseSize * (1 - variance / 2 + variance * r(6));
      const fade = Math.min(1, age / (life * 0.12)) * Math.min(1, (life - age) / (life * 0.2));
      const opacity = baseOpacity * clamp(fade, 0, 1);
      if (opacity <= 0.002) continue;
      const color = colors[Math.floor(r(7) * colors.length) % colors.length];
      const rot = spin * (age / life) + r(8) * 360;
      let el;
      if (shape === "rect") {
        el = `<rect x="${round(-size / 2, 3)}" y="${round(-size / 2, 3)}" width="${round(size, 3)}" height="${round(size, 3)}" fill="${color}"/>`;
      } else if (shape === "ellipse") {
        el = `<ellipse rx="${round(size, 3)}" ry="${round(size * 0.6, 3)}" fill="${color}"/>`;
      } else if (shape === "star") {
        el = `<polygon points="${offsetPoints(starPoints(size, size, Math.max(3, Number(p.sides) || 5), Number(p.innerRadius ?? 0.45)), -size / 2, -size / 2)}" fill="${color}"/>`;
      } else {
        el = `<circle r="${round(size / 2, 3)}" fill="${color}"/>`;
      }
      out.push(
        `<g transform="translate(${round(px, 3)},${round(py, 3)})` + (Math.abs(rot) > 1e-6 ? ` rotate(${round(rot, 3)})` : "") + `" opacity="${round(opacity, 4)}">${el}</g>`,
      );
    }
    return out.join("");
  }

  effectFilter(effects, t, comp, layer, prefix) {
    const active = [];
    effects.forEach((fx, i) => {
      if (!fx || !fx.type || !EFFECTS[fx.type]) return;
      const copy = { ...EFFECTS[fx.type].params, ...fx };
      for (const [k, v] of Object.entries(copy)) {
        if (k === "type" || typeof v !== "number" || !layer) continue;
        copy[k] = Number(this.sample(layer, `effects[${i}].${k}`, t, comp) ?? v);
      }
      active.push(copy);
    });
    if (!active.length) return null;

    const colorEffects = active.filter((fx) => EFFECTS[fx.type].kind === "color");
    const spatial = active.filter((fx) => EFFECTS[fx.type].kind === "filter");
    if (!spatial.length) {
      const matrix = buildColorMatrix(colorEffects);
      if (isIdentity(matrix)) return null;
      const id = this.nextId(prefix);
      this.defs.push(`<filter id="${id}" x="-50%" y="-50%" width="200%" height="200%"><feColorMatrix type="matrix" values="${matrix.join(" ")}"/></filter>`);
      return id;
    }

    const id = this.nextId(prefix);
    const prims = [];
    let input = "SourceGraphic";
    let n = 0;
    const matrix = buildColorMatrix(colorEffects);
    if (!isIdentity(matrix)) {
      const out = `${prefix}c${n++}`;
      prims.push(`<feColorMatrix in="${input}" type="matrix" values="${matrix.join(" ")}" result="${out}"/>`);
      input = out;
    }
    for (const fx of spatial) {
      const out = `${prefix}p${n++}`;
      if (fx.type === "blur") {
        prims.push(`<feGaussianBlur in="${input}" stdDeviation="${Math.max(0, Number(fx.amount))}" result="${out}"/>`);
        input = out;
      } else if (fx.type === "shadow") {
        prims.push(
          `<feDropShadow in="${input}" dx="${fx.dx}" dy="${fx.dy}" stdDeviation="${Math.max(0, fx.blur)}" flood-color="${fx.color}" flood-opacity="${clamp(Number(fx.opacity), 0, 1)}" result="${out}"/>`,
        );
        input = out;
      } else if (fx.type === "glow") {
        const blur = `${out}_b`;
        const flood = `${out}_f`;
        const comp2 = `${out}_c`;
        prims.push(`<feGaussianBlur in="${input}" stdDeviation="${Math.max(0, Number(fx.radius))}" result="${blur}"/>`);
        prims.push(`<feFlood flood-color="${fx.color}" flood-opacity="${clamp(Number(fx.opacity ?? 1), 0, 1)}" result="${flood}"/>`);
        prims.push(`<feComposite in="${flood}" in2="${blur}" operator="in" result="${comp2}"/>`);
        prims.push(`<feMerge result="${out}"><feMergeNode in="${comp2}"/><feMergeNode in="${input}"/></feMerge>`);
        input = out;
      } else if (fx.type === "grain") {
        const noise = `${out}_n`;
        const gray = `${out}_g`;
        const alpha = `${out}_a`;
        prims.push(`<feTurbulence type="fractalNoise" baseFrequency="0.9" numOctaves="2" seed="${Math.floor(Number(fx.seed) || 1)}" result="${noise}"/>`);
        prims.push(`<feColorMatrix in="${noise}" type="saturate" values="0" result="${gray}"/>`);
        prims.push(`<feComponentTransfer in="${gray}" result="${alpha}"><feFuncA type="linear" slope="${clamp(Number(fx.amount), 0, 1)}"/></feComponentTransfer>`);
        prims.push(`<feBlend in="${input}" in2="${alpha}" mode="overlay" result="${out}"/>`);
        input = out;
      } else if (fx.type === "outline") {
        const grow = `${out}_g`;
        const flood = `${out}_f`;
        const merged = `${out}_m`;
        const width = Math.max(0, Number(fx.width ?? 3));
        prims.push(`<feMorphology in="${input}" operator="dilate" radius="${width}" result="${grow}"/>`);
        prims.push(`<feFlood flood-color="${fx.color || "#ffffff"}" flood-opacity="${clamp(Number(fx.opacity ?? 1), 0, 1)}" result="${flood}"/>`);
        prims.push(`<feComposite in="${flood}" in2="${grow}" operator="in" result="${out}_s"/>`);
        prims.push(`<feMerge result="${merged}"><feMergeNode in="${out}_s"/><feMergeNode in="${input}"/></feMerge>`);
        input = merged;
      } else if (fx.type === "innerShadow") {
        const inv = `${out}_i`;
        const blur = `${out}_b`;
        const flood = `${out}_f`;
        const comp2 = `${out}_c`;
        prims.push(`<feComponentTransfer in="${input}" result="${inv}"><feFuncA type="table" tableValues="1 0"/></feComponentTransfer>`);
        prims.push(`<feGaussianBlur in="${inv}" stdDeviation="${Math.max(0, Number(fx.blur ?? 5))}" result="${blur}"/>`);
        prims.push(`<feOffset in="${blur}" dx="${Number(fx.dx ?? 4)}" dy="${Number(fx.dy ?? 4)}" result="${out}_o"/>`);
        prims.push(`<feFlood flood-color="${fx.color || "#000000"}" flood-opacity="${clamp(Number(fx.opacity ?? 0.6), 0, 1)}" result="${flood}"/>`);
        prims.push(`<feComposite in="${flood}" in2="${out}_o" operator="in" result="${comp2}"/>`);
        prims.push(`<feMerge result="${out}"><feMergeNode in="${input}"/><feMergeNode in="${comp2}"/></feMerge>`);
        input = out;
      } else if (fx.type === "posterize") {
        const levels = Math.max(2, Math.round(Number(fx.levels ?? 6)));
        const step = 1 / (levels - 1);
        const table = Array.from({ length: levels }, (_, i) => round(i * step, 5)).join(" ");
        prims.push(
          `<feComponentTransfer in="${input}" result="${out}">` +
            `<feFuncR type="discrete" tableValues="${table}"/><feFuncG type="discrete" tableValues="${table}"/><feFuncB type="discrete" tableValues="${table}"/>` +
            `</feComponentTransfer>`,
        );
        input = out;
      }
    }
    this.defs.push(`<filter id="${id}" x="-50%" y="-50%" width="200%" height="200%">${prims.join("")}</filter>`);
    return id;
  }

  layerFilter(layer, t, comp) {
    if (!Array.isArray(layer.effects) || !layer.effects.length) return null;
    return this.effectFilter(layer.effects, t, comp, layer, "fx");
  }

  layerMasks(layer, t, comp) {
    if (!Array.isArray(layer.masks) || !layer.masks.length) return { mainMask: null, intersects: [] };
    const W = comp.width;
    const H = comp.height;
    const box = { x: -W, y: -H, width: W * 3, height: H * 3 };
    const mainShapes = [];
    const intersects = [];

    const maskGroup = (mask, index, color) => {
      const feather = Number(this.sample(layer, `masks[${index}].feather`, t, comp) ?? mask.feather ?? 0);
      const opacity = clamp(Number(this.sample(layer, `masks[${index}].opacity`, t, comp) ?? mask.opacity ?? 1), 0, 1);
      let shape = this.maskShape(layer, mask, index, t, comp, color);
      if (feather > 0) {
        const fid = this.nextId("maskblur");
        this.defs.push(`<filter id="${fid}" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="${feather}"/></filter>`);
        shape = `<g filter="url(#${fid})">${shape}</g>`;
      }
      return `<g opacity="${round(opacity, 4)}">${shape}</g>`;
    };

    const separateMask = (shapes, inverted) => {
      const id = this.nextId("mask");
      const bg = inverted ? "#ffffff" : "#000000";
      this.defs.push(
        `<mask id="${id}" maskUnits="userSpaceOnUse" x="${box.x}" y="${box.y}" width="${box.width}" height="${box.height}">` +
          `<rect x="${box.x}" y="${box.y}" width="${box.width}" height="${box.height}" fill="${bg}"/>` +
          shapes.join("") +
          `</mask>`,
      );
      return id;
    };

    layer.masks.forEach((mask, i) => {
      const inverted = mask.inverted === true;
      const mode = mask.mode || "add";
      if (mode === "intersect" || inverted) {
        const color = inverted ? "#000000" : "#ffffff";
        const id = separateMask([maskGroup(mask, i, color)], inverted);
        intersects.push(id);
      } else {
        mainShapes.push(maskGroup(mask, i, mode === "subtract" ? "#000000" : "#ffffff"));
      }
    });

    let mainMask = null;
    if (mainShapes.length) {
      mainMask = this.nextId("mask");
      this.defs.push(
        `<mask id="${mainMask}" maskUnits="userSpaceOnUse" x="${box.x}" y="${box.y}" width="${box.width}" height="${box.height}">` +
          `<rect x="${box.x}" y="${box.y}" width="${box.width}" height="${box.height}" fill="#000000"/>` +
          mainShapes.join("") +
          `</mask>`,
      );
    }
    return { mainMask, intersects };
  }

  maskShape(layer, mask, index, t, comp, color) {
    const w = Number(this.sample(layer, `masks[${index}].width`, t, comp) ?? mask.width);
    const h = Number(this.sample(layer, `masks[${index}].height`, t, comp) ?? mask.height);
    const offset = mask.offset || [0, 0];
    const x = -w / 2 + Number(offset[0] || 0);
    const y = -h / 2 + Number(offset[1] || 0);
    if (mask.kind === "rect") {
      return `<rect x="${round(x, 3)}" y="${round(y, 3)}" width="${round(w, 3)}" height="${round(h, 3)}" rx="${round(Number(mask.radius) || 0, 3)}" fill="${color}"/>`;
    }
    if (mask.kind === "ellipse") {
      return `<ellipse cx="${round(x + w / 2, 3)}" cy="${round(y + h / 2, 3)}" rx="${round(w / 2, 3)}" ry="${round(h / 2, 3)}" fill="${color}"/>`;
    }
    if (mask.kind === "path") {
      return `<path d="${esc(mask.path)}" fill="${color}" transform="translate(${round(x, 3)},${round(y, 3)}) scale(${round(w / 100, 6)},${round(h / 100, 6)})"/>`;
    }
    return "";
  }
}

function isIdentity(m) {
  const id = [1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0];
  return m.every((v, i) => Math.abs(v - id[i]) < 1e-9);
}

/* ---------------- drawing helpers ---------------- */

function regularPolygon(w, h, sides) {
  const cx = w / 2;
  const cy = h / 2;
  const pts = [];
  for (let i = 0; i < sides; i++) {
    const a = (i / sides) * Math.PI * 2 - Math.PI / 2;
    pts.push([cx + Math.cos(a) * cx, cy + Math.sin(a) * cy]);
  }
  return pts;
}

function starPoints(w, h, sides, inner) {
  const cx = w / 2;
  const cy = h / 2;
  const pts = [];
  for (let i = 0; i < sides * 2; i++) {
    const a = (i / (sides * 2)) * Math.PI * 2 - Math.PI / 2;
    const r = i % 2 === 0 ? 1 : clamp(inner, 0.05, 1);
    pts.push([cx + Math.cos(a) * cx * r, cy + Math.sin(a) * cy * r]);
  }
  return pts;
}

function offsetPoints(points, dx, dy) {
  return points.map(([x, y]) => `${round(x + dx, 3)},${round(y + dy, 3)}`).join(" ");
}

function wrapText(value, maxWidth, size, weight, tracking) {
  const raw = String(value ?? "").split("\n");
  if (!maxWidth) return raw;
  const lines = [];
  for (const para of raw) {
    const words = para.split(/\s+/).filter(Boolean);
    if (!words.length) {
      lines.push("");
      continue;
    }
    let line = words[0];
    for (let i = 1; i < words.length; i++) {
      const candidate = `${line} ${words[i]}`;
      if (estimateWidth(candidate, size, weight, tracking) <= maxWidth) line = candidate;
      else {
        lines.push(line);
        line = words[i];
      }
    }
    lines.push(line);
  }
  return lines;
}

export function estimateWidth(str, size, weight = "normal", tracking = 0) {
  let units = 0;
  for (const ch of String(str)) {
    if (ch === " ") units += 0.28;
    else if ("ilj|!.,;:'".includes(ch)) units += 0.28;
    else if ("mwMW".includes(ch)) units += 0.88;
    else if (ch === "r" || ch === "t" || ch === "f") units += 0.38;
    else if (/[A-Z]/.test(ch)) units += 0.66;
    else if (/[0-9]/.test(ch)) units += 0.56;
    else units += 0.54;
    units += Number(tracking) / size;
  }
  const bold = /bold|[6-9]00/.test(String(weight)) ? 1.04 : 1;
  return units * size * bold;
}

function mixColor(a, b, t) {
  const [r1, g1, b1] = hexRgb(a);
  const [r2, g2, b2] = hexRgb(b);
  const mix = (x, y) => Math.round(255 * clamp(x + (y - x) * clamp(t, 0, 1), 0, 1));
  const hex = (n) => n.toString(16).padStart(2, "0");
  return `#${hex(mix(r1, r2))}${hex(mix(g1, g2))}${hex(mix(b1, b2))}`;
}

function esc(s) {
  return String(s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

/* ---------------- embedded media ---------------- */

const imageUriCache = new Map();
const MIME_BY_EXT = {
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".gif": "image/gif",
  ".avif": "image/avif",
};

function dataUri(file) {
  const ext = path.extname(file).toLowerCase();
  const mime = MIME_BY_EXT[ext] || "application/octet-stream";
  return `data:${mime};base64,${fs.readFileSync(file).toString("base64")}`;
}

/** Still images repeat across frames, so keep their data URI. */
function imageDataUri(file) {
  const st = fs.statSync(file);
  const key = `${file}|${st.size}|${Math.round(st.mtimeMs)}`;
  const hit = imageUriCache.get(key);
  if (hit) return hit;
  const uri = dataUri(file);
  imageUriCache.clear();
  imageUriCache.set(key, uri);
  return uri;
}

/* ---------------- entry points ---------------- */

export function renderFrameSvg(project, comp, time, options = {}) {
  if (time < 0 || time > comp.duration + 1e-9) {
    throw new Error(`time ${time}s is outside the composition (0–${comp.duration}s)`);
  }
  const scene = new Scene(project, options.assets, options.frameIndex, options.fps);
  const body = scene.build(comp, time);
  const outW = options.width || comp.width;
  const outH = options.height || comp.height;
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"` +
    ` width="${outW}" height="${outH}" viewBox="0 0 ${comp.width} ${comp.height}">` +
    `<defs>${scene.defs.join("")}</defs>` +
    body +
    `</svg>`
  );
}
