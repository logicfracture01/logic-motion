# logic-motion

**Motion graphics and video for machines that think.**

[![CI](https://github.com/logicfracture01/logic-motion/actions/workflows/ci.yml/badge.svg)](https://github.com/logicfracture01/logic-motion/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-22cc88.svg)](LICENSE)

`logic-motion` is a CLI-first compositor built for LLMs and agents. A project is plain JSON: compositions, layers, keyframes, expressions, masks, track mattes, blend modes, effects and audio — plus 2.5D cameras, depth of field, adjustment layers, particles, text animators, text on paths, trim paths, shape repeaters, motion blur, posterize time and timeline markers. It renders frames with SVG (`rsvg-convert`) and encodes them with `ffmpeg`.

The engine is dependency-free Rust: no crates, no npm packages, no GUI. A project file is JSON you can read and edit. Just JSON in, video out.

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
- **Local and small** — one static Rust binary plus `ffmpeg` and `rsvg-convert`. Zero Rust crates.
- **Deterministic** — a frame is a pure function of the project and time.

> [!NOTE]
> This is the `0.3` release: the dependency-free Rust port. The project format is unchanged (`version: 1`) and stays backwards-compatible with the earlier JavaScript releases.

---

## Demo

[Watch the demo](examples/demo/demo.mp4) · [poster](examples/demo/frame-4.2s.png)

![logic-motion demo poster](examples/demo/frame-4.2s.png)

The demo uses shapes, gradients, masks, expressions, a precomp, film grain, vignette and a synthesized soundtrack. Its project is committed, so you can re-render it:

```bash
lm --project examples/demo still --at 4.2 -o examples/demo/frame-4.2s.png
lm --project examples/demo render -o examples/demo/demo.mp4
```

### OMNIBUS — ten seconds, every feature

[Watch the 10-second render (640×360 draft)](docs/omnibus/omnibus.mp4) · [IGNITION](docs/omnibus/frame-ignition.png) · [STRUCTURE](docs/omnibus/frame-structure.png) · [SIGNAL](docs/omnibus/frame-signal.png)

![OMNIBUS — STRUCTURE](docs/omnibus/frame-structure.png)

Authored at 960×540. The committed MP4 is a 640×360 draft so the repo stays light; render the full size with the command below.

One 10-second piece that deliberately uses everything at once: 57 layers, 2 comps, 6 markers, 15 effects, every layer type, every shape kind, alpha and luma mattes, multi-mode masks, text animators, text on a path, particles, trim paths, repeaters, a 2.5D camera with depth of field, motion blur, posterize time, guide/solo layers and two synthesized audio tracks. The committed render is kept as a feature showcase.

---

## Requirements

| Tool | Why | Install |
| --- | --- | --- |
| Rust ≥ 1.70 (`cargo`) | builds the CLI | [rustup.rs](https://rustup.rs) |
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
cargo install --path .   # installs the `logic-motion` and `lm` commands
lm doctor
```

`cargo install` compiles a release binary with no external crates. Or build and run it in place:

```bash
cargo build --release
./target/release/logic-motion --help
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
| `audio` | audio (or a video's audio track) | `audio.src`, `volume`, `fadeIn`, `fadeOut`, `eq`, `compressor`, `limiter`, `duck` |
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

### Captions and subtitles

Timeline markers double as subtitles: a marker's `name` is the cue text, its `time` is the start and its `duration` is the length. Markers without a duration run until the next cue.

```bash
lm marker add 0 --name "Welcome to the demo" --duration 2
lm marker add 2 --name "Now the good part"
lm captions -o subs.srt
lm captions -o subs.vtt --layer "VO"      # cues from one layer's markers
```

`lm captions` writes SRT or WebVTT (`--format`, defaulting from the extension). It is also the `captions` MCP tool.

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

Expressions use a JavaScript-expression subset evaluated by the built-in interpreter: literals, arrays, ternaries, member/index access, operators, the helpers below, `compLayer`/`thisComp.layer`, and `marker.*`. There is no `require`, no I/O and no side effect; projects are data, not code.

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

## Audio

Audio layers mix through ffmpeg. Each layer can carry a small channel strip:

```json
{
  "audio": {
    "src": "vo.wav",
    "volume": 1,
    "fadeIn": 0.2,
    "eq": { "low": -3, "mid": 2, "high": 1 },
    "compressor": { "threshold": -18, "ratio": 3, "attack": 0.01, "release": 0.12, "knee": 3, "makeup": 2 },
    "limiter": { "limit": 0.95, "attack": 0.005, "release": 0.05 },
    "duck": { "source": "Voice", "threshold": -30, "ratio": 8, "attack": 0.02, "release": 0.15 }
  }
}
```

- `eq` is three bands: `low` (120 Hz), `mid` (1 kHz) and `high` (8 kHz), in dB.
- `compressor` uses dB for `threshold`/`makeup` and seconds for `attack`/`release`.
- `limiter.limit` is linear amplitude (0..1).
- `duck.source` names a speech layer; that layer's level controls a sidechain-style reduction on this one. A layer cannot duck itself.
- `lm render --normalize --lufs -16 --true-peak -1.5` sets the integrated loudness and true-peak targets for the final mix.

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
lm captions -o subs.srt        export markers as subtitles (srt/vtt)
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
  --no-audio --normalize --lufs -16 --true-peak -1.5
```

- `--scale 0.5` renders half-size.
- `--encoder` accepts `libx264`, `libx265`, hardware encoders (`h264_mediacodec`, …), etc. MP4/H.264 is the tested path.
- Audio is mixed automatically from audio layers and video layers with sound.
- `settings.jobs` or `--jobs` sets parallel frame workers (`0` = auto).

#### Output formats

The output extension picks the container and codec; unsupported encoder/format pairs are rejected before any frames are rendered.

| Extension | Default encoder | Audio | Notes |
| --- | --- | --- | --- |
| `.mp4` | `libx264` (H.264) | AAC | best tested; `libx265`, `h264_mediacodec` also accepted |
| `.mov` | `libx264` (QuickTime) | AAC | same encoders as MP4 |
| `.webm` | `libvpx-vp9` | Opus | `libvpx`, `libaom-av1`, `libsvtav1` also accepted |
| `.gif` | `gif` | none (silent) | palette-optimised, loops forever |

Hardware encoders only run when the local ffmpeg has them; otherwise pick a software encoder. Anything else (`--encoder libx264 -o out.gif`) errors with the allowed list.

#### Ranges, frames and sequences

```bash
lm render -o cut.mp4 --range 2-5          # seconds, or MM:SS / HH:MM:SS
lm render -o cut.mp4 --from 2 --to 5      # same window, split flags
lm render -o cut.mp4 --from 2 --frames 90 # 90 frames from 2s
lm render -o frames/%04d.png              # image sequence
lm render -o shot_%03d.png --start-number 100
```

- `--range` / `--from` + `--to` render only that window of the composition; frames outside it are never rasterised, so the result is exactly the same pixels as that slice of a full render.
- `--frames N` caps the window to N frames.
- A printf pattern in `-o` (`%04d`, `%03d`, ...) writes a PNG sequence instead of a video, numbered by absolute frame index. Combine with `--start-number` to offset the first file name.
- Sequence output is silent; export audio separately or render a video alongside.

#### Cache and crash-resume

Long renders checkpoint every batch of frames. If the process is killed — out of memory, Ctrl-C, power loss — the next run continues from the last confirmed frame instead of starting over:

```bash
lm render -o final.mp4 --resume
lm render -o final.mp4 --cache     # write frames to the cache as it goes
```

- Frames are cached under `.logic-motion/render-cache/`, keyed by a fingerprint of the project content (excluding timestamps) and the size/fps plan. Editing a layer or a source media file invalidates the cache automatically.
- `checkpoint.json` records the confirmed frames for the current job; changing the range, size, fps or codec starts a fresh job.
- `--json` reports `framesCached` and `framesRendered` so an agent can tell a resumed run from a fresh one.
- `lm cache clear` deletes the frames and checkpoints.

#### Resource limits

Every render runs under a budget: CPU slots, GPU encoder slots, RAM and worker concurrency. Set it per render with `--limit`, or globally with environment variables.

```bash
lm render -o final.mp4 --limit cpu=2,ram=1g,concurrency=2
lm render -o final.mp4 --limit gpu=1,encoders=1
```

| Key | Meaning | Env var |
| --- | --- | --- |
| `cpu` | logical CPUs the render may use | `LOGIC_MOTION_CPU` |
| `gpu` | GPU encoder slots (0 = CPU only) | `LOGIC_MOTION_GPU` |
| `ram` / `ramMb` | RAM budget, `1g` accepted | `LOGIC_MOTION_RAM_MB` |
| `concurrency` | worker slots (capped by cpu and RAM) | `LOGIC_MOTION_CONCURRENCY` |
| `encoders` | concurrent ffmpeg encoders | `LOGIC_MOTION_ENCODERS` |
| `frameMb` | estimated per-frame RAM (default 12) | `LOGIC_MOTION_FRAME_MB` |

`--limit` accepts comma-separated `key=value` pairs; bare numbers mean `concurrency`. `lm doctor` prints the detected budget. The defaults derive concurrency from available CPUs and RAM, so a phone does not start eight workers it cannot feed.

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

`lm mcp` speaks newline-delimited JSON-RPC 2.0 on stdio. It exposes 36 tools that mirror the CLI: `project_create`, `comp_add`, `layer_add`, `layer_set`, `keyframe_set`, `expression_set`, `effect_add`, `mask_add`, `render`, `still`, `preview`, `captions`, `batch`, `schema`, `validate`, `fonts`, `doctor`, `undo` and more.

Point it at a project with `--project`:

```json
{
  "mcpServers": {
    "logic-motion": {
      "command": "/absolute/path/to/logic-motion",
      "args": [
        "--project", "/absolute/path/to/my-film",
        "mcp"
      ]
    }
  }
}
```

If `logic-motion` (or `lm`) is on `PATH`, use `"command": "logic-motion"` instead.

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
- Audio is mixed by ffmpeg from `atrim`/`atempo`/`volume`/`adelay`/`amix` chains with an optional per-track EQ/compressor/limiter strip and sidechain ducking, then muxed with `-c:v copy -c:a aac` (or Opus for WebM).
- Long renders checkpoint every batch of frames; `--resume` continues a killed run from the last confirmed frame instead of starting over.
- Fonts are resolved through a generated fontconfig file that adds the project's `fonts/` folder and the system font directories.
- Expect roughly 0.3–0.8 s per 640×360 frame per worker on a phone; 1080p is heavier. Raise `--jobs`, lower `--scale`, use `preview`, or set `--limit` to keep memory bounded.

---

## Repository layout

```text
src/main.rs           `logic-motion` entry point
src/bin/lm.rs         `lm` alias entry point
src/lib.rs            library target used by the tests
src/project.rs        model, validation, layers, keyframes, masks, undo
src/anim.rs           keyframe sampling and expression runtime
src/expr.rs           JavaScript-expression subset lexer/parser/evaluator
src/scene.rs          SVG scene builder (transforms, masks, filters, text)
src/render.rs         frame pool, still/video render, ranges, sequences, muxing
src/audio.rs          ffmpeg audio filter graph (EQ, compressor, limiter, ducking)
src/assets.rs         video frame extraction and stills
src/limiter.rs        CPU/GPU/RAM/concurrency budget
src/checkpoint.rs     crash-resume render checkpoints
src/captions.rs       SRT/WebVTT caption export
src/fonts.rs          font scan + fontconfig generation
src/effects.rs        effect catalogue and colour matrices
src/ops.rs            operation table shared by CLI and MCP
src/cli.rs            argument parsing and human output
src/mcp.rs            MCP stdio server
src/mcp_tools.json    generated MCP tool catalogue
src/schema.rs         machine-readable format reference
tests/                integration tests ported from the JavaScript suite
examples/             demo project, soundtrack, stills and agent batch file
docs/                 format, MCP and agent guides
```

Run the tests with `cargo test` (116 tests: model, animation, SVG, AE-style features, audio, ranges/sequences/resume, loudness, ducking, captions, codecs, CLI, MCP, and real renders).

---

## Limitations

- 2.5D only: cameras project layers by `transform.z`, but there are no 3D meshes, lights or true perspective planes.
- Shapes are parametric (rect/ellipse/polygon/star/line/path); no vertex editor.
- Text metrics are estimated for wrapping and per-character animation; complex scripts may need `maxWidth` tuning.
- Audio supports gain, fades, speed, volume keyframes and a per-layer EQ/compressor/limiter/ducking strip; there are no clip-level automation envelopes beyond volume.
- Output is **SDR sRGB only** — 8-bit `yuv420p` (`yuv420p10le` for `libx265`). There are no HDR/HLG/PQ or wide-gamut pipelines; keep source media in Rec.709 sRGB.
- Codecs are limited to the local ffmpeg build. MP4/H.264 is the best-tested path; `.mov` mirrors it, `.webm` uses VP9/Opus, `.gif` is silent. Hardware encoders (`h264_mediacodec`, `h264_nvenc`, ...) and AV1 need a build that ships them.
- Expressions implement a documented JavaScript-expression subset, not the full language: no user functions, statements, loops, `require` or I/O.

## Contributing

Issues and PRs are welcome. Run `cargo test`, keep the zero-crate rule, and add a test for every behaviour change. The format is documented in `src/schema.rs`; update it when you add a property.

## License

MIT © 2026 logicfracture01
