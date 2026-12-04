# Guide for agents

This is a practical playbook for LLMs and agent frameworks using logic-motion. The short version: discover the schema, build in one batch, check a still, render, verify.

## 1. Choose an interface

| Situation | Use |
| --- | --- |
| You have a shell | `lm` CLI |
| You are an MCP client | `lm mcp` tools |
| You are writing a Rust program | use the `logic-motion` library crate (`logic_motion::project`, `logic_motion::render`) |

Every interface writes the same `project.json`. You can switch at any time.

## 2. Discover the format

```bash
lm schema --json
```

Or the `schema` MCP tool. The important parts:

- time is **seconds** and keyframes use **composition time**, not layer-local time;
- layer positions are in **composition pixels**, origin top-left;
- every layer has a stable `id` (`l_ab12cd`), but a unique `name` is easier to generate;
- static values, keyframes and expressions can coexist; expressions receive the sampled value.

Use `lm doctor` / the `doctor` tool first if rendering may fail. Stills only need `rsvg-convert`; video also needs `ffmpeg`.

## 3. Build in a batch

One `batch` call is faster and less error-prone than many tool calls.

```json
{
  "ops": [
    { "op": "layer.add", "type": "solid", "name": "BG", "width": 1920, "height": 1080, "color": "#0b0b12" },
    { "op": "layer.add", "type": "text", "name": "Title", "text": "HELLO", "font": "Arvo",
      "size": 180, "weight": "bold", "color": "#ffffff", "position": [960, 540] },
    { "op": "expression.set", "layer": "Title", "property": "transform.opacity",
      "expression": "clamp((t - 0.3) / 0.7, 0, 1)" },
    { "op": "keyframe.set", "layer": "Title", "property": "transform.scale",
      "time": 0, "value": [0.6, 0.6], "ease": "backOut" },
    { "op": "keyframe.set", "layer": "Title", "property": "transform.scale",
      "time": 1, "value": [1, 1], "ease": "easeOut" },
    { "op": "effect.add", "layer": "Title", "type": "shadow",
      "params": { "dx": 0, "dy": 8, "blur": 16, "opacity": 0.7 } }
  ]
}
```

Run it with `lm batch ops.json`, `lm batch - <<'JSON' ... JSON`, or the MCP `batch` tool.

Tips:

- Add a background first; compositions default to a dark solid only if you set one.
- Name every layer. Duplicate names make later references ambiguous.
- Use `start`/`duration` on the composition timeline and `in` for source offsets.
- Prefer `expression` for continuous motion and `keyframe` for art-directed beats.

## 4. Check a still before rendering

```bash
lm still --at 1.2 -o check.png --scale 0.5
```

Look for: correct layering, text fit, anchor placement, mask coverage, effect strength. Iterate with `lm layer get <name> --json` and `lm undo`.

If a frame fails, logic-motion writes `.logic-motion/error-frame.svg` with the SVG that could not be rasterized. Open it to see what the scene builder produced.

## 5. Render

```bash
lm preview                 # fast, half size
lm render -o final.mp4 --crf 20 --jobs 3
```

Render only part of the timeline, or export an image sequence:

```bash
lm render -o cut.mp4 --range 2-5           # seconds or MM:SS / HH:MM:SS
lm render -o cut.mp4 --from 2 --frames 90  # 90 frames starting at 2s
lm render -o frames/%04d.png               # PNG sequence, absolute frame numbers
lm render -o shot_%03d.png --start-number 100
```

A range render is pixel-identical to the same slice of a full render (frames outside the window are never rasterised). A printf pattern in `-o` writes stills instead of a video, and the sequence is silent.

**Crash-resume.** Long renders are checkpointed. If a render is killed (OOM, Ctrl-C, power loss), run it again with `--resume` and it continues from the last confirmed frame:

```bash
lm render -o final.mp4 --resume
lm render -o final.mp4 --resume --cache
```

The cache is keyed by project content plus the size/fps plan, so editing a layer or media file starts fresh automatically. `--json` returns `framesCached` and `framesRendered`, which tells you whether you actually resumed.

**Resource limits.** Keep a phone or shared box from overcommitting:

```bash
lm render -o final.mp4 --limit cpu=2,ram=1g,concurrency=2
```

Keys: `cpu`, `gpu`, `ram`/`ramMb` (`1g` accepted), `concurrency`, `encoders`, `frameMb`. The same values come from `LOGIC_MOTION_CPU`, `LOGIC_MOTION_GPU`, `LOGIC_MOTION_RAM_MB`, `LOGIC_MOTION_CONCURRENCY`, `LOGIC_MOTION_ENCODERS`, `LOGIC_MOTION_FRAME_MB`. `lm doctor` prints the detected budget.

Use a progress token in MCP if the client supports it:

```json
{ "name": "render", "arguments": { "out": "final.mp4" }, "_meta": { "progressToken": "render-1" } }
```

Verify:

```bash
ffprobe -v error -show_entries stream=codec_type,codec_name,width,height,duration -of json final.mp4
lm validate
```

**Subtitles.** Marker names become caption text:

```bash
lm marker add 0 --name "Welcome" --duration 2
lm captions -o subs.srt          # or subs.vtt / --format vtt
```

## 6. Recipes

### Fade and slide in

```json
{ "op": "expression.set", "layer": "Card", "property": "transform.position",
  "expression": "[960, 540 + (1 - clamp((t - 0.2) / 0.8, 0, 1)) * 80]" }
```

### Loop a spin

```text
transform.rotation = "t * 90"
```

### Orbit

```text
transform.position = "[960 + cos(t * 1.2) * 300, 540 + sin(t * 1.2) * 300]"
```

### Reveal text with a mask

```json
{ "op": "mask.add", "layer": "Title", "kind": "rect", "mode": "add", "width": 10, "height": 200, "feather": 20 }
{ "op": "keyframe.set", "layer": "Title", "property": "masks[0].width", "time": 0.2, "value": 10, "ease": "expoOut" }
{ "op": "keyframe.set", "layer": "Title", "property": "masks[0].width", "time": 1.4, "value": 1400, "ease": "easeOut" }
```

### Track matte

Add a layer named `Mask`, hide it from normal drawing by using it as a matte:

```json
{ "op": "layer.set", "layer": "Card", "property": "matte", "value": { "source": "Mask", "mode": "alpha" } }
```

`Mask` should contain white-on-transparent or opaque content where the card should show.

### Kinetic bars

Create several rectangles with `anchor: [0, h/2]`, position them on a baseline, then keyframe `transform.scale` from `[1, 0.05]` to `[1, 1]` with staggered times.

### Draw-on ring

```json
{ "op": "layer.add", "type": "shape", "name": "Ring", "kind": "ellipse", "width": 420, "height": 420, "stroke": "#ffffff", "strokeWidth": 8, "trim": { "end": 0 } }
{ "op": "keyframe.set", "layer": "Ring", "property": "shape.trim.end", "time": 0.2, "value": 0, "ease": "expoOut" }
{ "op": "keyframe.set", "layer": "Ring", "property": "shape.trim.end", "time": 1.6, "value": 100 }
```

Any shape can use `trim {start, end, offset}` and `repeat {count, offset, rotation, scale, opacity}`.

### Camera push-in with depth of field

```json
{ "op": "layer.add", "type": "camera", "name": "Cam", "camera": { "zoom": 1000, "focus": 900, "aperture": 14 }, "position": [960, 540], "z": 1000 }
{ "op": "layer.add", "type": "shape", "name": "Back", "shape": "rect", "width": 500, "height": 300, "fill": "#ff3366", "z": -200 }
{ "op": "layer.add", "type": "shape", "name": "Front", "shape": "rect", "width": 300, "height": 300, "fill": "#66ccff", "z": 160 }
{ "op": "keyframe.set", "layer": "Cam", "property": "camera.zoom", "time": 0, "value": 1000, "ease": "easeInOut" }
{ "op": "keyframe.set", "layer": "Cam", "property": "camera.zoom", "time": 3, "value": 780 }
```

Use `transform.z` for depth; `aperture` blurs layers away from `camera.focus`.

### Kinetic text

```json
{ "op": "layer.add", "type": "text", "name": "Wave", "text": "WAVE",
  "size": 120, "animators": [{ "basedOn": "characters", "range": { "start": 0, "end": 60 }, "properties": { "position": [0, -40], "rotation": 18, "opacity": 0.1 } }] }
{ "op": "keyframe.set", "layer": "Wave", "property": "text.animators[0].range.offset", "time": 0, "value": -20 }
{ "op": "keyframe.set", "layer": "Wave", "property": "text.animators[0].range.offset", "time": 1.2, "value": 120 }
```

For text on a curve, pass `textPath` (SVG path) and animate `text.pathOffset`.

### Particle burst

```json
{ "op": "layer.add", "type": "particles", "name": "Sparks", "position": [960, 800],
  "particles": { "count": 140, "life": 1.8, "size": 4, "colors": ["#ffcc00", "#ff3366"], "velocity": [0, -180], "spread": 50, "gravity": [0, 260], "emitter": [0, 30], "seed": 7 } }
```

Omit `seed` for the default deterministic stream. Particles are a pure function of time.

### Audio bed

```bash
lm layer add audio Bed --src music.mp3 --volume 0.7 --fade-in 0.5 --fade-out 2
lm key set Bed audio.volume 0 0.1 --ease easeOut
lm key set Bed audio.volume 3 1
```

Video layers with sound get an `audio` block automatically; set `{"audio":{"enabled":false}}` to mute them.

## 7. Constraints to design around

- **2.5D only.** Camera layers project `transform.z` and sort layers, but there are no 3D meshes, lights or perspective planes.
- Adjustment layers grade everything below them; `guide` layers are never composited and `solo` narrows the render to solo layers.
- `posterizeTime` and `motionBlur` trade render time for look; particles and text animators add SVG nodes per particle/character.
- Text wrapping is estimated; set `maxWidth` and keep copy short for exact layouts.
- Long renders are expensive. Draft at 640×360 or use `preview`; render 1080p only once the look is approved.
- Not every SVG filter is supported by every librsvg build. Blur, shadows, glow, colour matrices and turbulence are tested.
- Audio supports gain, fades, speed, volume keyframes, a per-layer EQ/compressor/limiter strip and sidechain ducking; `--lufs`/`--true-peak` set the final loudness target.
- Output containers: `.mp4`/`.mov` (H.264+AAC), `.webm` (VP9+Opus), `.gif` (silent). Unsupported encoder/format pairs error before rendering.
- Captions come from markers only; there is no inline styled-caption layer or word-level timing.
- Expressions use a built-in JavaScript-expression subset with no I/O, no user functions and no side effects.

## 8. Minimal system prompt for an agent

> You are using logic-motion, a JSON-based motion graphics CLI. First call `schema` (or `lm schema --json`) to learn the format. Build compositions with a single `batch` call, referring to layers by name. Time is in seconds and keyframes use composition time. Render a `still` at a representative moment to verify the look before calling `render`. Use `validate` after hand-editing project.json. Prefer deterministic expressions over random values unless noise is requested.
