# Examples

| Path | What it shows |
| --- | --- |
| `agent-batch.json` | A complete 1920×1080 composition expressed as one batch file for `lm batch`. |
| `demo/project.json` | The demo project: gradients, masks, expressions, orbiters, a precomp, film grain, vignette and a soundtrack. |
| `demo/soundtrack.wav` | The demo's synthesized audio track. |
| `demo/frame-*.png` | Rendered stills from the demo. |
| `demo/demo.mp4` | The rendered demo. |

## Re-render the demo

```bash
lm --project examples/demo still --at 4.2 -o examples/demo/frame-4.2s.png
lm --project examples/demo render -o examples/demo/demo.mp4
```

## Apply the agent batch

```bash
lm init /tmp/agent-film --size 1920x1080 --fps 30 --duration 8
lm --project /tmp/agent-film batch examples/agent-batch.json
lm --project /tmp/agent-film still --at 1.5 --scale 0.25 -o /tmp/agent-film/poster.png
```

The batch adds five layers, animates the core and title, uses an expression on the halo, adds a glow effect, animates a mask width and applies composition-wide vignette and grain.

> The JavaScript demo generators from the 0.2 releases were not ported; the project and rendered outputs are kept so the examples remain inspectable and reproducible with the CLI.
