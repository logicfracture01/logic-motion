import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { runOp, projectSummary } from "./ops.js";
import { LogicError, formatDuration, parseTime, bytes, round } from "./util.js";
import { c, banner, heading, table, kv, ok, info, warn, fail, progressBar, progressLine, clearProgress } from "./ui.js";

const VERSION = "0.2.0";

const HELP = `
${banner()}

  Motion graphics and video for AI agents. Compositions are plain JSON:
  keyframes, expressions, masks, track mattes, blend modes, effects and audio,
  rendered by SVG + ffmpeg. Non-destructive: sources are never modified.

${c.bold("START")}
  lm init [dir]                 Create a project (default: current directory)
      --name "My film"          Project name
      --size 1920x1080          Frame size
      --fps 30                  Frame rate
      --duration 10             Composition length in seconds
  lm info                       Show the project and its compositions

${c.bold("COMPOSITIONS")}
  lm comp ls
  lm comp add <id> [name]       --size WxH --fps N --duration S --bg "#101018"
  lm comp set <id>              --size --fps --duration --bg --name
  lm comp rm <id>

${c.bold("LAYERS")}
  lm layer add <type> [name]    type: solid shape text image video precomp audio
                                      null adjustment camera particles
                                e.g. lm layer add text Title --text "Hello"
      --comp main               Composition (default: first)
      --at 2 --duration 3       Start on the timeline and length
      --position 960,540        Position of the anchor
      --anchor x,y --scale x,y --rotation deg --opacity 0..1
      --z 0                     Depth for 2.5D camera order and depth of field
      --blend multiply          Blend mode
      --parent <layer>          Inherit another layer's transform
      --in 4 --speed 0.5        Source in-point and speed (video/audio/precomp)
      --guide --solo            Guide layer / solo this layer
      --posterize 12            Quantise this layer to 12 fps
      --motion-blur             Sub-frame motion blur (--mb-samples 5 --mb-shutter 0.5)

    text:    --text "Hello" --font Arvo --font-size 120 --color "#fff"
             --align center|left|right --baseline middle|top|bottom
             --weight bold --line-height 1.2 --tracking 2 --max-width 900
             --text-path "M0 100 Q200 0 400 100" --path-offset 5
             --animators '[{"basedOn":"characters","range":{"start":0,"end":60},
                            "properties":{"position":[0,-30],"opacity":0.1}}]'
    shape:   --kind rect|ellipse|polygon|star|line|path
             --width 400 --height 200 --radius 20 --sides 6 --inner 0.5
             --fill "#ff3366" or a gradient JSON --stroke "#fff" --stroke-width 4
             --points "[[0,0],[100,0],[50,80]]" --path "M0 50 ..."
             --trim 0,100       Trim paths / draw-on (start,end[,offset])
             --repeat 6         Shape repeater count, or JSON {count,offset,...}
    solid:   --width 1920 --height 1080 --color "#101018" --radius 0
    image:   --src logo.png --fit contain|cover|fill|none --width 400 --height 300
    video:   --src clip.mp4 --fit cover --in 2 --duration 5 --volume 0.8
    precomp: --precomp intro --speed 1
    audio:   --src music.mp3 --volume 0.7 --fade-in 1 --fade-out 2
    camera:  --zoom 1000 --focus 1000 --aperture 0 --z 1000
    particles: --count 120 --life 2 --velocity 0,-120 --spread 30 --gravity 0,0
             --emitter 0,0 --jitter 4 --particle-size 4 --particle-color "#6cf"
             --particle-shape circle|ellipse|rect|star --colors '["#6cf","#fc6"]'
    adjustment: effects on this layer grade everything below it
    null:    transform-only control layer (parent other layers to it)

  lm layer ls                   List layers
  lm layer get <layer>          Full layer JSON
  lm layer set <layer> <prop> <value>
  lm layer mv <from> <to>       Reorder (1-based)
  lm layer dup <layer>
  lm layer rm <layer>

${c.bold("ANIMATION")}
  lm key set <layer> <prop> <time> <value> [--ease easeOut]
  lm key rm <layer> <prop> [time]
  lm key ls <layer>
  lm expr set <layer> <prop> "<javascript>"
  lm expr rm <layer> <prop>

  Properties: transform.position, transform.rotation, transform.opacity,
  transform.scale, transform.anchor, transform.z, text.size, shape.width,
  shape.trim.end, effects[0].amount, masks[0].feather, audio.volume ...
  Expression variables: t, lt, value, sin, wiggle, lerp, clamp, marker,
  compLayer(), thisComp, thisLayer...

${c.bold("LOOKS")}
  lm effect add <layer> <type> --params '{"radius":10}'   (or --param radius=10)
      blur shadow glow brightness contrast saturation hue grayscale sepia invert tint grain
      outline innerShadow posterize
  lm effect rm <layer> <index|type>
  lm mask add <layer> --kind ellipse --width 600 --height 600 --feather 40
      --mode add|subtract|intersect --inverted
  lm mask rm <layer> <index>
  lm marker add <time> --name "Beat" [--layer <layer>] [--duration 0.5]
  lm marker ls [--layer <layer>]
  lm marker rm <index|name> [--layer <layer>]

${c.bold("OUTPUT")}
  lm render [comp] -o out.mp4  --scale 1 --crf 20 --preset veryfast
      --encoder libx264 --jobs 4 --fps 30 --no-audio --normalize
  lm preview [comp]            Fast half-size preview
  lm still [comp] --at 1.5 -o frame.png --scale 1
  lm undo                      Step back one edit
  lm validate                  Check project.json

${c.bold("AGENTS")}
  lm schema [--json]            Machine-readable format reference
  lm examples                   Ready-to-run example scripts
  lm fonts                      Installed font families
  lm doctor                     Check ffmpeg, rsvg and fonts
  lm mcp                        Start the MCP server (stdio)
  lm batch <file|-> [--json]    Apply many operations from JSON

${c.bold("GLOBAL")}
  --project <dir|file>          Use a project outside the current directory
  --json                        Machine-readable output on stdout
  --quiet                       No progress or log lines

${c.gray("Times: 90, 1.5, 90s, 1m30s, 2:10, 00:02:10.5")}
${c.gray("Docs: lm schema --json  ·  Start an MCP server for agents: lm mcp")}
`;

export async function main(argv) {
  const { globals, rest } = extractGlobals(argv);
  const [command, ...args] = rest;

  if (!command || command === "help" || command === "--help" || command === "-h") {
    process.stdout.write(HELP);
    return;
  }
  if (command === "--version" || command === "-v" || command === "version") {
    process.stdout.write(`logic-motion ${VERSION}\n`);
    return;
  }

  const ctx = {
    cwd: process.cwd(),
    projectPath: globals.project,
    json: globals.json,
    quiet: globals.quiet,
    onProgress: makeProgress(globals),
    onLog: (m) => log(m, globals),
  };

  try {
    if (command === "mcp") {
      const { startMcpServer } = await import("./mcp.js");
      await startMcpServer({ cwd: ctx.cwd, projectPath: globals.project, json: false });
      return;
    }

    const { op, params } = route(command, args);
    const result = await runOp(op, params, ctx);
    if (globals.json) {
      process.stdout.write(JSON.stringify(result, null, 2) + "\n");
    } else {
      clearProgress();
      printResult(op, result, globals);
    }
  } catch (e) {
    clearProgress();
    if (globals.json) {
      process.stdout.write(JSON.stringify({ ok: false, error: e.message, exitCode: e.exitCode ?? 1 }, null, 2) + "\n");
      process.exitCode = e.exitCode ?? 1;
      return;
    }
    throw e;
  }
}

/* ------------------------------------------------------------------ */
/*  globals & flags                                                    */
/* ------------------------------------------------------------------ */

function extractGlobals(argv) {
  const globals = { project: null, json: false, quiet: false };
  const rest = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--json") globals.json = true;
    else if (a === "--quiet" || a === "-q") globals.quiet = true;
    else if (a === "--project") globals.project = argv[++i];
    else if (a.startsWith("--project=")) globals.project = a.slice(10);
    else rest.push(a);
  }
  return { globals, rest };
}

function makeProgress(globals) {
  let last = -1;
  const tty = process.stderr.isTTY;
  return ({ percent }) => {
    if (globals.quiet) return;
    const p = Math.floor(percent);
    if (tty) {
      progressLine(`${progressBar(percent)}`);
    } else if (p >= last + 10 || p === 100) {
      last = p;
      process.stderr.write(`  render ${String(p).padStart(3)}%\n`);
    }
  };
}

function log(message, globals) {
  if (globals.quiet) return;
  process.stderr.write(`${info(message)}\n`);
}

function parseArgs(argv, spec, shorts = {}) {
  const flags = {};
  const pos = [];
  for (let i = 0; i < argv.length; i++) {
    let a = argv[i];
    if (a === "--") {
      pos.push(...argv.slice(i + 1));
      break;
    }
    if (a.startsWith("--")) {
      let key = a.slice(2);
      let inline;
      const eq = key.indexOf("=");
      if (eq !== -1) {
        inline = key.slice(eq + 1);
        key = key.slice(0, eq);
      }
      if (key.startsWith("no-") && (spec[key.slice(3)] === "bool" || spec[key] === undefined)) {
        const real = key.slice(3);
        if (spec[real] === "bool") {
          flags[real] = false;
          continue;
        }
      }
      const type = spec[key];
      if (type === undefined) throw new LogicError(`unknown option --${key}`);
      if (type === "bool") {
        flags[key] = inline === undefined ? true : !/^(false|0|no)$/i.test(inline);
      } else if (type === "param") {
        const val = inline ?? argv[++i];
        if (val === undefined) throw new LogicError(`--${key} needs key=value`);
        const at = val.indexOf("=");
        if (at === -1) throw new LogicError(`--${key} needs key=value (got "${val}")`);
        flags.params = flags.params || {};
        flags.params[val.slice(0, at)] = coerce(val.slice(at + 1));
      } else if (type === "list") {
        const val = inline ?? argv[++i];
        (flags[key] = flags[key] || []).push(val);
      } else {
        const val = inline ?? argv[++i];
        if (val === undefined) throw new LogicError(`--${key} needs a value`);
        flags[key] = convert(type, val);
      }
    } else if (a.startsWith("-") && a.length > 1 && !/^-\d/.test(a)) {
      const ch = a.slice(1);
      const key = shorts[ch];
      if (!key) throw new LogicError(`unknown option -${ch}`);
      const type = spec[key];
      if (type === "bool") flags[key] = true;
      else {
        const val = argv[++i];
        if (val === undefined) throw new LogicError(`-${ch} needs a value`);
        flags[key] = convert(type, val);
      }
    } else {
      pos.push(a);
    }
  }
  for (const [k, v] of Object.entries(flags)) {
    if (v === undefined) delete flags[k];
  }
  return { flags, pos };
}

function convert(type, val) {
  if (type === "number") {
    const n = Number(val);
    if (!Number.isFinite(n)) throw new LogicError(`expected a number, got "${val}"`);
    return n;
  }
  if (type === "time") return parseTime(val);
  if (type === "json") {
    try {
      return JSON.parse(val);
    } catch (e) {
      throw new LogicError(`invalid JSON: ${e.message}`);
    }
  }
  return val;
}

function coerce(val) {
  if (/^-?\d+(\.\d+)?$/.test(val)) return Number(val);
  if (/^(true|false)$/i.test(val)) return /^true$/i.test(val);
  if (val.startsWith("[") || val.startsWith("{")) {
    try {
      return JSON.parse(val);
    } catch {}
  }
  return val;
}

/* ------------------------------------------------------------------ */
/*  routing                                                            */
/* ------------------------------------------------------------------ */

function route(command, args) {
  const sub = args[0];

  switch (command) {
    case "init":
    case "new":
      return init(args);
    case "info":
    case "inspect":
      return { op: "project.info", params: {} };
    case "project":
      return projectCommand(sub, args.slice(1));
    case "comp":
    case "composition":
      return compCommand(sub, args.slice(1));
    case "layer":
    case "layers":
      return layerCommand(sub, args.slice(1));
    case "ls":
      return { op: "layer.list", params: {} };
    case "key":
    case "keyframe":
      return keyCommand(sub, args.slice(1));
    case "expr":
    case "expression":
      return exprCommand(sub, args.slice(1));
    case "effect":
    case "fx":
      return effectCommand(sub, args.slice(1));
    case "mask":
      return maskCommand(sub, args.slice(1));
    case "marker":
      return markerCommand(sub, args.slice(1));
    case "render":
    case "export":
      return renderCommand(args);
    case "preview":
      return previewCommand(args);
    case "still":
    case "frame":
      return stillCommand(args);
    case "undo":
      return { op: "undo", params: {} };
    case "validate":
    case "check":
      return { op: "validate", params: {} };
    case "fonts":
      return fontsCommand(args);
    case "schema":
      return { op: "schema", params: {} };
    case "doctor":
      return { op: "doctor", params: {} };
    case "cache":
      return cacheCommand(sub, args.slice(1));
    case "batch":
    case "apply":
      return batchCommand(args);
    case "examples":
      return { op: "examples", params: {} };
    default:
      throw new LogicError(`unknown command "${command}". Run: lm help`);
  }
}

/* ------------------------------------------------------------------ */
/*  commands                                                           */
/* ------------------------------------------------------------------ */

function init(args) {
  const { flags, pos } = parseArgs(args, {
    name: "string",
    size: "string",
    width: "number",
    height: "number",
    fps: "number",
    duration: "time",
    bg: "string",
    background: "string",
  });
  const dir = pos[0] || ".";
  return {
    op: "project.create",
    params: {
      dir,
      name: flags.name,
      size: flags.size,
      width: flags.width,
      height: flags.height,
      fps: flags.fps,
      duration: flags.duration,
      background: flags.background ?? flags.bg,
    },
  };
}

function projectCommand(sub, args) {
  if (sub === "set") {
    const { flags } = parseArgs(args, { name: "string", jobs: "number", cache: "string" });
    return { op: "project.set", params: flags };
  }
  if (!sub || sub === "info" || sub === "ls") return { op: "project.info", params: {} };
  throw new LogicError(`unknown project command "${sub}". Try: lm project info | set`);
}

function compCommand(sub, args) {
  if (!sub || sub === "ls" || sub === "list") return { op: "comp.list", params: {} };
  if (sub === "add" || sub === "new") {
    const { flags, pos } = parseArgs(args, {
      name: "string", size: "string", width: "number", height: "number",
      fps: "number", duration: "time", bg: "string", background: "string",
    });
    return {
      op: "comp.add",
      params: {
        id: pos[0],
        name: flags.name || pos[1],
        size: flags.size,
        width: flags.width,
        height: flags.height,
        fps: flags.fps,
        duration: flags.duration,
        background: flags.background ?? flags.bg,
      },
    };
  }
  if (sub === "set") {
    const { flags, pos } = parseArgs(args, {
      name: "string", size: "string", width: "number", height: "number",
      fps: "number", duration: "time", bg: "string", background: "string",
      vignette: "json", grain: "json",
    });
    return {
      op: "comp.set",
      params: {
        comp: pos[0],
        name: flags.name,
        size: flags.size,
        width: flags.width,
        height: flags.height,
        fps: flags.fps,
        duration: flags.duration,
        background: flags.background ?? flags.bg,
        vignette: flags.vignette,
        grain: flags.grain,
      },
    };
  }
  if (sub === "rm" || sub === "remove") {
    const { pos } = parseArgs(args, {});
    return { op: "comp.remove", params: { comp: pos[0] } };
  }
  throw new LogicError(`unknown comp command "${sub}". Try: lm comp add | ls | set | rm`);
}

const LAYER_ADD_SPEC = {
  comp: "string", index: "number", name: "string", type: "string",
  at: "time", start: "time", duration: "time", in: "time", speed: "number",
  position: "string", anchor: "string", scale: "string", rotation: "number", opacity: "number",
  blend: "string", parent: "string", z: "number",
  guide: "bool", solo: "bool", posterize: "number", "motion-blur": "bool",
  "mb-shutter": "number", "mb-samples": "number", markers: "json",
  src: "string", fit: "string", width: "number", height: "number",
  text: "string", font: "string", size: "number", "font-size": "number", weight: "string", style: "string",
  color: "string", align: "string", baseline: "string", "line-height": "number",
  tracking: "number", "max-width": "number", shadow: "json", animators: "json",
  "text-path": "string", "path-offset": "number",
  kind: "string", shape: "string", sides: "number", inner: "number", "inner-radius": "number",
  points: "json", path: "string", fill: "string", stroke: "string", "stroke-width": "number",
  dash: "string", linecap: "string", offset: "string", radius: "number",
  trim: "string", repeat: "string",
  precomp: "string", volume: "number", "fade-in": "time", "fade-out": "time", mute: "bool",
  zoom: "number", focus: "number", aperture: "number",
  count: "number", life: "number", spread: "number", jitter: "number", seed: "number",
  velocity: "string", gravity: "string", emitter: "string",
  "particle-size": "number", "particle-color": "string", "particle-shape": "string",
  "size-variance": "number", colors: "json",
};

function layerCommand(sub, args) {
  if (!sub || sub === "ls" || sub === "list") {
    const { flags } = parseArgs(args, { comp: "string" });
    return { op: "layer.list", params: { comp: flags.comp } };
  }
  if (sub === "add" || sub === "new") {
    const { flags, pos } = parseArgs(args, LAYER_ADD_SPEC, { c: "comp", d: "duration" });
    const type = pos[0] || flags.type;
    if (!type) throw new LogicError("layer add needs a type: solid, shape, text, image, video, precomp or audio");
    const params = { ...flags, comp: flags.comp, type, name: flags.name || pos[1] };
    if (flags["font-size"] !== undefined) params.size = flags["font-size"];
    if (flags["line-height"] !== undefined) params.lineHeight = flags["line-height"];
    if (flags.tracking !== undefined) params.letterSpacing = flags.tracking;
    if (flags["max-width"] !== undefined) params.maxWidth = flags["max-width"];
    if (flags["stroke-width"] !== undefined) params.strokeWidth = flags["stroke-width"];
    if (flags["inner-radius"] !== undefined) params.innerRadius = flags["inner-radius"];
    if (flags["fade-in"] !== undefined) params.fadeIn = flags["fade-in"];
    if (flags["fade-out"] !== undefined) params.fadeOut = flags["fade-out"];
    if (flags.kind) params.shape = flags.kind;
    if (flags.shape && type === "shape") params.shape = flags.shape;
    if (flags.color) {
      if (type === "text") params.color = flags.color;
      else params.fill = flags.fill || flags.color;
    }
    if (flags.mute) params.audio = { enabled: false };
    if (flags.shadow !== undefined) params.shadow = flags.shadow;
    if (flags.posterize !== undefined) params.posterizeTime = flags.posterize;
    if (flags["text-path"] !== undefined) params.textPath = flags["text-path"];
    if (flags["path-offset"] !== undefined) params.pathOffset = flags["path-offset"];
    if (flags.animators !== undefined) params.animators = flags.animators;
    if (flags.markers !== undefined) params.markers = flags.markers;
    if (flags["motion-blur"]) {
      params.motionBlur = {
        shutter: flags["mb-shutter"] ?? 0.5,
        samples: flags["mb-samples"] ?? 5,
      };
    }
    if (flags.trim !== undefined) {
      const parts = String(flags.trim).split(/[,:]/).map((v) => Number(v.trim()));
      params.trim = { start: parts[0] ?? 0, end: parts[1] ?? 100, offset: parts[2] ?? 0 };
    }
    if (flags.repeat !== undefined) {
      const raw = flags.repeat.trim();
      if (/^-?\d+(\.\d+)?$/.test(raw)) params.repeat = { count: Number(raw) };
      else {
        try {
          params.repeat = JSON.parse(raw);
        } catch {
          throw new LogicError("--repeat needs a count or a JSON object");
        }
      }
    }
    if (type === "camera") {
      params.camera = {
        zoom: flags.zoom ?? 1000,
        focus: flags.focus ?? 1000,
        aperture: flags.aperture ?? 0,
      };
    }
    if (type === "particles") {
      params.particles = {
        count: flags.count,
        life: flags.life,
        spread: flags.spread,
        jitter: flags.jitter,
        seed: flags.seed,
        velocity: flags.velocity,
        gravity: flags.gravity,
        emitter: flags.emitter,
        size: flags["particle-size"],
        color: flags["particle-color"],
        colors: flags.colors,
        shape: flags["particle-shape"],
        sizeVariance: flags["size-variance"],
      };
    }
    return { op: "layer.add", params };
  }
  if (sub === "get") {
    const { flags, pos } = parseArgs(args, { comp: "string" });
    return { op: "layer.get", params: { comp: flags.comp, layer: pos[0] } };
  }
  if (sub === "set") {
    const { flags, pos } = parseArgs(args, { comp: "string", value: "string", values: "json" });
    return {
      op: "layer.set",
      params: {
        comp: flags.comp,
        layer: pos[0],
        property: pos[1],
        value: pos.slice(2).join(" ") || flags.value,
        values: flags.values,
      },
    };
  }
  if (sub === "rm" || sub === "remove") {
    const { flags, pos } = parseArgs(args, { comp: "string" });
    return { op: "layer.remove", params: { comp: flags.comp, layer: pos[0] } };
  }
  if (sub === "mv" || sub === "move") {
    const { flags, pos } = parseArgs(args, { comp: "string" });
    return { op: "layer.move", params: { comp: flags.comp, from: pos[0], to: pos[1] } };
  }
  if (sub === "dup" || sub === "duplicate") {
    const { flags, pos } = parseArgs(args, { comp: "string" });
    return { op: "layer.duplicate", params: { comp: flags.comp, layer: pos[0] } };
  }
  throw new LogicError(`unknown layer command "${sub}". Try: lm layer add | ls | get | set | mv | dup | rm`);
}

function keyCommand(sub, args) {
  const compSpec = { comp: "string" };
  if (!sub || sub === "ls" || sub === "list") {
    const { flags, pos } = parseArgs(args, compSpec);
    return { op: "keyframe.list", params: { comp: flags.comp, layer: pos[0] } };
  }
  if (sub === "set" || sub === "add") {
    const { flags, pos } = parseArgs(args, { ...compSpec, ease: "string" });
    return {
      op: "keyframe.set",
      params: { comp: flags.comp, layer: pos[0], property: pos[1], time: pos[2], value: pos.slice(3).join(" "), ease: flags.ease },
    };
  }
  if (sub === "rm" || sub === "remove") {
    const { flags, pos } = parseArgs(args, compSpec);
    return {
      op: "keyframe.remove",
      params: { comp: flags.comp, layer: pos[0], property: pos[1], time: pos[2] },
    };
  }
  throw new LogicError(`unknown key command "${sub}". Try: lm key set | ls | rm`);
}

function exprCommand(sub, args) {
  const compSpec = { comp: "string" };
  if (sub === "set" || sub === "add") {
    const { flags, pos } = parseArgs(args, compSpec);
    const expr = pos.slice(2).join(" ");
    if (!expr) throw new LogicError("expr set needs an expression string");
    return { op: "expression.set", params: { comp: flags.comp, layer: pos[0], property: pos[1], expression: expr } };
  }
  if (sub === "rm" || sub === "remove") {
    const { flags, pos } = parseArgs(args, compSpec);
    return { op: "expression.remove", params: { comp: flags.comp, layer: pos[0], property: pos[1] } };
  }
  throw new LogicError(`unknown expr command "${sub}". Try: lm expr set | rm`);
}

function effectCommand(sub, args) {
  const compSpec = { comp: "string" };
  if (sub === "add") {
    const { flags, pos } = parseArgs(args, { ...compSpec, param: "param", params: "json" });
    return {
      op: "effect.add",
      params: { comp: flags.comp, layer: pos[0], type: pos[1], params: flags.params, ...(flags.params || {}) },
    };
  }
  if (sub === "rm" || sub === "remove") {
    const { flags, pos } = parseArgs(args, compSpec);
    return { op: "effect.remove", params: { comp: flags.comp, layer: pos[0], index: pos[1], type: pos[1] } };
  }
  throw new LogicError(`unknown effect command "${sub}". Try: lm effect add | rm`);
}

function maskCommand(sub, args) {
  const compSpec = { comp: "string" };
  if (sub === "add") {
    const { flags, pos } = parseArgs(args, {
      ...compSpec, kind: "string", shape: "string", mode: "string",
      width: "number", height: "number", radius: "number", feather: "number",
      opacity: "number", invert: "bool", inverted: "bool", path: "string", offset: "string",
    });
    return {
      op: "mask.add",
      params: {
        comp: flags.comp,
        layer: pos[0],
        kind: flags.kind || flags.shape,
        mode: flags.mode,
        width: flags.width,
        height: flags.height,
        radius: flags.radius,
        feather: flags.feather,
        opacity: flags.opacity,
        inverted: flags.inverted ?? flags.invert,
        path: flags.path,
        offset: flags.offset,
      },
    };
  }
  if (sub === "rm" || sub === "remove") {
    const { flags, pos } = parseArgs(args, compSpec);
    return { op: "mask.remove", params: { comp: flags.comp, layer: pos[0], index: pos[1] } };
  }
  throw new LogicError(`unknown mask command "${sub}". Try: lm mask add | rm`);
}

function markerCommand(sub, args) {
  const spec = { comp: "string", layer: "string", name: "string", duration: "time", color: "string", index: "string" };
  if (!sub || sub === "ls" || sub === "list") {
    const { flags } = parseArgs(args, spec);
    return { op: "marker.list", params: { comp: flags.comp, layer: flags.layer } };
  }
  if (sub === "add" || sub === "set") {
    const { flags, pos } = parseArgs(args, spec);
    return {
      op: "marker.add",
      params: {
        comp: flags.comp,
        layer: flags.layer,
        time: pos[0] === undefined ? undefined : parseTime(pos[0]),
        name: flags.name,
        duration: flags.duration,
        color: flags.color,
      },
    };
  }
  if (sub === "rm" || sub === "remove") {
    const { flags, pos } = parseArgs(args, spec);
    return {
      op: "marker.remove",
      params: { comp: flags.comp, layer: flags.layer, index: pos[0] ?? flags.index },
    };
  }
  throw new LogicError(`unknown marker command "${sub}". Try: lm marker add | ls | rm`);
}

function renderCommand(args) {
  const { flags, pos } = parseArgs(args, {
    comp: "string", out: "string", o: "string", scale: "number", crf: "number",
    preset: "string", encoder: "string", jobs: "number", fps: "number",
    width: "number", height: "number", audio: "bool", normalize: "bool", bitrate: "string",
  }, { o: "out", c: "comp", j: "jobs" });
  return {
    op: "render",
    params: {
      comp: pos[0] || flags.comp,
      out: flags.out || flags.o,
      scale: flags.scale,
      crf: flags.crf,
      preset: flags.preset,
      encoder: flags.encoder,
      jobs: flags.jobs,
      fps: flags.fps,
      width: flags.width,
      height: flags.height,
      audio: flags.audio,
      normalize: flags.normalize,
      bitrate: flags.bitrate,
    },
  };
}

function previewCommand(args) {
  const { flags, pos } = parseArgs(args, { comp: "string", out: "string", o: "string", jobs: "number", audio: "bool" }, { o: "out" });
  return {
    op: "preview",
    params: { comp: pos[0] || flags.comp, out: flags.out || flags.o, jobs: flags.jobs, audio: flags.audio },
  };
}

function stillCommand(args) {
  const { flags, pos } = parseArgs(args, {
    comp: "string", at: "time", time: "time", out: "string", o: "string",
    scale: "number", width: "number", height: "number",
  }, { o: "out", c: "comp" });
  return {
    op: "still",
    params: {
      comp: pos[0] || flags.comp,
      at: flags.at ?? flags.time ?? 0,
      out: flags.out || flags.o,
      scale: flags.scale,
      width: flags.width,
      height: flags.height,
    },
  };
}

function fontsCommand(args) {
  const { flags } = parseArgs(args, { all: "bool", refresh: "bool" });
  return { op: "fonts", params: flags };
}

function cacheCommand(sub, args) {
  if (sub === "clear" || sub === "rm") return { op: "cache.clear", params: {} };
  throw new LogicError(`unknown cache command "${sub || ""}". Try: lm cache clear`);
}

function batchCommand(args) {
  const { flags, pos } = parseArgs(args, { file: "string" });
  const source = flags.file || pos[0];
  if (!source) throw new LogicError("batch needs a JSON file, - for stdin, or inline JSON");
  let raw;
  if (source === "-") raw = fs.readFileSync(0, "utf8");
  else if (source.trim().startsWith("{") || source.trim().startsWith("[")) raw = source;
  else raw = fs.readFileSync(path.resolve(source), "utf8");
  let data;
  try {
    data = JSON.parse(raw);
  } catch (e) {
    throw new LogicError(`batch file is not valid JSON: ${e.message}`);
  }
  const ops = Array.isArray(data) ? data : data.ops;
  if (!Array.isArray(ops)) throw new LogicError('batch JSON must be an array or {"ops": [...]}');
  return { op: "batch", params: { ops } };
}


/* ------------------------------------------------------------------ */
/*  human output                                                       */
/* ------------------------------------------------------------------ */

function printResult(op, result, globals = {}) {
  switch (op) {
    case "project.create": {
      console.log(ok(`created ${c.bold(result.name)}`));
      console.log(kv([
        ["project", result.file],
        ["comps", result.comps.map((x) => x.id).join(", ")],
        ["size", `${result.comps[0].width}x${result.comps[0].height} @ ${result.comps[0].fps}fps`],
        ["duration", `${result.comps[0].duration}s`],
      ]));
      console.log("");
      console.log(info(`add a layer:  ${c.cyan('lm layer add text Title --text "Hello" --font Arvo --size 120')}`));
      console.log(info(`see everything: ${c.cyan("lm info --json")}`));
      return;
    }
    case "project.info":
      printProject(result);
      return;
    case "project.set":
      console.log(ok(`updated ${result.name}`));
      printProject(result);
      return;
    case "comp.list":
      printComps(result);
      return;
    case "comp.add":
    case "comp.set": {
      console.log(ok(`composition ${c.bold(result.id)}`));
      console.log(kv([
        ["name", result.name],
        ["size", `${result.width}x${result.height} @ ${result.fps}fps`],
        ["duration", `${result.duration}s`],
        ["layers", String(result.layers.length)],
      ]));
      return;
    }
    case "comp.remove":
      console.log(ok(`removed composition ${result.removed}`));
      return;
    case "layer.add":
    case "layer.get":
    case "layer.duplicate":
      printLayer(result);
      return;
    case "layer.list":
      printLayers(result);
      return;
    case "layer.set":
      console.log(ok(`${result.layer} ${result.values ? "updated" : `${result.property} = ${JSON.stringify(result.value)}`}`));
      return;
    case "layer.remove":
      console.log(ok(`removed ${result.removed} (${result.layers} left)`));
      return;
    case "layer.move":
      console.log(ok(`layer order: ${result.join("  ")}`));
      return;
    case "keyframe.set":
      console.log(ok(`${result.layer} ${result.property} @ ${result.keyframe.t}s = ${JSON.stringify(result.keyframe.v)}${result.keyframe.ease ? ` (${result.keyframe.ease})` : ""}`));
      return;
    case "keyframe.remove":
      console.log(ok(`removed ${result.removed} keyframe(s) from ${result.property}`));
      return;
    case "keyframe.list":
      printKeyframes(result);
      return;
    case "expression.set":
      console.log(ok(`${result.layer} ${result.property} = ${result.expression}`));
      return;
    case "expression.remove":
      console.log(ok(`removed expression on ${result.removed}`));
      return;
    case "effect.add":
      console.log(ok(`added ${c.bold(result.type)} ${JSON.stringify(result)}`));
      return;
    case "effect.remove":
      console.log(ok(`removed ${result.removed} (${result.effects.join(", ") || "no effects left"})`));
      return;
    case "mask.add":
      console.log(ok(`added ${result.kind} mask (feather ${result.feather})`));
      return;
    case "mask.remove":
      console.log(ok("removed mask"));
      return;
    case "marker.add":
      console.log(ok(`marker ${c.bold(result.marker.name)} @ ${result.marker.time}s${result.marker.duration ? ` (${result.marker.duration}s)` : ""}`));
      return;
    case "marker.remove":
      console.log(ok(`removed marker ${result.removed.name} @ ${result.removed.time}s`));
      return;
    case "marker.list":
      if (!result.markers.length) console.log(warn("no markers"));
      else console.log(table(
        [{ header: "t" }, { header: "name" }, { header: "duration" }],
        result.markers.map((m) => [m.time, m.name, m.duration || "—"]),
      ));
      return;
    case "render":
      console.log("");
      console.log(ok(`rendered ${c.bold(result.out)}`));
      console.log(kv([
        ["size", `${result.width}x${result.height} @ ${result.fps}fps`],
        ["duration", formatDuration(result.duration)],
        ["frames", String(result.frames)],
        ["file", bytes(result.size)],
        ["audio", result.audio ? "yes" : "no"],
      ]));
      console.log("");
      console.log(`[${path.basename(result.out)}](${result.out})`);
      return;
    case "preview":
      console.log(ok(`preview: ${result.out}`));
      console.log(`![preview](${result.out})`);
      return;
    case "still":
      console.log(ok(`still: ${result.out}`));
      console.log(`![still](${result.out})`);
      return;
    case "undo":
      console.log(ok(`undid ${result.undone}`));
      return;
    case "validate":
      console.log(ok(`valid — ${result.comps} composition(s), ${result.layers} layer(s)`));
      return;
    case "fonts":
      printFonts(result);
      return;
    case "schema":
      printSchema();
      if (result.examplesDir) {
        console.log("");
        console.log(kv([["examples", result.examplesDir]]));
        console.log(result.examples.map((f) => `  ${f}`).join("\n"));
      }
      return;
    case "doctor":
      printDoctor(result);
      return;
    case "cache.clear":
      console.log(ok(`cleared ${result.removed.join(", ") || "nothing"}`));
      return;
    case "examples": {
      console.log(heading("examples"));
      console.log(kv([["folder", result.dir]]));
      if (!result.files.length) {
        console.log(warn("no examples installed"));
        return;
      }
      console.log("");
      for (const f of result.files) console.log(`  ${f}`);
      console.log("");
      console.log(info(`run one: ${c.cyan("node examples/make-demo.js")}`));
      return;
    }
    case "batch":
      console.log(ok(`ran ${result.results.length} operation(s)`));
      console.log(JSON.stringify(result.results.map((r) => summarizeAny(r)), null, 2));
      return;
    default:
      console.log(JSON.stringify(result, null, 2));
  }
}

function printProject(result) {
  console.log(heading(result.name));
  console.log(kv([
    ["file", result.file],
    ["comps", String(result.comps.length)],
    ["settings", JSON.stringify(result.settings || {})],
  ]));
  console.log("");
  printComps(result.comps);
}

function printComps(comps) {
  console.log(table(
    [
      { header: "id" }, { header: "name" }, { header: "size" }, { header: "fps" }, { header: "dur" }, { header: "layers" },
    ],
    comps.map((c) => [c.id, c.name, `${c.width}x${c.height}`, c.fps, `${c.duration}s`, c.layers]),
  ));
}

function printLayers(result) {
  if (!result.layers.length) {
    console.log(warn(`composition ${result.comp} is empty`));
    console.log(info(`add a layer: lm layer add shape --kind star --width 300 --fill "#ffcc00"`));
    return;
  }
  console.log(heading(`${result.comp}  ${c.gray(`· ${result.layers.length} layers`)}`));
  console.log(table(
    [
      { header: "#" }, { header: "id" }, { header: "type" }, { header: "name" },
      { header: "start" }, { header: "dur" }, { header: "details", max: 48 },
    ],
    result.layers.map((l) => {
      const bits = [];
      if (l.in) bits.push(`in ${formatDuration(l.in)}`);
      if (l.speed !== 1) bits.push(`${l.speed}x`);
      if (l.blend && l.blend !== "normal") bits.push(l.blend);
      if (l.effects?.length) bits.push(`${l.effects.length} fx`);
      if (l.masks?.length) bits.push(`${l.masks.length} mask`);
      if (Object.keys(l.keyframes || {}).length) bits.push(`${Object.keys(l.keyframes).length} kf`);
      if (Object.keys(l.expressions || {}).length) bits.push(`${Object.keys(l.expressions).length} expr`);
      if (l.text) bits.push(JSON.stringify(l.text.value).slice(0, 24));
      if (l.media) bits.push(path.basename(l.media.src));
      if (l.audio?.src) bits.push(path.basename(l.audio.src));
      if (l.camera) bits.push(`zoom ${l.camera.zoom}`);
      if (l.particles) bits.push(`${l.particles.count} particles`);
      if (l.transform?.z) bits.push(`z ${l.transform.z}`);
      if (l.guide) bits.push("guide");
      if (l.solo) bits.push("solo");
      if (l.motionBlur?.enabled) bits.push("motion blur");
      if (l.posterizeTime) bits.push(`${l.posterizeTime}fps`);
      if (l.markers?.length) bits.push(`${l.markers.length} marker`);
      return [l.number, l.id, l.type, l.name, formatDuration(l.start), formatDuration(l.duration), bits.join(", ")];
    }),
  ));
  console.log("");
  console.log(`  ${c.gray("total")} ${formatDuration(result.duration)}`);
}

function printLayer(layer) {
  console.log(ok(`${c.bold(layer.name)}  ${c.gray(layer.id)}`));
  console.log(kv([
    ["type", layer.type],
    ["timeline", `${formatDuration(layer.start)} → ${formatDuration(layer.start + layer.duration)}`],
    ["source", layer.in ? `in ${formatDuration(layer.in)}` : "from start"],
    ["speed", String(layer.speed)],
    ["position", (layer.transform?.position || []).join(", ")],
    ["scale", (layer.transform?.scale || []).join(", ")],
    ["rotation", String(layer.transform?.rotation ?? 0)],
    ["opacity", String(layer.transform?.opacity ?? 1)],
    ["depth", String(layer.transform?.z ?? 0)],
    ["blend", layer.blend || "normal"],
    ...(layer.camera ? [["camera", `zoom ${layer.camera.zoom}, focus ${layer.camera.focus}, aperture ${layer.camera.aperture}`]] : []),
    ...(layer.particles ? [["particles", `${layer.particles.count} × ${layer.particles.shape}, life ${layer.particles.life}s`]] : []),
    ...(layer.markers?.length ? [["markers", layer.markers.map((m) => `${m.time}s ${m.name}`).join(", ")]] : []),
    ...(layer.guide ? [["guide", "yes"]] : []),
    ...(layer.solo ? [["solo", "yes"]] : []),
    ...(layer.posterizeTime ? [["posterize", `${layer.posterizeTime} fps`]] : []),
    ...(layer.motionBlur?.enabled ? [["motion blur", `${layer.motionBlur.samples} samples, shutter ${layer.motionBlur.shutter}`]] : []),
    ["effects", (layer.effects || []).map((e) => e.type).join(", ") || "—"],
    ["masks", (layer.masks || []).length ? `${layer.masks.length}` : "—"],
    ["keyframes", Object.keys(layer.keyframes || {}).join(", ") || "—"],
    ["expressions", Object.keys(layer.expressions || {}).join(", ") || "—"],
  ]));
  console.log("");
  console.log(c.gray("  lm key set " + layer.id + " transform.rotation 0 -8 --ease easeOut"));
}

function printKeyframes(result) {
  const keys = Object.entries(result.keyframes || {});
  if (!keys.length && !Object.keys(result.expressions || {}).length) {
    console.log(warn("no keyframes or expressions"));
    return;
  }
  for (const [prop, list] of keys) {
    console.log(heading(prop));
    console.log(table(
      [{ header: "t" }, { header: "value" }, { header: "ease" }],
      list.map((k) => [k.t, JSON.stringify(k.v), k.ease || "linear"]),
    ));
  }
  const exprs = Object.entries(result.expressions || {});
  if (exprs.length) {
    console.log(heading("expressions"));
    console.log(table([{ header: "property" }, { header: "expression" }], exprs));
  }
}

function printFonts(result) {
  console.log(heading(`${result.count} font styles in ${result.families.length} families`));
  const cols = 3;
  const items = result.families;
  const width = Math.max(...items.map((s) => s.length), 0) + 3;
  for (let i = 0; i < items.length; i += cols) {
    console.log("  " + items.slice(i, i + cols).map((s) => s.padEnd(width)).join(""));
  }
  if (result.fonts) {
    console.log("");
    console.log(table([{ header: "family" }, { header: "style" }, { header: "file", max: 48 }], result.fonts.map((f) => [f.family, f.style, f.file])));
  } else {
    console.log("");
    console.log(c.gray("  lm fonts --all --json  lists every style and file"));
  }
  console.log(c.gray(`  scanned: ${result.dirs.join(", ")}`));
}

function printSchema() {
  console.log(heading("logic-motion schema"));
  console.log(`  ${c.gray("Full machine-readable schema:")} ${c.cyan("lm schema --json")}`);
  console.log("");
  console.log(kv([
    ["layers", "solid shape text image video precomp audio"],
    ["animate", "transform.*, text.size, shape.width, effects[n].*, masks[n].*, audio.volume"],
    ["keyframes", '{ "transform.rotation": [{"t":0,"v":-8,"ease":"easeOut"},{"t":1,"v":0}] }'],
    ["expressions", 't, lt, value, wiggle(2,10), clamp((t-0.3)/0.6,0,1)'],
    ["effects", "blur shadow glow brightness contrast saturation hue grayscale sepia invert tint grain"],
    ["mattes", '{ "matte": { "source": "<layer id>", "mode": "alpha" } }'],
    ["blends", "normal multiply screen overlay add darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity"],
  ]));
  console.log("");
  console.log(info("example project: lm examples  ·  lm schema --json > schema.json"));
}

function printDoctor(result) {
  console.log(heading("Environment"));
  console.log(kv([
    ["node", result.node],
    ["platform", result.platform],
    ["ffmpeg", result.ffmpeg || c.red("missing")],
    ["rsvg-convert", result.rsvg || c.red("missing")],
    ["status", result.ok ? c.green("ready") : c.red("missing tools")],
  ]));
  if (!result.ok) {
    console.log("");
    console.log(warn(`install: pkg install ffmpeg librsvg`));
    process.exitCode = 1;
  }
}

function summarizeAny(r) {
  if (!r || typeof r !== "object") return r;
  if (r.id) return { id: r.id, type: r.type || "layer", name: r.name };
  if (r.out) return { out: r.out, size: r.size, duration: r.duration };
  if (r.layer && r.property) {
    const out = { layer: r.layer, property: r.property };
    if (r.keyframe) out.keyframe = { t: r.keyframe.t, v: r.keyframe.v, ease: r.keyframe.ease };
    if (r.value !== undefined) out.value = r.value;
    if (r.expression !== undefined) out.expression = r.expression;
    if (r.removed !== undefined) out.removed = r.removed;
    return out;
  }
  if (r.type) return { type: r.type };
  if (r.removed !== undefined) return { removed: r.removed };
  return r;
}
