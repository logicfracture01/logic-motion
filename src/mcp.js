import readline from "node:readline";
import { runOp } from "./ops.js";
import { SCHEMA } from "./schema.js";
import { VERSION } from "./project.js";
import { LogicError } from "./util.js";
import path from "node:path";
import { findProjectFile } from "./project.js";

/* ------------------------------------------------------------------ */
/*  Tool catalogue                                                     */
/* ------------------------------------------------------------------ */

const str = (description) => ({ type: "string", description });
const num = (description) => ({ type: "number", description });
const bool = (description) => ({ type: "boolean", description });
const any = (description) => ({ description });
const arr = (description) => ({ type: "array", description });
const obj = (description) => ({ type: "object", description });

const TIME = "seconds; numbers, \"1.5\", \"2s\", \"1m30s\" or \"00:01:30\" are accepted";
const COMP = "composition id or name (default: first composition)";
const LAYER = "layer id, name, or 1-based layer number";
const PROP = "property path, e.g. transform.position, transform.rotation, text.size, shape.width, effects[0].amount, masks[0].feather";

const layerAddProps = {
  comp: str(COMP),
  type: {
    type: "string",
    enum: ["solid", "shape", "text", "image", "video", "precomp", "audio", "null", "adjustment", "camera", "particles"],
    description: "layer type",
  },
  name: str("layer name used to reference the layer"),
  index: num("1-based insertion index (default: on top)"),
  start: any(TIME),
  duration: any(TIME),
  in: any("source in-point for video/audio (seconds)"),
  speed: num("playback speed; 1 = normal, 0.5 = half speed"),
  position: any("[x, y] composition position of the anchor"),
  anchor: any("[x, y] anchor point in local pixels"),
  scale: any("[x, y] scale, 1 = original"),
  rotation: num("degrees, clockwise"),
  opacity: num("0..1"),
  blend: str("blend mode: normal, multiply, screen, overlay, add, darken, lighten, ..."),
  parent: str("layer id whose transform is inherited"),
  z: num("depth for 2.5D camera sorting/depth of field (0 = default plane)"),
  guide: bool("non-visible guide layer"),
  solo: bool("render only solo layers when any visual layer is solo"),
  posterizeTime: num("quantise this layer's time to N frames per second"),
  motionBlur: any("true or {shutter:0..2, samples:2..16} — sub-frame motion blur"),
  markers: arr("timeline markers [{time, name, duration, color}]"),
  src: str("media path (relative to project.json or absolute)"),
  fit: { type: "string", enum: ["contain", "cover", "fill", "none"], description: "media fit" },
  width: num("display width in pixels"),
  height: num("display height in pixels"),
  text: str("text content; \\n for line breaks"),
  font: str("font family, e.g. Arvo or Droid Sans"),
  size: num("font size in pixels"),
  weight: str("normal | bold | 100..900"),
  style: str("normal | italic"),
  color: str("text colour #rrggbb"),
  align: { type: "string", enum: ["left", "center", "right"], description: "text alignment" },
  baseline: { type: "string", enum: ["top", "middle", "bottom"], description: "text baseline" },
  lineHeight: num("line height as a multiple of font size"),
  letterSpacing: num("tracking in pixels"),
  maxWidth: num("wrap width in pixels"),
  stroke: any("text outline: {color, width}"),
  shadow: any("text shadow: {color, dx, dy, blur, opacity}"),
  textPath: str("SVG path data to lay the text along (text on path)"),
  pathOffset: num("percent along the path, 0..100"),
  animators: arr("per-character animators [{basedOn, range, properties}]"),
  shape: { type: "string", enum: ["rect", "ellipse", "polygon", "star", "line", "path"], description: "shape kind" },
  sides: num("polygon/star side count"),
  innerRadius: num("star inner radius 0..1"),
  points: any("[[x,y], ...] local points"),
  path: str("SVG path data designed in a 0..100 box"),
  fill: any("colour or gradient object; \"none\" for no fill"),
  strokeWidth: num("stroke width in pixels"),
  dash: str("stroke dasharray, e.g. \"12 6\""),
  linecap: str("butt | round | square"),
  offset: any("[x, y] offset from the anchor"),
  radius: num("corner radius"),
  trim: any("{start:0..100, end:0..100, offset} — trim paths / draw-on"),
  repeat: any("{count, offset:[x,y], rotation, scale:[x,y], opacity} — shape repeater"),
  camera: any("{zoom, focus, aperture} for camera layers"),
  particles: any("particle settings: {count, life, size, colors, velocity, spread, gravity, emitter, jitter, shape, seed}"),
  precomp: str("composition id rendered inside this layer"),
  volume: num("audio volume; 1 = unchanged"),
  fadeIn: any("audio fade-in seconds"),
  fadeOut: any("audio fade-out seconds"),
  audio: any("{enabled, volume, fadeIn, fadeOut}"),
};

function tool(name, op, description, properties = {}, required = []) {
  return {
    name,
    description,
    inputSchema: {
      type: "object",
      properties,
      required,
      additionalProperties: true,
    },
    _op: op,
  };
}

const TOOLS = [
  tool(
    "project_create",
    "project.create",
    "Create a new logic-motion project in a directory. Writes project.json with one composition.",
    {
      dir: str("directory for the project (default: server's working directory)"),
      name: str("project name"),
      size: str("frame size, e.g. 1920x1080 or 1080p"),
      width: num("frame width in pixels"),
      height: num("frame height in pixels"),
      fps: num("frame rate (default 30)"),
      duration: any("composition length in seconds"),
      background: str("background colour, e.g. #0b0b12"),
    },
  ),
  tool("project_info", "project.info", "Read the full project summary: settings and compositions."),
  tool(
    "comp_add",
    "comp.add",
    "Add a composition (like an After Effects composition) to the project.",
    {
      id: str("composition id matching [A-Za-z0-9_.-]+"),
      name: str("display name"),
      size: str("frame size, e.g. 1920x1080"),
      width: num("width in pixels"),
      height: num("height in pixels"),
      fps: num("frame rate"),
      duration: any("length in seconds"),
      background: str("background colour"),
    },
  ),
  tool("comp_list", "comp.list", "List compositions."),
  tool(
    "comp_set",
    "comp.set",
    "Change a composition's size, frame rate, duration, background or effect stack.",
    {
      comp: str(COMP),
      name: str("display name"),
      size: str("frame size, e.g. 1920x1080"),
      width: num("width in pixels"),
      height: num("height in pixels"),
      fps: num("frame rate"),
      duration: any("length in seconds"),
      background: str("background colour"),
      effects: arr("composition effects [{type, ...params}]"),
      vignette: any("true or {amount, color, start}"),
      grain: any("true or {amount, seed, scale}"),
      posterizeTime: num("quantise composition time to N frames per second"),
      markers: arr("timeline markers [{time, name, duration, color}]"),
    },
    [],
  ),
  tool("comp_remove", "comp.remove", "Remove a composition that is not used by a precomp layer.", { comp: str(COMP) }, ["comp"]),

  tool(
    "layer_add",
    "layer.add",
    "Add a layer. Types: solid, shape, text, image, video, precomp, audio, null, adjustment, camera, particles. " +
      "Positions and sizes are in composition pixels; time is in seconds. " +
      "Camera + transform.z gives 2.5D depth; adjustment layers grade everything below them.",
    layerAddProps,
    ["type"],
  ),
  tool("layer_list", "layer.list", "List layers in a composition (bottom-most first).", { comp: str(COMP) }),
  tool("layer_get", "layer.get", "Read one layer's full JSON.", { comp: str(COMP), layer: str(LAYER) }, ["layer"]),
  tool(
    "layer_set",
    "layer.set",
    "Set one property (property + value), or several at once (values object).",
    {
      comp: str(COMP),
      layer: str(LAYER),
      property: str(PROP),
      value: any("new value; numbers, [x,y], colours, booleans as needed"),
      values: obj("object of property -> value pairs"),
    },
    ["layer"],
  ),
  tool("layer_remove", "layer.remove", "Remove a layer.", { comp: str(COMP), layer: str(LAYER) }, ["layer"]),
  tool(
    "layer_move",
    "layer.move",
    "Reorder layers. from and to are 1-based layer numbers.",
    { comp: str(COMP), from: num("current 1-based position"), to: num("new 1-based position") },
    ["from", "to"],
  ),
  tool("layer_duplicate", "layer.duplicate", "Duplicate a layer, including its keyframes, expressions, effects and masks.", { comp: str(COMP), layer: str(LAYER) }, ["layer"]),

  tool(
    "marker_add",
    "marker.add",
    "Add a timeline marker to a composition, or to a layer when layer is given.",
    {
      comp: str(COMP),
      layer: str(LAYER),
      time: any(TIME),
      name: str("marker name"),
      duration: any("marker duration in seconds"),
      color: str("marker colour"),
    },
    ["time"],
  ),
  tool(
    "marker_remove",
    "marker.remove",
    "Remove a marker by 1-based index or name.",
    { comp: str(COMP), layer: str(LAYER), index: any("1-based index or marker name") },
    [],
  ),
  tool("marker_list", "marker.list", "List composition or layer markers.", { comp: str(COMP), layer: str(LAYER) }),

  tool(
    "keyframe_set",
    "keyframe.set",
    "Set a keyframe on an animatable property. Time is composition time in seconds. " +
      "Ease applies to the segment starting at this keyframe: linear, ease, easeIn, easeOut, easeInOut, expoOut, backOut, hold, or [x1,y1,x2,y2].",
    {
      comp: str(COMP),
      layer: str(LAYER),
      property: str(PROP),
      time: any(TIME),
      value: any("keyframe value"),
      ease: str("easing for the outgoing segment"),
    },
    ["layer", "property", "time", "value"],
  ),
  tool(
    "keyframe_remove",
    "keyframe.remove",
    "Remove keyframes for a property. Omit time to clear the whole property.",
    { comp: str(COMP), layer: str(LAYER), property: str(PROP), time: any("keyframe time; omit to remove all") },
    ["layer", "property"],
  ),
  tool("keyframe_list", "keyframe.list", "List a layer's keyframes and expressions.", { comp: str(COMP), layer: str(LAYER) }, ["layer"]),

  tool(
    "expression_set",
    "expression.set",
    "Attach a JavaScript expression to a property. Variables: t (composition seconds), lt (layer-local seconds), value, start, dur, speed, fps, w, h, index, layer, comp, thisComp, thisLayer, markers, marker. " +
      "Functions: wiggle, noise, lerp, clamp, smoothstep, linear, ease, loop, pingpong, valueAt, compLayer(id), marker.nearest(t), sin/cos/abs/min/max and Math. Example: \"clamp(t/0.6, 0, 1)\" for opacity.",
    { comp: str(COMP), layer: str(LAYER), property: str(PROP), expression: str("JavaScript expression") },
    ["layer", "property", "expression"],
  ),
  tool("expression_remove", "expression.remove", "Remove an expression from a property.", { comp: str(COMP), layer: str(LAYER), property: str(PROP) }, ["layer", "property"]),

  tool(
    "effect_add",
    "effect.add",
    "Add an effect to a layer. Effects: blur, shadow, glow, brightness, contrast, saturation, hue, grayscale, sepia, invert, tint, grain, outline, innerShadow, posterize. " +
      "Pass parameters in params, e.g. {amount: 12}.",
    {
      comp: str(COMP),
      layer: str(LAYER),
      type: str("effect type"),
      params: obj("effect parameters"),
    },
    ["layer", "type"],
  ),
  tool(
    "effect_remove",
    "effect.remove",
    "Remove an effect by 1-based index or by type.",
    { comp: str(COMP), layer: str(LAYER), index: num("1-based effect index"), type: str("effect type") },
    ["layer"],
  ),

  tool(
    "mask_add",
    "mask.add",
    "Add a mask to a layer. Masks are centred on the layer anchor and are in layer-local space.",
    {
      comp: str(COMP),
      layer: str(LAYER),
      kind: { type: "string", enum: ["rect", "ellipse", "path"], description: "mask shape" },
      mode: { type: "string", enum: ["add", "subtract", "intersect"], description: "how the mask combines" },
      width: num("mask width in pixels"),
      height: num("mask height in pixels"),
      radius: num("rect corner radius"),
      feather: num("edge blur in pixels (animatable)"),
      opacity: num("0..1 (animatable)"),
      inverted: bool("invert the mask"),
      path: str("SVG path data in a 0..100 box"),
      offset: any("[x, y] offset from the anchor"),
    },
    ["layer"],
  ),
  tool("mask_remove", "mask.remove", "Remove a mask by 1-based index.", { comp: str(COMP), layer: str(LAYER), index: num("1-based mask index") }, ["layer"]),

  tool(
    "render",
    "render",
    "Render a composition to a video file. This can take a while for long compositions. " +
      "Uses ffmpeg + librsvg. Audio layers are mixed automatically.",
    {
      comp: str(COMP),
      out: str("output file path (.mp4, .webm, .mov)"),
      width: num("output width"),
      height: num("output height"),
      scale: num("scale factor, e.g. 0.5 for a half-size preview"),
      fps: num("output frame rate"),
      crf: num("quality 0..51 for libx264; lower is better (default 20)"),
      preset: str("x264 preset: ultrafast..veryslow"),
      encoder: str("video encoder (default libx264)"),
      bitrate: str("bitrate for hardware encoders, e.g. 8M"),
      jobs: num("parallel frame workers"),
      audio: bool("false disables audio"),
      normalize: bool("loudness-normalise the audio mix"),
    },
    [],
  ),
  tool(
    "still",
    "still",
    "Render one frame to a PNG or JPEG.",
    {
      comp: str(COMP),
      at: any("composition time in seconds"),
      out: str("output image path (.png/.jpg)"),
      scale: num("scale factor"),
      width: num("output width"),
      height: num("output height"),
    },
    [],
  ),
  tool(
    "preview",
    "preview",
    "Render a fast half-size preview.",
    { comp: str(COMP), out: str("output path"), jobs: num("parallel frame workers"), audio: bool("include audio") },
    [],
  ),

  tool(
    "batch",
    "batch",
    "Apply many operations in order with one call. Each item: {op: \"layer.add\", ...args} or {op, args}. " +
      "Use this to build a whole composition efficiently.",
    { ops: arr("array of {op, ...args} operations") },
    ["ops"],
  ),
  tool("schema", "schema", "Return the full machine-readable logic-motion format reference."),
  tool("validate", "validate", "Validate project.json and report composition/layer counts."),
  tool("fonts", "fonts", "List installed font families available to text layers.", { all: bool("include every style and file"), refresh: bool("rescan the font cache") }),
  tool("doctor", "doctor", "Check that ffmpeg, ffprobe and rsvg-convert are available."),
  tool("undo", "undo", "Undo the most recent edit to the project."),
  tool("cache_clear", "cache.clear", "Delete cached frame, still and font-config data."),
];

const TOOL_BY_NAME = new Map(TOOLS.map((t) => [t.name, t]));

/* ------------------------------------------------------------------ */
/*  JSON-RPC plumbing                                                  */
/* ------------------------------------------------------------------ */

function write(message) {
  process.stdout.write(JSON.stringify(message) + "\n");
}

function sendResult(id, result) {
  if (id === undefined || id === null) return;
  write({ jsonrpc: "2.0", id, result });
}

function sendError(id, code, message, data) {
  if (id === undefined || id === null) return;
  const error = { code, message };
  if (data !== undefined) error.data = data;
  write({ jsonrpc: "2.0", id, error });
}

function sendNotification(method, params) {
  write({ jsonrpc: "2.0", method, params });
}

function textResult(value) {
  const text = typeof value === "string" ? value : JSON.stringify(value, null, 2);
  const result = { content: [{ type: "text", text }] };
  if (value && typeof value === "object") result.structuredContent = value;
  return result;
}

function errorResult(message) {
  return { content: [{ type: "text", text: `Error: ${message}` }], isError: true };
}

/* ------------------------------------------------------------------ */
/*  Server                                                             */
/* ------------------------------------------------------------------ */

export async function startMcpServer(options = {}) {
  const cwd = path.resolve(options.cwd || process.cwd());
  let projectPath = options.projectPath || null;
  let loggingLevel = "info";

  const resolveProjectPath = () => {
    if (projectPath) return projectPath;
    try {
      const found = findProjectFile(cwd, null);
      return found ? found : null;
    } catch {
      return null;
    }
  };

  const makeContext = (progressToken) => ({
    cwd,
    projectPath: resolveProjectPath(),
    onProgress: (p) => {
      if (progressToken === undefined) return;
      sendNotification("notifications/progress", {
        progressToken,
        progress: Math.round(Number(p.percent || 0) * 10) / 10,
        total: 100,
        message: p.total ? `frame ${p.frame}/${p.total}` : "rendering",
      });
    },
    onLog: (message) => {
      if (loggingLevel === "debug" || loggingLevel === "info") {
        sendNotification("notifications/message", { level: "info", logger: "logic-motion", data: String(message) });
      }
    },
  });

  async function callTool(name, args, progressToken) {
    const def = TOOL_BY_NAME.get(name);
    if (!def) throw new LogicError(`unknown tool "${name}"`);
    const op = def._op;
    if (op !== "project.create" && op !== "doctor" && op !== "fonts" && op !== "schema") {
      if (!resolveProjectPath()) {
        throw new LogicError("no project found. Call project_create first, or run the server inside a project directory.");
      }
    }
    const result = await runOp(op, args || {}, makeContext(progressToken));
    return result;
  }

  async function handleRequest(message) {
    const { id, method, params } = message;

    if (method === "initialize") {
      const requested = params?.protocolVersion;
      sendResult(id, {
        protocolVersion: typeof requested === "string" ? requested : "2024-11-05",
        capabilities: {
          tools: { listChanged: false },
          resources: { listChanged: false, subscribe: false },
          logging: {},
        },
        serverInfo: { name: "logic-motion", version: VERSION.toString() },
        instructions:
          "logic-motion builds motion graphics from plain JSON. Create a project, add layers " +
          "(solid, shape, text, image, video, precomp, audio), animate properties with keyframes or " +
          "expressions, add effects and masks, then call render or still. Time is in seconds.",
      });
      return;
    }

    if (method === "ping") {
      sendResult(id, {});
      return;
    }

    if (method === "tools/list") {
      sendResult(id, {
        tools: TOOLS.map(({ _op, ...rest }) => rest),
      });
      return;
    }

    if (method === "tools/call") {
      const name = params?.name;
      const args = params?.arguments || {};
      const progressToken = params?._meta?.progressToken;
      try {
        const value = await callTool(name, args, progressToken);
        sendResult(id, textResult(value));
      } catch (e) {
        sendResult(id, errorResult(e.message));
      }
      return;
    }

    if (method === "resources/list") {
      sendResult(id, {
        resources: [
          {
            uri: "logic-motion://schema",
            name: "logic-motion schema",
            description: "Machine-readable project format: layers, properties, effects, masks, expressions.",
            mimeType: "application/json",
          },
        ],
      });
      return;
    }

    if (method === "resources/read") {
      const uri = params?.uri;
      if (uri === "logic-motion://schema") {
        sendResult(id, {
          contents: [{ uri, mimeType: "application/json", text: JSON.stringify(SCHEMA, null, 2) }],
        });
        return;
      }
      sendError(id, -32602, `unknown resource ${uri}`);
      return;
    }

    if (method === "resources/templates/list") {
      sendResult(id, { resourceTemplates: [] });
      return;
    }

    if (method === "prompts/list") {
      sendResult(id, { prompts: [] });
      return;
    }

    if (method === "logging/setLevel") {
      const level = params?.level;
      if (typeof level === "string") loggingLevel = level;
      sendResult(id, {});
      return;
    }

    if (method === "completion/complete") {
      sendResult(id, { completion: { values: [], total: 0, hasMore: false } });
      return;
    }

    sendError(id, -32601, `method not found: ${method}`);
  }

  function handleNotification(message) {
    if (message.method === "notifications/cancelled") return;
  }

  process.stdout.on("error", () => {});

  const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity, terminal: false });
  let queue = Promise.resolve();
  let closed = false;

  const shutdown = () => {
    if (closed) return;
    closed = true;
    try {
      rl.close();
    } catch {}
    process.exit(0);
  };

  process.on("SIGINT", shutdown);
  process.on("SIGTERM", shutdown);
  process.stdin.on("end", () => {
    if (queue && typeof queue.finally === "function") {
      queue.finally(() => setImmediate(shutdown));
    } else {
      shutdown();
    }
  });

  rl.on("line", (line) => {
    const trimmed = line.replace(/^\uFEFF/, "").trim();
    if (!trimmed) return;
    let message;
    try {
      message = JSON.parse(trimmed);
    } catch (e) {
      sendError(null, -32700, `parse error: ${e.message}`);
      return;
    }
    if (!message || typeof message !== "object" || message.jsonrpc !== "2.0") {
      sendError(message?.id ?? null, -32600, "invalid JSON-RPC message");
      return;
    }
    if (typeof message.method !== "string") {
      if (message.id !== undefined && (message.result !== undefined || message.error !== undefined)) return;
      sendError(message.id ?? null, -32600, "invalid JSON-RPC request");
      return;
    }
    if (message.id === undefined) {
      handleNotification(message);
      return;
    }
    // Answer fast methods immediately so clients stay responsive during renders.
    if (["initialize", "ping", "tools/list"].includes(message.method)) {
      handleRequest(message).catch((e) => sendError(message.id, -32603, e.message));
      return;
    }
    queue = queue
      .then(() => handleRequest(message))
      .catch((e) => sendError(message.id, -32603, e?.message || String(e)));
  });

  rl.on("close", () => {
    queue.finally(() => setImmediate(shutdown));
  });

  await new Promise(() => {});
}

export { TOOLS };
