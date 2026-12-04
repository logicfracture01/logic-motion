# MCP server

`lm mcp` is a Model Context Protocol server over stdio. It speaks newline-delimited JSON-RPC 2.0, advertises 36 tools, and exposes the format as the resource `logic-motion://schema`.

The server shares the exact operation table as the CLI, so anything you can do with `lm` you can do from an agent.

## Start it

Inside a project:

```bash
lm mcp
```

Or point it at a project from anywhere:

```bash
logic-motion --project /absolute/path/to/film mcp
```

## Client configuration

### Claude Desktop / Claude Code

```json
{
  "mcpServers": {
    "logic-motion": {
      "command": "/absolute/path/to/logic-motion",
      "args": [
        "--project", "/absolute/path/to/film",
        "mcp"
      ]
    }
  }
}
```

### Cursor (`.cursor/mcp.json`)

```json
{
  "mcpServers": {
    "logic-motion": {
      "command": "/absolute/path/to/logic-motion",
      "args": [
        "--project", "/absolute/path/to/film",
        "mcp"
      ]
    }
  }
}
```

### Generic

| Setting | Value |
| --- | --- |
| command | `/absolute/path/to/logic-motion` (or `logic-motion` on `PATH`) |
| args | `["--project", "<film>", "mcp"]` |
| transport | stdio, newline-delimited JSON |
| protocol | `2024-11-05` (echoes the client's requested version) |

If no `--project` is given, the server searches upward from its working directory for `project.json` on every call. Use `project_create` first when starting from an empty folder.

## Protocol notes

- Requests are JSON-RPC 2.0 objects, one per line.
- `initialize`, `ping` and `tools/list` answer immediately; everything else is serialized in order.
- Long tools (`render`, `still`, `preview`) may send `notifications/progress` when the caller supplies `_meta.progressToken`.
- Tool failures are returned as a normal result with `isError: true` and a readable message; protocol errors use JSON-RPC error codes.
- `resources/read` with `uri: "logic-motion://schema"` returns the full format reference.
- `logging/setLevel` controls `notifications/message` volume (`debug`/`info` show layer extraction and audio-mixing logs).

## Tools

Arguments are JSON objects. All composition arguments accept an id or name and default to the first composition. All layer arguments accept an id, an exact name, or a 1-based layer number.

### Project and compositions

| Tool | Arguments | Does |
| --- | --- | --- |
| `project_create` | `dir?`, `name?`, `size?`, `width?`, `height?`, `fps?`, `duration?`, `background?` | create `project.json` and a first composition |
| `project_info` | — | settings and composition summary |
| `comp_add` | `id`, `name?`, `size?`, `width?`, `height?`, `fps?`, `duration?`, `background?` | add a composition |
| `comp_list` | — | list compositions |
| `comp_set` | `comp?`, `name?`, `size?`, `width?`, `height?`, `fps?`, `duration?`, `background?`, `effects?`, `vignette?`, `grain?`, `posterizeTime?`, `markers?` | change a composition |
| `comp_remove` | `comp` | remove a composition not used by a precomp |

### Layers

| Tool | Arguments | Does |
| --- | --- | --- |
| `layer_add` | `type` (required), `comp?`, `name?`, `index?`, `start?`, `duration?`, `in?`, `speed?`, `position?`, `anchor?`, `scale?`, `rotation?`, `opacity?`, `z?`, `blend?`, `parent?`, `guide?`, `solo?`, `posterizeTime?`, `motionBlur?`, `markers?`, plus type fields | add a layer |
| `layer_list` | `comp?` | list layers bottom-most first |
| `layer_get` | `layer`, `comp?` | full layer JSON |
| `layer_set` | `layer`, `comp?`, `property` + `value`, or `values` object | set one or many properties |
| `layer_remove` | `layer`, `comp?` | delete a layer |
| `layer_move` | `from`, `to`, `comp?` | reorder (1-based) |
| `layer_duplicate` | `layer`, `comp?` | deep copy including animation and looks |

`layer_add` types: `solid`, `shape`, `text`, `image`, `video`, `precomp`, `audio`, `null`, `adjustment`, `camera`, `particles`.

Type fields: `src`, `fit`, `width`, `height` (media/solid/shape), `text`, `font`, `size`, `weight`, `style`, `color`, `align`, `baseline`, `lineHeight`, `letterSpacing`, `maxWidth`, `stroke`, `shadow`, `textPath`, `pathOffset`, `animators` (text), `shape`/`kind`, `sides`, `innerRadius`, `points`, `path`, `fill`, `strokeWidth`, `dash`, `linecap`, `offset`, `radius`, `trim`, `repeat` (shape), `precomp` (precomp), `camera` (`{zoom, focus, aperture}`), `particles` (count, life, size, colors, velocity, spread, gravity, emitter, jitter, shape, seed), `volume`, `fadeIn`, `fadeOut`, `audio`.

### Animation and looks

| Tool | Arguments | Does |
| --- | --- | --- |
| `keyframe_set` | `layer`, `property`, `time`, `value`, `ease?`, `comp?` | add/replace a keyframe |
| `keyframe_remove` | `layer`, `property`, `time?`, `comp?` | remove one keyframe, or all for the property |
| `keyframe_list` | `layer`, `comp?` | keyframes and expressions |
| `expression_set` | `layer`, `property`, `expression`, `comp?` | attach a JavaScript-expression subset |
| `expression_remove` | `layer`, `property`, `comp?` | remove an expression |
| `effect_add` | `layer`, `type`, `params?`, `comp?` | add an effect |
| `effect_remove` | `layer`, `index?`, `type?`, `comp?` | remove an effect |
| `mask_add` | `layer`, `kind?`, `mode?`, `width?`, `height?`, `radius?`, `feather?`, `opacity?`, `inverted?`, `path?`, `offset?`, `comp?` | add a mask |
| `mask_remove` | `layer`, `index`, `comp?` | remove a mask |
| `marker_add` | `time`, `comp?`, `layer?`, `name?`, `duration?`, `color?` | add a composition or layer marker |
| `marker_remove` | `index` (1-based or name), `comp?`, `layer?` | remove a marker |
| `marker_list` | `comp?`, `layer?` | list markers |
| `captions` | `comp?`, `layer?`, `out?`, `format?`, `defaultDuration?` | export markers as SRT/VTT |

### Output

| Tool | Arguments | Does |
| --- | --- | --- |
| `render` | `comp?`, `out?`, `width?`, `height?`, `scale?`, `fps?`, `crf?`, `preset?`, `encoder?`, `bitrate?`, `jobs?`, `audio?`, `normalize?`, `lufs?`, `truePeak?`, `range?`, `from?`, `to?`, `frames?`, `startNumber?`, `resume?`, `cache?`, `limit?` | render a video or image sequence |
| `still` | `comp?`, `at?`, `out?`, `scale?`, `width?`, `height?` | render one PNG/JPEG |
| `preview` | `comp?`, `out?`, `jobs?`, `audio?`, `lufs?`, `truePeak?`, `range?`, `from?`, `to?`, `frames?`, `resume?`, `limit?` | fast half-size preview |

### Utilities

| Tool | Arguments | Does |
| --- | --- | --- |
| `batch` | `ops` | apply `{op, ...args}` operations in order |
| `schema` | — | full format reference |
| `validate` | — | validate `project.json` |
| `fonts` | `all?`, `refresh?` | installed font families |
| `doctor` | — | check ffmpeg, ffprobe, rsvg-convert |
| `undo` | — | restore the previous state |
| `cache_clear` | — | drop cache, stills and font config |

## Example session

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"agent","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"project_create","arguments":{"dir":"/tmp/film","name":"MCP Film","width":1280,"height":720,"fps":30,"duration":6}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"layer_add","arguments":{"type":"shape","name":"Card","shape":"rect","width":420,"height":240,"radius":28,"fill":{"type":"linear","angle":35,"stops":[{"at":0,"color":"#ff3366"},{"at":1,"color":"#00ccff"}]},"position":[640,360]}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"keyframe_set","arguments":{"layer":"Card","property":"transform.scale","time":0,"value":[0.4,0.4],"ease":"backOut"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"keyframe_set","arguments":{"layer":"Card","property":"transform.scale","time":1,"value":[1,1],"ease":"easeOut"}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"still","arguments":{"at":1.2,"out":"/tmp/film/poster.png"}}}
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"render","arguments":{"out":"/tmp/film/film.mp4","crf":22,"jobs":3}}}
```

Each response carries human-readable JSON in `content[0].text` and, for objects, the same data in `structuredContent`.

## Tips for agents

1. Call `schema` once, then keep the relevant subset in context.
2. Use `batch` to build a composition in one round trip; refer to layers by name.
3. Render a `still` at a representative time before rendering the full video.
4. Keep layers on the composition timeline (`start`, `duration`), not layer-local keyframe times.
5. Use `validate` after hand-editing `project.json`.
6. `render` is synchronous from the client's point of view; pass a progress token if your client supports it.
7. Output paths are resolved against the server's working directory unless absolute.
