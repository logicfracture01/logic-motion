# Examples

| File | What it shows |
| --- | --- |
| `make-demo.js` | Builds the whole demo from scratch: gradients, masks, expressions, orbiters, a precomp, film grain, vignette and a soundtrack synthesized with ffmpeg. Renders two stills and an MP4. |
| `programmatic.mjs` | Uses the library API directly instead of the CLI. |
| `ae-showcase.mjs` | A 2.5D camera, depth of field, adjustment layer, particles, text animators, text on a path, trim paths, shape repeater, motion blur, posterize time and markers. |
| `agent-batch.json` | A complete 1920×1080 composition expressed as one batch file for `lm batch`. |
| `demo/` | Output of `make-demo.js` (project, soundtrack, stills, MP4). |

## Run

```bash
npm run demo          # 640x360 quick demo
npm run demo:full     # 960x540
npm run demo:api      # library API demo
npm run demo:ae       # AE-style showcase still
npm run demo:ae:video # AE-style showcase MP4
```

Or directly:

```bash
node examples/make-demo.js --fast
node examples/make-demo.js --fast --still-only --no-audio
node examples/programmatic.mjs
node examples/ae-showcase.mjs --video
```

`make-demo.js` deletes and rebuilds `examples/demo/`. The soundtrack is generated locally, so the example has no external assets.

## Apply the agent batch

```bash
lm init /tmp/agent-film --size 1920x1080 --fps 30 --duration 8
lm --project /tmp/agent-film batch examples/agent-batch.json
lm --project /tmp/agent-film still --at 1.5 --scale 0.25 -o /tmp/agent-film/poster.png
```

The batch adds five layers, animates the core and title, uses an expression on the halo, adds a glow effect, animates a mask width and applies composition-wide vignette and grain.
