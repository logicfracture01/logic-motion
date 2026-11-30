# logic-motion

**Motion graphics and video for machines that think.**

[![CI](https://github.com/logicfracture01/logic-motion/actions/workflows/ci.yml/badge.svg)](https://github.com/logicfracture01/logic-motion/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-22cc88.svg)](LICENSE)

`logic-motion` is a CLI-first compositor built for LLMs and agents. A project is plain JSON: compositions, layers, keyframes, expressions, masks, track mattes, blend modes, effects and audio — plus 2.5D cameras, depth of field, adjustment layers, particles, text animators, text on paths, trim paths, shape repeaters, motion blur, posterize time and timeline markers. It renders frames with SVG (`rsvg-convert`) and encodes them with `ffmpeg`.

No npm dependencies. No GUI. No project file format you cannot read. Just JSON in, video out.

```bash
lm init --name "First Film" --size 1920x1080 --fps 30 --duration 6
lm layer add text Title --text "HELLO, AGENT" --font Arvo --size 180 --weight bold --position 960,540
lm key set Title transform.scale 0 0.6,0.6 --ease backOut
lm key set Title transform.scale 1 1,1        --ease easeOut
lm render -o film.mp4
```

```text
   JSON project ──► per-frame SVG ──► PNG (rsvg-convert) ──► H.264 (ffmpeg)
                        │                                      ▲
                        └── keyframes / expressions            │
   audio layers ──► ffmpeg filter graph ──► WAV ────────────────┘
```

- **After Effects-shaped model** — compositions, layer stack, precomps, parent transforms, blend modes, masks, track mattes, effects, keyframes, expressions, audio.
- **2.5D and motion tools** — camera layers with zoom/focus/aperture, depth sorting and depth of field; adjustment, null, guide and solo layers; motion blur, posterize time, particles, text animators and markers.
- **Agent-first** — `lm schema --json`, `lm batch`, stable layer ids, readable errors, and a built-in MCP server.
- **Non-destructive** — sources are never modified; every edit is snapshotted and `lm undo` steps back.
- **Local and small** — Node ≥18 plus `ffmpeg` and `rsvg-convert`. Zero npm dependencies.
- **Deterministic** — a frame is a pure function of the project and time.

> [!NOTE]
> This is an early `0.2` release. The format is versioned (`version: 1`) and will stay backwards-compatible within the 1.x line.

---

## Demo

[Watch the demo](examples/demo/demo.mp4) · [poster](examples/demo/frame-4.2s.png)

![logic-motion demo poster](examples/demo/frame-4.2s.png)

The demo is generated from scratch — shapes, gradients, masks, expressions, a precomp, film grain, vignette and a synthesized soundtrack:

```bash
npm run demo          # 640x360, quicker render
npm run demo:full     # 960x540
npm run demo:api      # library API example
```

---

## Requirements

| Tool | Why | Install |
| --- | --- | --- |
| Node.js ≥ 18 | runs the CLI | [nodejs.org](https://nodejs.org) |
| `ffmpeg` + `ffprobe` | encoding, probing, audio | `brew install ffmpeg` · `sudo apt install ffmpeg` · `pkg install ffmpeg` |
| `rsvg-convert` (librsvg) | SVG → PNG | `brew install librsvg` · `sudo apt install librsvg2-bin` · `pkg install librsvg` |

Check everything at once:

```bash
lm doctor
```

`ffmpeg` must include `libx264` and `aac` for MP4 output. Fonts come from the system; add your own with `LOGIC_MOTION_FONTS=/path/to/fonts`.

---

## Install

```bash
git clone https://github.com/logicfracture01/logic-motion.git
cd logic-motion
npm link            # installs the `lm` and `logic-motion` commands
lm doctor
```

Or run it without installing:

```bash
node /path/to/logic-motion/bin/logic-motion.js --help
```

---

## Quickstart

```bash
mkdir hello-film && cd hello-film

lm init --name "Hello Film" --size 1920x1080 --fps 30 --duration 6
lm info

# background
lm layer add solid BG --width 1920 --height 1080 --color "#0b0b12"

# a gradient card with rounded corners
lm layer add shape --name Card --kind rect --width 520 --height 300 --radius 32 \
  --fill '{"type":"linear","angle":35,"stops":[{"at":0,"color":"#ff3366"},{"at":1,"color":"#00ccff"}]}' \
  --position "960,540" --rotation -8

# animate it (composition time, in seconds)
lm key set Card transform.rotation 0 -8 --ease easeOut
lm key set Card transform.rotation 2 12 --ease easeInOut
lm key set Card transform.position 0 720,540
lm key set Card transform.position 2 1200,540 --ease easeInOut

# text on top, with an expression
lm layer add text Title --text "LOGIC MOTION" --font Arvo --size 160 \
  --weight bold --color "#ffffff" --tracking 2 --position 960,540
lm expr set Title transform.rotation "sin(t * 1.5) * 3"
lm expr set Title transform.opacity "clamp((t - 0.3) / 0.7, 0, 1)"
lm effect add Title shadow --params '{"dx":0,"dy":8,"blur":18,"opacity":0.7}'

# check a frame before committing to a full render
lm still --at 1.2 -o poster.png

lm render -o film.mp4 --crf 20 --jobs 3
lm layer ls
```

Times can be written as `1.5`, `1.5s`, `0.5m`, `1m30s`, `00:01:30.5`.

---

## How a project looks

`project.json` is the whole film. Nothing is hidden in a binary.

```json
{
  "version": 1,
  "name": "Hello Film",
  "settings": { "jobs": 0, "cache": ".logic-motion" },
  "comps": [
    {
      "id": "main",
      "name": "Main",
      "width": 1920,
      "height": 1080,
      "fps": 30,
      "duration": 6,
      "background": "#0b0b12",
      "layers": [
        {
          "id": "l_bg",
          "name": "BG",
          "type": "solid",
          "start": 0,
          "duration": 6,
          "solid": { "width": 1920, "height": 1080, "color": "#0b0b12", "radius": 0 },
          "transform": { "anchor": [0, 0], "position": [960, 540], "scale": [1, 1], "rotation": 0, "opacity": 1 }
        },
        {
          "id": "l_card",
          "name": "Card",
          "type": "shape",
          "start": 0,
          "duration": 6,
          "shape": {
            "kind": "rect", "width": 520, "height": 300, "radius": 32,
            "fill": { "type": "linear", "angle": 35, "stops": [
              { "at": 0, "color": "#ff3366" },
              { "at": 1, "color": "#00ccff" }
            ]}
          },
          "keyframes": {
            "transform.rotation": [
              { "t": 0, "v": -8, "ease": "easeOut" },
              { "t": 2, "v": 12, "ease": "easeInOut" }
            ],
            "transform.position": [
              { "t": 0, "v": [720, 540] },
              { "t": 2, "v": [1200, 540], "ease": "easeInOut" }
            ]
          },
          "effects": [{ "type": "glow", "radius": 20, "color": "#66ccff", "opacity": 0.7 }]
        }
      ]
    }
  ]
}
```

Read the full machine-readable reference with:

```bash
lm schema --json
```

See [docs/FORMAT.md](docs/FORMAT.md) for a guided tour.

---

## Layer types

| Type | What it is | Key fields |
| --- | --- | --- |
| `solid` | rectangle of colour | `solid.width`, `solid.height`, `solid.color`, `solid.radius` |
| `shape` | rect, ellipse, polygon, star, line, path | `shape.kind`, `width`, `height`, `fill`, `stroke`, `strokeWidth`, `dash`, `points`, `path` |
| `text` | single or multiline text | `text.value`, `font`, `size`, `weight`, `style`, `color`, `align`, `baseline`, `lineHeight`, `letterSpacing`, `maxWidth`, `stroke`, `shadow` |
| `image` | still image (`png/jpg/webp`) | `media.src`, `media.fit`, `media.width`, `media.height` |
| `video` | video, extracted frame-by-frame | `media.src`, `in`, `speed`, `duration`, `media.fit` |
| `precomp` | another composition rendered live inside this one | `precomp.comp`, `in`, `speed`, `duration` |
| `audio` | audio (or a video's audio track) | `audio.src`, `volume`, `fadeIn`, `fadeOut` |
| `null` | invisible transform rig other layers can parent to | `transform` |
| `adjustment` | applies its effects to every layer below it | `effects`, `transform.opacity` |
| `camera` | 2.5D camera with depth of field | `camera.zoom`, `camera.focus`, `camera.aperture`, `transform.z` |
| `particles` | deterministic particle emitter | `particles.count`, `life`, `size`, `velocity`, `spread`, `gravity`, `emitter`, `colors`, `shape` |

Common layer fields: `start`, `duration`, `in`, `speed`, `enabled`, `blend`, `parent`, `matte`, `transform {anchor, position, scale, rotation, opacity, z}`, `keyframes`, `expressions`, `effects`, `masks`, `guide`, `solo`, `posterizeTime`, `motionBlur`, `markers`.

- `start` and `duration` are in **composition time**.
- `in` is the **source in-point**. Keyframes are always composition time, not layer-local.
- `anchor` is both the pivot and the local origin: a layer rotates and scales around it.
- Parent transforms compose left-to-right and are resolved without cycles.
- `matte: { "source": "<layer id>", "mode": "alpha" | "luma" }` uses another layer as a track matte.

### Camera and depth (2.5D)

Give layers a `transform.z` and add one `camera` layer. Layers are sorted back-to-front by depth and projected through the camera:

```bash
lm layer add shape Back  --kind rect --width 300 --height 200 --fill "#ff3366" --z -200
lm layer add shape Front --kind rect --width 300 --height 200 --fill "#66ccff" --z 200
lm layer add camera Cam --zoom 900 --focus 850 --aperture 18 --position 960,540 --z 1000
lm key set Cam camera.zoom 0 1000 --ease easeOut
lm key set Cam camera.zoom 2 820
```

`zoom` is a focal length (1000 ≈ neutral), `focus` is the distance to the sharp plane and `aperture` controls how strongly out-of-focus layers blur. All three animate. `transform.z` also animates for fly-throughs.

### Adjustment, null, guide and solo layers

```bash
lm layer add adjustment Grade
lm effect add Grade brightness --param amount=1.15
lm layer add null Rig --position 960,540
lm layer set Card parent Rig
lm layer add shape Notes --guide            # never composited, still usable as a guide
lm layer add shape Hero --solo              # when solo is on, only solo layers render
```

An adjustment layer's effects and opacity wrap everything below it in the stack. Null layers are invisible transforms. Guide layers stay in the project and can parent/feed expressions but are not drawn.

### Text animators and text on a path

Per-character, per-word or per-line animators mimic After Effects range selectors:

```bash
lm layer add text Wave --text "WAVE" --size 96 --animators '[
  {"basedOn":"characters","range":{"start":0,"end":60,"ease":"easeOut"},
   "properties":{"position":[0,-40],"rotation":18,"opacity":0.1,"tracking":6,"blur":2}}
]'
lm key set Wave "text.animators[0].range.offset" 0 -20
lm key set Wave "text.animators[0].range.offset" 1 120
```

Lay text along any SVG path with `--text-path` (and animate `text.pathOffset`):

```bash
lm layer add text Arc --text "AROUND THE BEND" --size 30 --position 960,540 \
  --text-path "M 100 700 Q 960 200 1820 700" --path-offset 4
```

### Trim paths and shape repeaters

```bash
lm layer add shape Ring --kind ellipse --width 420 --height 420 \
  --stroke "#ffffff" --stroke-width 8 --trim 0,100
lm key set Ring shape.trim.end 0 0 --ease expoOut
lm key set Ring shape.trim.end 1.4 100

lm layer add shape Chips --kind rect --width 40 --height 40 --fill "#ffcc00" \
  --repeat '{"count":8,"offset":[44,0],"opacity":0.85}' --position 960,540
```

`trim` is `{start, end, offset}` in percent and is animatable (draw-on/off). `repeat` accepts `{count, offset, rotation, scale, opacity}` for repeated shape instances.

### Particles

```bash
lm layer add particles Sparks --count 120 --life 2 --velocity 0,-140 --spread 35 \
  --gravity 0,240 --emitter 0,40 --jitter 3 --particle-size 4 \
  --colors '["#ffcc00","#ff3366","#66ccff"]' --position 960,900
```

Particles are a pure function of time and `seed`, so they render deterministically across the frame pool. Shapes: `circle`, `ellipse`, `rect`, `star`.

### Time and motion effects

```bash
lm layer add shape Fast --kind star --width 120 --height 120 --z 100 \
  --motion-blur --mb-samples 6 --mb-shutter 0.6
lm layer add shape Steps --kind rect --width 200 --height 200 --posterize 10
```

`motionBlur` samples sub-frames across the shutter interval. `posterizeTime` quantises a layer (or `comp.posterizeTime` for the whole composition) to N frames per second for stop-motion looks. Both accept keyframed or expression-driven values where meaningful.

### Markers

```bash
lm marker add 2.5 --name "Beat"
lm marker add 0.5 --name "Layer hit" --layer Sparks
lm marker ls
```

Markers live on compositions or layers. Expressions can read them with `marker.nearest(t)`, `marker.before(t)`, `marker.after(t)`, `marker.at(t)` and `marker.named(name)`.

---

## Animation

Two mechanisms can drive any animatable property. Keyframes win over the static value; an expression then transforms the sampled value.

### Keyframes

```bash
lm key set Card transform.position 0 720,540 --ease easeOut
lm key set Card transform.position 2 1200,540 --ease easeInOut
lm key ls Card
lm key rm Card transform.position 2
```

Easings: `linear`, `ease`, `easeIn`, `easeOut`, `easeInOut`, `expoOut`, `backOut`, `hold`, or a cubic-bezier `[x1,y1,x2,y2]`. An easing applies to the segment that **starts** at that keyframe.

### Expressions

Expressions are JavaScript evaluated in a sandboxed scope (no `require`, no I/O). Only use projects you trust.

| Name | Meaning |
| --- | --- |
| `t`, `time` | composition time in seconds |
| `lt` | layer-local time (`t - start`) |
| `value` | the static or keyframed value being overridden |
| `start`, `dur`, `speed`, `fps`, `w`, `h`, `index`, `layer`, `comp` | context |
| `sin cos tan abs floor ceil round min max pow sqrt atan2 exp log` | maths |
| `lerp(a,b,t)`, `clamp(x,lo,hi)`, `smoothstep(a,b,x)` | interpolation |
| `linear(t,t0,t1,v0,v1)`, `ease(t,t0,t1,v0,v1,style)` | timed ramps |
| `loop(t,d)`, `pingpong(t,d)` | cyclic time |
| `wiggle(freq,amp,seed)`, `noise(x,seed)`, `random(seed,i)`, `seedRandom(seed)` | deterministic noise |
| `valueAt("property", time?)` | sample another property on the same layer |
| `compLayer(idOrName)`, `otherLayer(...)` | another layer in the composition |
| `thisComp`, `thisLayer` | the composition and current layer objects |
| `markers`, `marker` | markers for range selectors, hits and triggers |
| `deg(r)`, `rad(d)`, `PI`, `TAU`, `Math` | helpers |

```bash
lm expr set Title transform.rotation "t * 45"                    # spin
lm expr set Star  transform.position "[640 + cos(t*2)*220, 360 + sin(t*2)*160]"
lm expr set Card  transform.scale    "0.9 + wiggle(2, 0.05, 3)"
lm expr set Title transform.opacity  "clamp((t - 0.5) / 0.8, 0, 1)"
```

---

## Effects and masks

```bash
lm effect add Card glow --params '{"radius":24,"color":"#ff5a66","opacity":0.7}'
lm effect add Card brightness --param amount=1.2
lm effect rm  Card glow
```

| Effect | Params |
| --- | --- |
| `blur` | `amount` (px) |
| `shadow` | `dx`, `dy`, `blur`, `color`, `opacity` |
| `glow` | `radius`, `color`, `opacity` |
| `brightness` | `amount` (1 = normal) |
| `contrast` | `amount` (1 = normal) |
| `saturation` | `amount` (0 = grey, 1 = normal) |
| `hue` | `degrees` |
| `grayscale`, `sepia`, `invert` | `amount` 0..1 |
| `tint` | `color`, `amount` 0..1 |
| `grain` | `amount`, `seed` |
| `outline` | `width`, `color`, `opacity` |
| `innerShadow` | `dx`, `dy`, `blur`, `color`, `opacity` |
| `posterize` | `levels` |

Masks live in layer-local space, centred on the anchor:

```bash
lm mask add Title --kind rect --width 10 --height 160 --feather 16 --mode add
lm key set Title masks[0].width 0.2 10    --ease expoOut
lm key set Title masks[0].width 1.4 1200  --ease easeOut
lm mask add Card --kind ellipse --width 500 --height 500 --mode subtract
```

`mode` is `add`, `subtract` or `intersect`. `--inverted` flips a mask. Masks combine: adds build the mask, subtracts cut it, intersects nest inside it.

Composition-wide looks: `comp.vignette` and `comp.grain`, plus `comp.effects`.

---

## CLI

```text
lm init [dir]                  create a project
lm info                        project summary
lm comp add|ls|set|rm          compositions
lm layer add|ls|get|set|rm|mv|dup
lm key set|rm|ls               keyframes
lm expr set|rm                 expressions
lm effect add|rm               effects
lm mask add|rm                 masks
lm render [comp] -o out.mp4    render a video
lm preview [comp]              fast half-size preview
lm still [comp] --at 1.5       render one frame (png/jpg)
lm batch <file|->              apply many operations
lm undo                        step back one edit
lm validate                    check project.json
lm fonts [--all]               installed font families
lm doctor                      tool check
lm schema [--json]             machine-readable format
lm examples                    example files
lm mcp                         MCP server over stdio
```

Global flags: `--project <dir|file>`, `--json`, `--quiet`.

### Render options

```bash
lm render -o out.mp4 \
  --scale 1 --fps 30 --crf 20 --preset veryfast \
  --encoder libx264 --jobs 3 \
  --no-audio --normalize
```

- `--scale 0.5` renders half-size.
- `--encoder` accepts `libx264`, `libx265`, hardware encoders (`h264_mediacodec`, …), etc. MP4/H.264 is the tested path.
- Audio is mixed automatically from audio layers and video layers with sound.
- `settings.jobs` or `--jobs` sets parallel frame workers (`0` = auto).

### Batch (agent-friendly)

```bash
lm batch ops.json
lm batch - <<'JSON'
{"ops":[
  {"op":"layer.add","type":"shape","name":"Dot","shape":"ellipse","width":80,"height":80,"fill":"#ffcc00","position":[960,540]},
  {"op":"keyframe.set","layer":"Dot","property":"transform.scale","time":0,"value":[0.2,0.2],"ease":"expoOut"},
  {"op":"keyframe.set","layer":"Dot","property":"transform.scale","time":1,"value":[1,1]}
]}
JSON
```

See [examples/agent-batch.json](examples/agent-batch.json) for a complete composition in one file.

---

## MCP server

`lm mcp` speaks newline-delimited JSON-RPC 2.0 on stdio. It exposes 32 tools that mirror the CLI: `project_create`, `comp_add`, `layer_add`, `layer_set`, `keyframe_set`, `expression_set`, `effect_add`, `mask_add`, `render`, `still`, `preview`, `batch`, `schema`, `validate`, `fonts`, `doctor`, `undo` and more.

Point it at a project with `--project`:

```json
{
  "mcpServers": {
    "logic-motion": {
      "command": "node",
      "args": [
        "/absolute/path/to/logic-motion/bin/logic-motion.js",
        "--project", "/absolute/path/to/my-film",
        "mcp"
      ]
    }
  }
}
```

Use that block in Claude Desktop, Cursor (`.cursor/mcp.json`), or any MCP client. Restart the client and ask it to inspect `project_info` or call `schema`.

From a terminal inside the project, simply:

```bash
lm mcp
```

MCP clients also get `logic-motion://schema` as a readable resource. Full tool reference: [docs/MCP.md](docs/MCP.md). Agent recipes: [docs/AGENTS.md](docs/AGENTS.md).

---

## The agent workflow

1. **Discover** — `lm schema --json` (or the `schema` MCP tool) gives layer types, properties, effect params and examples.
2. **Create** — `lm init` or the `project_create` tool.
3. **Build** — prefer one `batch` call over ten round trips.
4. **Check** — render a `still` at the key moment and inspect it.
5. **Render** — `render` at a low `crf` for the final, `preview` for a fast check.
6. **Verify** — `lm doctor`, `ffprobe`, and `lm validate`.

Layers have stable generated ids (`l_ab12cd`), and every reference accepts an id, an exact name, or a 1-based layer number.

---

## Rendering notes

- Each frame is built as SVG and rasterized by `rsvg-convert`; a worker pool renders frames in parallel and pipes PNGs into one `ffmpeg` encoder.
- Video layers are extracted to PNG sequences at the composition frame rate (cached under `.logic-motion/frames`), so scrubbing and stills are cheap after the first extraction.
- Audio is mixed by ffmpeg from `atrim`/`atempo`/`volume`/`adelay`/`amix` chains, then muxed with `-c:v copy -c:a aac`.
- Fonts are resolved through a generated fontconfig file that adds the project's `fonts/` folder and the system font directories.
- Expect roughly 0.3–0.8 s per 640×360 frame per worker on a phone; 1080p is heavier. Raise `--jobs`, lower `--scale`, or use `preview`.

---

## Repository layout

```text
bin/logic-motion.js   CLI entry point
src/project.js        model, validation, layers, keyframes, masks, undo
src/anim.js           keyframe sampling and expression runtime
src/scene.js          SVG scene builder (transforms, masks, filters, text)
src/render.js         frame pool, still/video render, muxing
src/audio.js          ffmpeg audio filter graph
src/assets.js         video frame extraction and stills
src/fonts.js          font scan + fontconfig generation
src/effects.js        effect catalogue and colour matrices
src/ops.js            operation table shared by CLI and MCP
src/cli.js            argument parsing and human output
src/mcp.js            MCP stdio server
src/schema.js         machine-readable format reference
test/                 node:test unit and integration tests
examples/             demo builder, batch file, library example
docs/                 format, MCP and agent guides
```

Run the tests with `npm test` (48 tests: model, animation, SVG, new AE-style features, CLI, MCP, and real renders).

---

## Limitations

- 2.5D only: cameras project layers by `transform.z`, but there are no 3D meshes, lights or true perspective planes.
- Shapes are parametric (rect/ellipse/polygon/star/line/path); no vertex editor.
- Text metrics are estimated for wrapping and per-character animation; complex scripts may need `maxWidth` tuning.
- Audio supports gain, fades, speed and composition-time volume keyframes — no EQ or per-frame effects beyond ffmpeg's mix stage.
- MP4/H.264 is the best-tested output. Other containers/codecs depend on the local ffmpeg build.
- Expressions are JavaScript. Treat projects from others as code.

## Contributing

Issues and PRs are welcome. Run `npm test`, keep the zero-dependency rule, and add a test for every behaviour change. The format is documented in `src/schema.js`; update it when you add a property.

## License

MIT © 2026 logicfracture01
