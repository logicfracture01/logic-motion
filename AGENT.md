# AGENT.md — logic-motion for agents

Agent-first reference. Read this top to bottom; it is enough to drive logic-motion from a shell, an MCP client, or Rust. For narrative docs see [README.md](README.md); for the deep playbook see [docs/AGENTS.md](docs/AGENTS.md).

**One line:** logic-motion (`lm`) turns a JSON timeline — `project.json` — into motion graphics and video, deterministically, with `ffmpeg` + `rsvg-convert`. Dependency-free Rust, one binary.

---

## 0. Install and verify (30 seconds)

```bash
pkg install ffmpeg librsvg           # Termux (Debian: apt install ffmpeg librsvg2-bin)
git clone https://github.com/logicfracture01/logic-motion
cd logic-motion
cargo install --path .               # installs `logic-motion` and `lm`
lm doctor --json                     # must report ffmpeg, ffprobe, rsvg-convert
```

`doctor --json` returns tool versions, font count and the detected resource budget. If a tool is missing, `render`/`still` fail with an actionable message.

---

## 1. The three interfaces (same project.json)

| You are | Use |
| --- | --- |
| a shell | `lm <command>` (or `logic-motion <command>`) |
| an MCP client | `lm mcp` — 36 tools over stdio JSON-RPC 2.0 |
| a Rust program | depend on the `logic-motion` library (`logic_motion::project`, `logic_motion::render`) |

Every path accepts `--json` (machine output on stdout) and `--project <dir>` (operate on a project elsewhere). Reference layers by **id**, **exact name**, or 1-based index.

---

## 2. Discover before you build

```bash
lm schema --json
```

Returns the full format: layer types, animatable properties, effect params, expression variables, default values. Treat it as the source of truth. Key invariants:

- Time is **seconds**; keyframes use **composition time** (not layer-local).
- Positions are composition pixels, origin top-left; `anchor` is the pivot/origin.
- Every layer has a stable `id` (`l_ab12cd`); a unique `name` is easier to generate.
- Static values, keyframes and expressions coexist; expressions receive the sampled value.

---

## 3. Create a project

```bash
lm init my-film --size 1920x1080 --fps 30 --duration 6 --name "My Film"
cd my-film
```

Writes `project.json` with one composition (`main`). Add compositions with `lm comp add`.

---

## 4. Build with one batch (preferred)

One `batch` call beats ten tool calls. Each op is `{ "op": "<op>", ...args }`; ops run in order.

```bash
lm batch - <<'JSON'
{"ops":[
  {"op":"layer.add","type":"solid","name":"BG","width":1920,"height":1080,"color":"#0b0b12"},
  {"op":"layer.add","type":"shape","name":"Card","shape":"rect","width":520,"height":300,
   "radius":32,"fill":"#ff3366","position":[960,540]},
  {"op":"keyframe.set","layer":"Card","property":"transform.rotation","time":0,"value":-8,"ease":"easeOut"},
  {"op":"keyframe.set","layer":"Card","property":"transform.rotation","time":2,"value":12,"ease":"easeInOut"},
  {"op":"layer.add","type":"text","name":"Title","text":"HELLO","font":"Arvo","size":180,
   "weight":"bold","color":"#ffffff","position":[960,540]},
  {"op":"expression.set","layer":"Title","property":"transform.opacity",
   "expression":"clamp((t - 0.3) / 0.7, 0, 1)"}
]}
JSON
```

MCP equivalent: call the `batch` tool with `{ "ops": [ ... ] }`.

Rules that save time:
- Add a background first; a composition has no implicit paint.
- Name every layer uniquely.
- `start`/`duration` place a layer on the timeline; `in` offsets the source.
- Prefer `expression` for continuous motion, `keyframe` for art-directed beats.

---

## 5. Check a still, then render

```bash
lm still --at 1.2 -o check.png --scale 0.5   # inspect before committing to a full render
lm preview                                    # fast half-size video
lm render -o final.mp4 --crf 20 --jobs 3
```

A failed frame writes `.logic-motion/error-frame.svg` — open it to see what the scene builder emitted.

---

## 6. Render control (ranges, sequences, resume, limits)

### Partial renders — pixel-identical to the same slice of a full render

```bash
lm render -o cut.mp4 --range 2-5              # seconds, or MM:SS / HH:MM:SS
lm render -o cut.mp4 --from 2 --to 5          # same window, split flags
lm render -o cut.mp4 --from 2 --frames 90     # cap to 90 frames
```

Frames outside the window are never rasterised.

### Image sequences

```bash
lm render -o frames/%04d.png                  # absolute frame numbers
lm render -o shot_%03d.png --start-number 100
```

A printf pattern (`%04d`, `%03d`, …) in `-o` writes PNG stills instead of a video and is silent. The result JSON has `sequence: true`, `first`, `last`, `frames`.

### Crash-resume (killed/OOM renders continue)

Long renders checkpoint confirmed frames. Re-run with `--resume` after a crash:

```bash
lm render -o final.mp4 --resume
lm render -o final.mp4 --resume --cache
```

- Cache lives in `.logic-motion/render-cache/`, keyed by a content fingerprint (timestamps excluded) + size/fps plan. Editing a layer or media file invalidates it automatically.
- `checkpoint.json` tracks the job; changing range/size/fps/codec starts fresh.
- JSON result reports `framesCached` and `framesRendered` — `framesCached > 0` means it resumed.
- `lm cache clear` removes frames + checkpoints.

### Resource limits

```bash
lm render -o final.mp4 --limit cpu=2,ram=1g,concurrency=2
lm render -o final.mp4 --limit gpu=1,encoders=1
```

| Key | Meaning | Env var |
| --- | --- | --- |
| `cpu` | logical CPUs available | `LOGIC_MOTION_CPU` |
| `gpu` | GPU encoder slots (0 = CPU) | `LOGIC_MOTION_GPU` |
| `ram` / `ramMb` | RAM budget (`1g` ok) | `LOGIC_MOTION_RAM_MB` |
| `concurrency` | worker slots | `LOGIC_MOTION_CONCURRENCY` |
| `encoders` | concurrent ffmpeg encoders | `LOGIC_MOTION_ENCODERS` |
| `frameMb` | per-frame RAM estimate (12) | `LOGIC_MOTION_FRAME_MB` |

Bare numbers in `--limit` mean `concurrency`. Concurrency is always capped by CPU and RAM.

### Formats

| `-o` | Encoder (default) | Audio | Notes |
| --- | --- | --- | --- |
| `.mp4` | `libx264` | AAC | tested path; `libx265`, `h264_mediacodec` accepted |
| `.mov` | `libx264` | AAC | same encoders as MP4 |
| `.webm` | `libvpx-vp9` | Opus | `libvpx`, `libaom-av1`, `libsvtav1` accepted |
| `.gif` | `gif` | silent | palette-optimised, loops |

Bad combos (e.g. `--encoder libx264 -o out.gif`) error before rendering.

### Audio loudness

```bash
lm render -o final.mp4 --normalize --lufs -16 --true-peak -1.5
```

Default is −14 LUFS. Measured LUFS/true peak is returned in `--json` under `loudness`.

---

## 7. Captions

Markers become subtitles: marker `name` = text, `time` = start, `duration` = length (else runs to the next cue).

```bash
lm marker add 0 --name "Welcome" --duration 2
lm marker add 2 --name "The good part"
lm captions -o subs.srt
lm captions -o subs.vtt --layer "VO"
```

Formats: `srt`, `vtt` (`--format` or the extension). MCP tool: `captions`.

---

## 8. Audio channel strip (per layer)

```json
{
  "audio": {
    "src": "vo.wav", "volume": 1, "fadeIn": 0.2,
    "eq": { "low": -3, "mid": 2, "high": 1 },
    "compressor": { "threshold": -18, "ratio": 3, "attack": 0.01, "release": 0.12, "knee": 3, "makeup": 2 },
    "limiter": { "limit": 0.95, "attack": 0.005, "release": 0.05 },
    "duck": { "source": "Voice", "threshold": -30, "ratio": 8, "attack": 0.02, "release": 0.15 }
  }
}
```

- `eq`: three bands (120 Hz / 1 kHz / 8 kHz), dB.
- `compressor`: dB threshold/makeup, seconds attack/release.
- `limiter.limit`: linear amplitude 0..1.
- `duck.source`: a speech layer name/id; sidechain-reduces this track. A layer cannot duck itself.

---

## 9. Layer types

| Type | Fields |
| --- | --- |
| `solid` | `solid.{width,height,color,radius}` |
| `shape` | `shape.kind` (rect/ellipse/polygon/star/line/path), `width`, `height`, `fill`, `stroke`, `strokeWidth`, `dash`, `points`, `path` |
| `text` | `text.{value,font,size,weight,style,color,align,baseline,lineHeight,letterSpacing,maxWidth,stroke,shadow,path,pathOffset}`, `animators` |
| `image` | `media.{src,fit,width,height}` |
| `video` | `media.{src,fit}`, `in`, `speed`, `duration` (+ `audio` for its soundtrack) |
| `precomp` | `precomp.comp`, `in`, `speed`, `duration` |
| `audio` | `audio.{src,volume,fadeIn,fadeOut,eq,compressor,limiter,duck}` |
| `null` | transform-only rig |
| `adjustment` | `effects` grade everything below; `transform.opacity` blends |
| `camera` | `camera.{zoom,focus,aperture}`, `transform.z` |
| `particles` | `particles.{count,life,size,velocity,spread,gravity,emitter,colors,shape,seed}` |

Common: `start`, `duration`, `in`, `speed`, `enabled`, `blend`, `parent`, `matte`, `transform`, `keyframes`, `expressions`, `effects`, `masks`, `guide`, `solo`, `posterizeTime`, `motionBlur`, `markers`.

---

## 10. Animatable properties (common)

```
transform.position  transform.anchor  transform.scale  transform.rotation
transform.opacity   transform.z       text.size        text.letterSpacing
text.lineHeight     text.maxWidth     shape.width      shape.height
shape.trim.start    shape.trim.end    shape.trim.offset
effects[0].amount   masks[0].feather  masks[0].opacity  audio.volume
camera.zoom         camera.focus      camera.aperture
```

Expressions run with `t`, `lt`, `value`, `sin`, `cos`, `wiggle`, `noise`, `lerp`, `clamp`, `random`, `marker`, `compLayer()`, `thisComp`, `thisLayer`. Eases: `linear`, `ease`, `easeIn`, `easeOut`, `easeInOut`, `expoOut`, `backOut`, `hold`, or `[x1,y1,x2,y2]`.

---

## 11. Verify and recover

```bash
lm validate                        # schema check after hand edits
lm doctor --json                   # tools + budget + fonts
ffprobe -v error -show_entries stream=codec_type,codec_name,width,height,duration -of json final.mp4
lm undo                            # step back one edit (undo history in .logic-motion)
lm cache clear                     # drop frames, stills, checkpoints, fontconfig
```

| Problem | Fix |
| --- | --- |
| `missing required tools` | `pkg install ffmpeg librsvg` |
| render OOM / killed | re-run with `--resume --limit ram=1g,concurrency=2` |
| unsupported format | choose `.mp4`/`.mov`/`.webm`/`.gif` with a matching encoder |
| missing font | `lm fonts --all`, or pass a generic family |
| frame error | open `.logic-motion/error-frame.svg` |

---

## 12. Minimal agent prompt

> You are using logic-motion, a JSON motion-graphics CLI. Call `schema` to learn the format, build with one `batch` call referring to layers by name, time is seconds and keyframes use composition time, render a `still` to verify the look, then `render`. For long renders pass `--resume` and `--limit`; for subtitles use markers + `captions`.

---

## 13. Determinism

Renders are deterministic: particles use seeded PRNG, expressions are pure functions of `t` (no `Math.random`), and frame numbering is absolute. The same `project.json` + same ffmpeg/rsvg build → the same pixels.