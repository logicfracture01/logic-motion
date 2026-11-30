import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { sampleProperty } from "./anim.js";
import { buildColorMatrix, EFFECTS } from "./effects.js";
import { clamp, normFill, round } from "./util.js";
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
    const env = {
      comp,
      fps: this.fps || comp.fps,
      w: comp.width,
      h: comp.height,
      index: this.frameIndex,
    };
    const v = sampleProperty(layer, prop, t, env);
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

    const worlds = this.worldMatrices(comp, t);

    for (const layer of comp.layers) {
      if (layer.enabled === false || layer.type === "audio") continue;
      if (matteSources.has(layer.id)) continue; // rendered only as a matte
      const svg = this.layer(comp, layer, t, depth, stack, worlds, false);
      if (svg) body.push(svg);
    }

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

  worldMatrices(comp, t) {
    const map = new Map();
    const computing = new Set();
    const byId = new Map(comp.layers.map((l) => [l.id, l]));

    const calc = (layer) => {
      if (map.has(layer.id)) return map.get(layer.id);
      if (computing.has(layer.id)) throw new Error(`parent cycle at layer ${layer.id}`);
      computing.add(layer.id);
      const position = this.sample(layer, "transform.position", t, comp) || [0, 0];
      const scale = this.sample(layer, "transform.scale", t, comp) || [1, 1];
      const rotation = this.sample(layer, "transform.rotation", t, comp) ?? 0;
      const local = matrixFor(position, scale, rotation);
      const parent = layer.parent ? byId.get(layer.parent) : null;
      const world = parent ? multiply(calc(parent), local) : local;
      computing.delete(layer.id);
      map.set(layer.id, world);
      return world;
    };
    for (const layer of comp.layers) calc(layer);
    return map;
  }

  layer(comp, layer, t, depth, stack, worlds, skipMatte) {
    const end = Number(layer.start) + Number(layer.duration);
    if (t < Number(layer.start) - 1e-9 || t > end + 1e-9) return "";

    const anchor = this.sample(layer, "transform.anchor", t, comp) || [0, 0];
    const opacity = clamp(Number(this.sample(layer, "transform.opacity", t, comp) ?? 1), 0, 1);
    if (opacity <= 0.0001) return "";

    const content = this.content(comp, layer, t, depth, stack, anchor);
    if (!content) return "";

    const world = worlds.get(layer.id) || IDENTITY;
    const filter = this.layerFilter(layer, t, comp);
    const { mainMask, intersects } = this.layerMasks(layer, t, comp);

    let inner = content;
    for (const id of intersects) inner = `<g mask="url(#${id})">${inner}</g>`;
    if (filter) inner = `<g filter="url(#${filter})">${inner}</g>`;
    if (mainMask) inner = `<g mask="url(#${mainMask})">${inner}</g>`;
    inner = `<g transform="${matrixAttr(world)}">${inner}</g>`;

    const blend = layer.blend && layer.blend !== "normal" ? ` style="mix-blend-mode:${layer.blend}"` : "";
    let out = `<g opacity="${round(opacity, 4)}"${blend}>${inner}</g>`;

    if (layer.matte?.source && !skipMatte) {
      const source = comp.layers.find((l) => l.id === layer.matte.source);
      if (source) {
        const matteSvg = this.layer(comp, source, t, depth, stack, worlds, true);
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

  content(comp, layer, t, depth, stack, anchor) {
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
        return this.precomp(comp, layer, t, depth, stack, anchor);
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
    const strokeAttrs = strokeWidth > 0 && stroke !== "none"
      ? ` stroke="${stroke}" stroke-width="${round(strokeWidth, 3)}"${sh.dash ? ` stroke-dasharray="${esc(String(sh.dash))}"` : ""} stroke-linecap="${sh.linecap || "round"}"`
      : "";

    if (sh.kind === "rect") {
      return `<rect x="${round(x, 3)}" y="${round(y, 3)}" width="${round(w, 3)}" height="${round(h, 3)}" rx="${round(radius, 3)}" fill="${fill}"${strokeAttrs} />`;
    }
    if (sh.kind === "ellipse") {
      return `<ellipse cx="${round(x + w / 2, 3)}" cy="${round(y + h / 2, 3)}" rx="${round(w / 2, 3)}" ry="${round(h / 2, 3)}" fill="${fill}"${strokeAttrs} />`;
    }
    if (sh.kind === "polygon") {
      const points = sh.points || regularPolygon(w, h, Math.max(3, Number(sh.sides) || 6));
      return `<polygon points="${offsetPoints(points, x, y)}" fill="${fill}"${strokeAttrs} />`;
    }
    if (sh.kind === "star") {
      const points = sh.points || starPoints(w, h, Math.max(3, Number(sh.sides) || 5), Number(sh.innerRadius ?? 0.5));
      return `<polygon points="${offsetPoints(points, x, y)}" fill="${fill}"${strokeAttrs} />`;
    }
    if (sh.kind === "line") {
      const points = sh.points || [[0, h / 2], [w, h / 2]];
      const [a, b] = points;
      return `<line x1="${round(x + a[0], 3)}" y1="${round(y + a[1], 3)}" x2="${round(x + b[0], 3)}" y2="${round(y + b[1], 3)}" stroke="${stroke === "none" ? fill : stroke}" stroke-width="${round(Math.max(strokeWidth, 1), 3)}"${sh.dash ? ` stroke-dasharray="${esc(String(sh.dash))}"` : ""} stroke-linecap="${sh.linecap || "round"}" />`;
    }
    if (sh.kind === "path") {
      const k = w / 100;
      const ky = h / 100;
      return `<g transform="translate(${round(x, 3)},${round(y, 3)}) scale(${round(k, 6)},${round(ky, 6)})"><path d="${esc(sh.path)}" fill="${fill}"${strokeAttrs} /></g>`;
    }
    return "";
  }

  text(comp, layer, t, anchor) {
    const text = layer.text;
    const size = Number(this.sample(layer, "text.size", t, comp) ?? text.size);
    const tracking = Number(this.sample(layer, "text.letterSpacing", t, comp) ?? text.letterSpacing ?? 0);
    const lineHeight = Number(this.sample(layer, "text.lineHeight", t, comp) ?? text.lineHeight ?? 1.2);
    const maxWidth = text.maxWidth ? Number(this.sample(layer, "text.maxWidth", t, comp) ?? text.maxWidth) : null;
    const lines = wrapText(text.value, maxWidth, size, text.weight, tracking);
    const blockH = (lines.length - 1) * size * lineHeight;
    const x = -anchor[0];
    const y = -anchor[1];
    let startY = 0;
    if (text.baseline === "top") startY = size / 2;
    else if (text.baseline === "bottom") startY = -blockH - size / 2;
    else startY = -blockH / 2;

    const anchorAttr = text.align === "left" ? "start" : text.align === "right" ? "end" : "middle";
    let filterAttr = "";
    if (text.shadow) {
      const s = text.shadow;
      const id = this.nextId("textshadow");
      this.defs.push(
        `<filter id="${id}" x="-40%" y="-40%" width="180%" height="180%">` +
          `<feDropShadow dx="${s.dx}" dy="${s.dy}" stdDeviation="${s.blur}" flood-color="${s.color}" flood-opacity="${s.opacity}"/>` +
          `</filter>`,
      );
      filterAttr = ` filter="url(#${id})"`;
    }
    const strokeAttrs = text.stroke
      ? ` stroke="${text.stroke.color}" stroke-width="${text.stroke.width}" paint-order="stroke fill" stroke-linejoin="round"`
      : "";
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

  image(comp, layer, t, anchor) {
    const media = layer.media;
    const w = Number(this.sample(layer, "media.width", t, comp) ?? media.width);
    const h = Number(this.sample(layer, "media.height", t, comp) ?? media.height);
    const abs = this.project.resolve(media.src);
    if (!fs.existsSync(abs)) throw new Error(`image not found: ${media.src} (layer "${layer.name}")`);
    const href = esc(pathToFileURL(abs).href);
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
    const w = Number(this.sample(layer, "media.width", t, comp) ?? media.width);
    const h = Number(this.sample(layer, "media.height", t, comp) ?? media.height);
    const x = -anchor[0];
    const y = -anchor[1];
    const fit = media.fit || "contain";
    if (fit === "none") {
      const nw = Number(media.sourceWidth || w);
      const nh = Number(media.sourceHeight || h);
      return `<image href="${esc(pathToFileURL(file).href)}" x="${round(x, 3)}" y="${round(y, 3)}" width="${round(nw, 3)}" height="${round(nh, 3)}" preserveAspectRatio="none" />`;
    }
    const par = fit === "cover" ? "xMidYMid slice" : fit === "fill" ? "none" : "xMidYMid meet";
    return `<image href="${esc(pathToFileURL(file).href)}" x="${round(x, 3)}" y="${round(y, 3)}" width="${round(w, 3)}" height="${round(h, 3)}" preserveAspectRatio="${par}" />`;
  }

  precomp(comp, layer, t, depth, stack, anchor) {
    const sub = resolveComp(this.project.data, layer.precomp.comp);
    const subT = Number(layer.in) + (t - Number(layer.start)) * Number(layer.speed);
    const clamped = clamp(subT, 0, sub.duration);
    const body = this.build(sub, clamped, depth + 1, [...stack, comp.id]);
    const x = -anchor[0];
    const y = -anchor[1];
    return `<g transform="translate(${round(x, 3)},${round(y, 3)})">${body}</g>`;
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
      this.defs.push(`<filter id="${id}" x="-10%" y="-10%" width="120%" height="120%"><feColorMatrix type="matrix" values="${matrix.join(" ")}"/></filter>`);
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

function esc(s) {
  return String(s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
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
