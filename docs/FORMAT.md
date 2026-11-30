# Project format

A logic-motion project is one `project.json`. The canonical machine-readable reference is `lm schema --json`; this page explains how the pieces fit together.

```text
project
└── comps[]                 compositions
    ├── id, name, width, height, fps, duration, background
    ├── effects, vignette, grain
    └── layers[]            bottom-most first
        ├── transform       anchor, position, scale, rotation, opacity
        ├── keyframes       property path -> [{t, v, ease}]
        ├── expressions     property path -> JavaScript
        ├── effects         [{type, ...params}]
        ├── masks           [{kind, mode, width, height, feather, ...}]
        ├── matte           {source, mode}
        └── type data       solid / shape / text / image / video / precomp / audio
```

## Project

| Field | Type | Notes |
| --- | --- | --- |
| `version` | number | `1` |
| `name` | string | display name |
| `settings.jobs` | integer | parallel frame workers; `0` = auto |
| `settings.cache` | string | cache directory name (`.logic-motion`) |
| `comps` | array | at least one composition |

`comps[0]` is the default for every command that omits `--comp`.

## Composition

| Field | Type | Notes |
| --- | --- | --- |
| `id` | string | `[A-Za-z0-9_.-]+`, used by `--comp` and precomp layers |
| `name` | string | display name |
| `width`, `height` | integer ≥ 2 | output pixels; origin is top-left |
| `fps` | number > 0 | frame rate |
| `duration` | number > 0 | seconds |
| `background` | colour or gradient | painted before every layer |
| `effects` | array | applied to the whole composition |
| `vignette` | `true` or object | `{amount, color, start}` |
| `grain` | `true` or object | `{amount, seed, scale}` |
| `layers` | array | bottom-most first; later layers cover earlier ones |

Background can be `"#0b0b12"`, a named colour, `"none"`, or:

```json
{ "type": "linear", "angle": 35, "stops": [
  { "at": 0, "color": "#ff3366" },
  { "at": 1, "color": "#00ccff", "opacity": 0.8 }
] }
```

`"type": "radial"` uses the same stop syntax.

## Layers

Every layer has:

| Field | Default | Notes |
| --- | --- | --- |
| `id` | generated | stable reference, e.g. `l_ab12cd` |
| `name` | type-specific | can be used instead of the id |
| `type` | required | `solid shape text image video precomp audio` |
| `start` | `0` | composition time where the layer becomes visible |
| `duration` | remaining comp time | visible length in composition time |
| `in` | `0` | source in-point for video, audio and precomp |
| `speed` | `1` | source playback speed (0.5 = half speed) |
| `enabled` | `true` | `false` hides the layer / mutes audio |
| `blend` | `"normal"` | CSS/SVG blend mode |
| `parent` | `null` | layer id whose transform is inherited |
| `matte` | `null` | `{source, mode}` track matte |
| `transform` | see below | anchor, position, scale, rotation, opacity |

### Transform

```json
{ "anchor": [x, y], "position": [x, y], "scale": [sx, sy], "rotation": deg, "opacity": 0..1 }
```

- `position` is where the **anchor** lands in composition space.
- `anchor` is the pivot **and** the local origin. Layer content is drawn relative to it:
  a 200×100 solid with `anchor: [100, 50]` is centred on its position.
- `scale` is applied around the anchor; `rotation` is clockwise degrees.
- Opacity multiplies the layer's own alpha.
- Parent transforms multiply before the local transform. Cycles are rejected.

### Types

**solid**

```json
{ "solid": { "width": 1920, "height": 1080, "color": "#101018", "radius": 0 } }
```

**shape**

```json
{ "shape": {
  "kind": "rect",
  "width": 400, "height": 200, "radius": 20,
  "sides": 6, "innerRadius": 0.5,
  "points": [[0,0],[100,0],[50,80]],
  "path": "M0 50 L50 0 L100 50 Z",
  "fill": "#ff3366",
  "stroke": "#ffffff", "strokeWidth": 2,
  "dash": "12 6", "linecap": "round",
  "offset": [0, 0]
} }
```

Kinds: `rect`, `ellipse`, `polygon`, `star`, `line`, `path`.

- `polygon`/`star` use `sides` and (for stars) `innerRadius` 0..1.
- `line` draws a stroke between two points derived from width/height.
- `path` is SVG path data designed in a `0..100` box; it is scaled to `width`×`height`.
- `fill: "none"` draws a stroke-only shape.
- `points` are local pixels and override the generated geometry.

**text**

```json
{ "text": {
  "value": "Hello\nworld",
  "font": "Arvo",
  "size": 120,
  "weight": "bold",
  "style": "normal",
  "color": "#ffffff",
  "align": "center",
  "baseline": "middle",
  "lineHeight": 1.2,
  "letterSpacing": 2,
  "maxWidth": null,
  "stroke": { "color": "#000000", "width": 2 },
  "shadow": { "color": "#000000", "dx": 4, "dy": 6, "blur": 8, "opacity": 0.6 }
} }
```

- `align`: `left`, `center`, `right`.
- `baseline`: `top`, `middle`, `bottom`.
- `maxWidth` enables approximate wrapping (estimated metrics).
- Run `lm fonts` for installed families. Font lookup falls back to the system default.

**image / video**

```json
{ "media": {
  "src": "clip.mp4",
  "width": 1280, "height": 720,
  "fit": "cover",
  "sourceWidth": 1920, "sourceHeight": 1080,
  "sourceDuration": 12,
  "hasAudio": true
} }
```

- `src` is relative to `project.json` or absolute.
- `fit`: `contain`, `cover`, `fill`, `none`.
- `in`, `speed` and `duration` control which part of the source plays.
- Default anchor is the centre of `media.width`/`media.height`.
- Video frames are extracted to the cache at the composition frame rate.

**precomp**

```json
{ "precomp": { "comp": "intro" }, "start": 0, "duration": 3, "in": 0, "speed": 1 }
```

The nested composition is rendered live at composition size, anchored at its centre. Parent transforms apply to the whole precomp.

**audio**

```json
{ "audio": {
  "src": "music.mp3",
  "volume": 0.8,
  "enabled": true,
  "fadeIn": 0.5,
  "fadeOut": 1.5
} }
```

Video layers that contain sound also accept `layer.audio` with the same fields. Volume is animatable with `audio.volume`.

## Animatable properties

| Layers | Paths |
| --- | --- |
| all | `transform.position`, `transform.anchor`, `transform.scale`, `transform.rotation`, `transform.opacity` |
| text | `text.size`, `text.letterSpacing`, `text.lineHeight`, `text.maxWidth` |
| shape | `shape.width`, `shape.height`, `shape.radius`, `shape.strokeWidth` |
| solid | `solid.width`, `solid.height`, `solid.radius` |
| image/video | `media.width`, `media.height` |
| audio | `audio.volume` |
| effects | `effects[<index>].<numeric param>` |
| masks | `masks[<index>].feather`, `opacity`, `width`, `height` |

Aliases exist for convenience: `position`, `anchor`, `scale`, `rotation`, `opacity`, `volume`, `size`, `tracking`.

### Keyframes

```json
"keyframes": {
  "transform.position": [
    { "t": 0, "v": [200, 540] },
    { "t": 2, "v": [1200, 540], "ease": "easeInOut" }
  ]
}
```

- `t` is **composition time** in seconds.
- Values are numbers or arrays of numbers.
- The easing on a keyframe applies to the segment that starts there.
- `hold` keeps the previous value until the next keyframe.
- A keyframe list replaces the static value. Expressions then transform the sampled value.

### Expressions

```json
"expressions": {
  "transform.rotation": "t * 45",
  "transform.position": "[640 + cos(t*2)*200, 360]",
  "transform.opacity": "clamp((t - 0.4) / 0.6, 0, 1)"
}
```

Scope includes `t`, `lt`, `value`, `dur`, `start`, `speed`, `fps`, `w`, `h`, `index`, `layer`, `comp`, maths functions, `lerp`, `clamp`, `smoothstep`, `linear`, `ease`, `loop`, `pingpong`, `wiggle`, `noise`, `random`, `seedRandom`, `valueAt`, `deg`, `rad`, `PI`, `TAU` and `Math`. Expressions run as JavaScript locally; only open projects you trust.

## Masks

```json
"masks": [
  { "kind": "rect", "mode": "add", "width": 600, "height": 300, "radius": 16,
    "feather": 20, "opacity": 1, "inverted": false, "offset": [0, 0] }
]
```

- Kinds: `rect`, `ellipse`, `path`.
- Modes: `add`, `subtract`, `intersect`.
- Masks are in layer-local space, centred on the anchor.
- `feather` blurs edges; `opacity` fades the mask; `inverted` flips it.
- `width`, `height`, `feather` and `opacity` are animatable.

## Mattes, parents and blending

```json
{ "matte": { "source": "l_mask", "mode": "alpha" } }
```

The source layer is not drawn normally; it becomes a mask for the layer that references it. `alpha` uses its opacity, `luma` uses its brightness.

```json
{ "parent": "l_rig", "blend": "screen" }
```

Blend modes: `normal`, `multiply`, `screen`, `overlay`, `darken`, `lighten`, `color-dodge`, `color-burn`, `hard-light`, `soft-light`, `difference`, `exclusion`, `hue`, `saturation`, `color`, `luminosity`.

## Validation

`lm validate` checks:

- composition ids are unique and match `[A-Za-z0-9_.-]+`;
- sizes are positive and at least 2×2;
- every layer has a unique id and a known type;
- parent and matte references exist and have no cycles;
- media sources exist and expose the expected streams;
- keyframes are numeric, sorted and unique in time;
- effects and masks use known kinds and modes;
- audio fades and volumes are non-negative;
- precomps do not contain themselves.

`project.json` is autosaved atomically after each edit. The previous 100 states live in `.logic-motion/undo/` and `lm undo` restores the last one.
