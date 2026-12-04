//! Machine-readable format reference. Kept in sync with `src/project.rs`.
//! Counterpart of `src/schema.js`.

use crate::effects::{EffectKind, ParamDefault, EFFECTS};
use crate::json::Json;
use crate::project::{
    BLENDS, FITS, LAYER_TYPES, MASK_KINDS, MASK_MODES, PARTICLE_SHAPES, SHAPE_KINDS, TEXT_ALIGNS,
    TEXT_BASELINES, VERSION,
};

fn strings(items: &[&str]) -> Json {
    Json::Arr(items.iter().map(|s| Json::str(*s)).collect())
}

fn obj(pairs: Vec<(&str, Json)>) -> Json {
    let mut out = Json::obj();
    for (key, value) in pairs {
        out.set(key, value);
    }
    out
}

fn effect_help(name: &str) -> &'static str {
    match name {
        "blur" => "Gaussian blur in pixels",
        "shadow" => "Drop shadow",
        "glow" => "Outer glow around the layer's alpha",
        "brightness" => "1 = normal, 0 = black, 2 = double",
        "contrast" => "1 = normal",
        "saturation" => "0 = greyscale, 1 = normal, 2 = vivid",
        "hue" => "Hue rotation in degrees",
        "grayscale" => "0..1",
        "sepia" => "0..1",
        "invert" => "0..1",
        "tint" => "Mix a colour into the layer",
        "grain" => "Film grain",
        "outline" => "Stroke around the layer's alpha (layer style)",
        "innerShadow" => "Shadow inside the layer's alpha (layer style)",
        "posterize" => "Reduce each colour channel to N levels",
        _ => "",
    }
}

fn effect_docs() -> Json {
    let mut out = Json::obj();
    for (name, def) in EFFECTS {
        let mut params = Json::obj();
        for (key, default) in def.params {
            let value = match default {
                ParamDefault::Num(n) => Json::num(*n),
                ParamDefault::Str(s) => Json::str(*s),
            };
            params.set(key, value);
        }
        let kind = match def.kind {
            EffectKind::Color => "color",
            EffectKind::Filter => "filter",
        };
        let mut doc = Json::obj();
        doc.set("kind", Json::str(kind))
            .set("params", params)
            .set("help", Json::str(effect_help(name)));
        out.set(name, doc);
    }
    out
}

pub fn schema_json() -> String {
    let mut s = Json::obj();
    s.set("name", Json::str("logic-motion"))
        .set("version", Json::Int(VERSION))
        .set(
            "description",
            Json::str(
                "A non-destructive motion-graphics composition format rendered to video with SVG + ffmpeg. \
                 One JSON project holds compositions; each composition holds a stack of layers with keyframes, \
                 expressions, masks, mattes, blend modes, effects and audio.",
            ),
        )
        .set(
            "units",
            obj(vec![
                (
                    "time",
                    Json::str("seconds (numbers or strings such as 1.5, 2s, 1m30s, 00:01:30.5)"),
                ),
                (
                    "size",
                    Json::str("pixels; composition coordinates have origin at the top-left"),
                ),
                ("rotation", Json::str("degrees, clockwise")),
                ("opacity", Json::str("0..1")),
            ]),
        )
        .set(
            "project",
            obj(vec![
                ("file", Json::str("project.json")),
                (
                    "fields",
                    obj(vec![
                        ("version", Json::str("number (1)")),
                        ("name", Json::str("string")),
                        (
                            "settings",
                            obj(vec![
                                (
                                    "jobs",
                                    Json::str("number of parallel render workers (0 = auto)"),
                                ),
                                ("cache", Json::str("cache directory name")),
                            ]),
                        ),
                        (
                            "comps",
                            Json::str("array of composition objects (at least one)"),
                        ),
                    ]),
                ),
            ]),
        )
        .set(
            "composition",
            obj(vec![(
                "fields",
                obj(vec![
                    (
                        "id",
                        Json::str(
                            "string matching [A-Za-z0-9_.-]+ (used by --comp and precomp layers)",
                        ),
                    ),
                    ("name", Json::str("string")),
                    ("width", Json::str("integer >= 2")),
                    ("height", Json::str("integer >= 2")),
                    ("fps", Json::str("positive number")),
                    ("duration", Json::str("positive number (seconds)")),
                    (
                        "background",
                        Json::str(
                            "colour \"#rrggbb\" or gradient {type:\"linear\"|\"radial\", angle, stops:[{at,color,opacity}]}",
                        ),
                    ),
                    (
                        "effects",
                        Json::str("optional array of effects applied to the whole composition"),
                    ),
                    (
                        "vignette",
                        Json::str("optional true or {amount:0..1, color, start:0..1}"),
                    ),
                    (
                        "grain",
                        Json::str("optional true or {amount:0..1, seed, scale}"),
                    ),
                    (
                        "posterizeTime",
                        Json::str(
                            "optional frame rate for time quantisation (e.g. 12 for a stop-motion look)",
                        ),
                    ),
                    (
                        "markers",
                        Json::str("optional array of {time, name, duration, color} timeline markers"),
                    ),
                    ("layers", Json::str("array of layers, bottom-most first")),
                ]),
            )]),
        )
        .set("layer", layer_schema())
        .set("animatable_properties", animatable_properties())
        .set(
            "keyframes",
            obj(vec![
                (
                    "shape",
                    Json::str("[{t: 0, v: 0, ease: 'easeOut'}, {t: 1, v: 100}]"),
                ),
                (
                    "time",
                    Json::str("composition time in seconds (t is not layer-relative)"),
                ),
                (
                    "ease",
                    Json::str("applies to the segment that starts at that keyframe"),
                ),
                (
                    "easings",
                    strings(&[
                        "linear",
                        "ease",
                        "easeIn",
                        "easeOut",
                        "easeInOut",
                        "expoOut",
                        "backOut",
                        "hold",
                        "[x1,y1,x2,y2]",
                    ]),
                ),
                (
                    "note",
                    Json::str(
                        "A keyframe list overrides the static value. Setting a keyframe does not remove the static value.",
                    ),
                ),
            ]),
        )
        .set("expressions", expressions_schema())
        .set("effects", effect_docs())
        .set(
            "masks",
            obj(vec![
                ("kinds", strings(MASK_KINDS)),
                ("modes", strings(MASK_MODES)),
                (
                    "fields",
                    obj(vec![
                        ("kind", Json::str("rect | ellipse | path")),
                        ("width", Json::str("pixels")),
                        ("height", Json::str("pixels")),
                        ("radius", Json::str("rect corner radius")),
                        (
                            "path",
                            Json::str("SVG path data (0..100 box scaled to width/height)"),
                        ),
                        ("feather", Json::str("blur in pixels (animatable)")),
                        ("opacity", Json::str("0..1 (animatable)")),
                        ("inverted", Json::str("boolean")),
                        ("offset", Json::str("[x, y] from the layer anchor")),
                    ]),
                ),
                (
                    "note",
                    Json::str(
                        "Masks are in layer-local space centred on the anchor. Multiple add/subtract masks combine; intersect masks nest.",
                    ),
                ),
            ]),
        )
        .set("blends", strings(BLENDS))
        .set(
            "text",
            obj(vec![
                ("aligns", strings(TEXT_ALIGNS)),
                ("baselines", strings(TEXT_BASELINES)),
                ("fonts", Json::str("run `lm fonts` for installed families")),
            ]),
        )
        .set("examples", examples_schema())
        .set(
            "cli",
            obj(vec![
                (
                    "init",
                    Json::str("lm init [dir] --name Trailer --size 1920x1080 --fps 30 --duration 10"),
                ),
                (
                    "add_text",
                    Json::str(
                        "lm layer add text --text 'Hello' --font Arvo --size 120 --color '#fff' --position 960,540",
                    ),
                ),
                (
                    "add_shape",
                    Json::str(
                        "lm layer add shape --shape star --width 300 --height 300 --fill '#ffcc00' --position 960,540",
                    ),
                ),
                (
                    "add_video",
                    Json::str("lm layer add video --src clip.mp4 --fit cover --at 1 --duration 4"),
                ),
                (
                    "add_camera",
                    Json::str("lm layer add camera Cam --zoom 900 --focus 800 --aperture 16 --z 0"),
                ),
                (
                    "add_particles",
                    Json::str(
                        "lm layer add particles Sparks --count 80 --life 2 --velocity 0,-120 --spread 35 --particle-color '#ffcc00'",
                    ),
                ),
                (
                    "add_text_on_path",
                    Json::str(
                        "lm layer add text Arc --text 'Around the bend' --text-path 'M 0 100 Q 200 0 400 100' --path-offset 5",
                    ),
                ),
                (
                    "add_animator",
                    Json::str(
                        "lm layer add text Wave --text 'WAVE' --animators '[{\"basedOn\":\"characters\",\"range\":{\"start\":0,\"end\":60},\"properties\":{\"position\":[0,-30],\"opacity\":0.1}}]'",
                    ),
                ),
                (
                    "add_trim",
                    Json::str(
                        "lm layer add shape Ring --kind ellipse --width 300 --height 300 --stroke '#fff' --stroke-width 8 --trim 0,100",
                    ),
                ),
                ("marker", Json::str("lm marker add 2.5 --name Beat")),
                (
                    "animate",
                    Json::str("lm key set <layer> transform.rotation 0 -8 --ease easeOut"),
                ),
                (
                    "expression",
                    Json::str("lm expr set <layer> transform.rotation 't*45'"),
                ),
                (
                    "render",
                    Json::str("lm render --scale 1 --crf 20 -o out.mp4"),
                ),
                (
                    "still",
                    Json::str("lm still --at 1.5 --scale 0.5 -o frame.png"),
                ),
                ("agent", Json::str("lm schema --json; lm mcp")),
            ]),
        );
    let mut out = s.pretty();
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

fn layer_schema() -> Json {
    obj(vec![
        ("types", strings(LAYER_TYPES)),
        (
            "common",
            obj(vec![
                (
                    "id",
                    Json::str("string, generated; stable reference for edits"),
                ),
                ("name", Json::str("string")),
                (
                    "type",
                    Json::str("solid | shape | text | image | video | precomp | audio"),
                ),
                (
                    "start",
                    Json::str("composition time where the layer becomes visible (seconds)"),
                ),
                (
                    "duration",
                    Json::str("visible length in composition time (seconds)"),
                ),
                (
                    "in",
                    Json::str("source in-point for video/audio (seconds)"),
                ),
                (
                    "speed",
                    Json::str(
                        "playback speed for video/audio/precomp; 1 = normal, 0.5 = half speed",
                    ),
                ),
                (
                    "enabled",
                    Json::str("boolean; false hides visuals and mutes audio"),
                ),
                (
                    "blend",
                    Json::str(format!("one of {}", BLENDS.join(", "))),
                ),
                (
                    "parent",
                    Json::str("layer id whose transform is inherited, or null"),
                ),
                (
                    "transform",
                    obj(vec![
                        (
                            "anchor",
                            Json::str("[x, y] anchor point in local pixels; also shifts the content"),
                        ),
                        (
                            "position",
                            Json::str("[x, y] composition position of the anchor"),
                        ),
                        ("scale", Json::str("[x, y] scale (1 = original)")),
                        ("rotation", Json::str("degrees")),
                        ("opacity", Json::str("0..1")),
                        (
                            "z",
                            Json::str(
                                "depth for 2.5D camera sorting and depth of field (pixels, 0 = the default plane)",
                            ),
                        ),
                    ]),
                ),
                (
                    "guide",
                    Json::str("boolean; true renders the layer as a non-visible guide (not composited)"),
                ),
                (
                    "solo",
                    Json::str("boolean; when any visual layer is solo, only solo layers are rendered"),
                ),
                (
                    "posterizeTime",
                    Json::str("optional frame rate for this layer's time (overrides the composition)"),
                ),
                (
                    "motionBlur",
                    Json::str("{enabled, shutter:0..2, samples:2..16} or true; sub-frame ghosting"),
                ),
                (
                    "markers",
                    Json::str("array of {time, name, duration, color} on the layer timeline"),
                ),
                (
                    "keyframes",
                    Json::str("object mapping property path -> [{t, v, ease}] (composition time)"),
                ),
                (
                    "expressions",
                    Json::str("object mapping property path -> JavaScript expression string"),
                ),
                ("effects", Json::str("array of {type, ...params} (see effects)")),
                ("masks", Json::str("array of mask objects (see masks)")),
                (
                    "matte",
                    Json::str(
                        "null or {source:\"layerId\", mode:\"alpha\"|\"luma\"} — the source layer is used as a track matte",
                    ),
                ),
            ]),
        ),
        (
            "text",
            obj(vec![
                ("value", Json::str("string (\\n for line breaks)")),
                (
                    "font",
                    Json::str("font family, e.g. \"Arvo\", \"Droid Sans\" (see lm fonts)"),
                ),
                ("size", Json::str("font size in pixels")),
                ("weight", Json::str("normal | bold | 100..900")),
                ("style", Json::str("normal | italic")),
                ("color", Json::str("#rrggbb")),
                ("align", strings(TEXT_ALIGNS)),
                ("baseline", strings(TEXT_BASELINES)),
                ("lineHeight", Json::str("multiple of font size (1.2)")),
                ("letterSpacing", Json::str("pixels")),
                (
                    "maxWidth",
                    Json::str("null or wrap width in pixels (approximate metrics)"),
                ),
                ("stroke", Json::str("null or {color, width}")),
                (
                    "shadow",
                    Json::str("null or {color, dx, dy, blur, opacity}"),
                ),
                (
                    "path",
                    Json::str(
                        "null or SVG path data; lays the text out along the path (text on path)",
                    ),
                ),
                (
                    "pathOffset",
                    Json::str("percent along the path (0..100, can animate)"),
                ),
                (
                    "animators",
                    Json::str(
                        "array of per-character/word/line animators: {basedOn, range:{start,end,offset,ease}, properties:{position,scale,rotation,opacity,color,tracking,blur}}",
                    ),
                ),
            ]),
        ),
        (
            "solid",
            obj(vec![
                ("width", Json::str("pixels")),
                ("height", Json::str("pixels")),
                ("color", Json::str("#rrggbb")),
                ("radius", Json::str("corner radius")),
            ]),
        ),
        (
            "shape",
            obj(vec![
                ("kind", strings(SHAPE_KINDS)),
                ("width", Json::str("pixels")),
                ("height", Json::str("pixels")),
                ("radius", Json::str("corner radius for rect")),
                ("sides", Json::str("polygon/star side count")),
                ("innerRadius", Json::str("star inner radius 0..1")),
                (
                    "points",
                    Json::str("optional [[x,y], ...] in local pixels (polygon/star/line)"),
                ),
                (
                    "path",
                    Json::str(
                        "SVG path data, designed in a 0..100 box that is scaled to width/height (kind \"path\")",
                    ),
                ),
                (
                    "fill",
                    Json::str("colour or gradient object; \"none\" for no fill"),
                ),
                ("stroke", Json::str("colour or null")),
                ("strokeWidth", Json::str("pixels")),
                ("dash", Json::str("stroke-dasharray, e.g. \"12 6\"")),
                ("linecap", Json::str("butt | round | square")),
                ("offset", Json::str("[x, y] offset from the anchor")),
                (
                    "trim",
                    Json::str("{start:0..100, end:0..100, offset:0..100} — trim paths (draw-on effect)"),
                ),
                (
                    "repeat",
                    Json::str(
                        "{count, offset:[x,y], rotation, scale:[x,y], opacity} — shape repeater",
                    ),
                ),
            ]),
        ),
        (
            "camera",
            obj(vec![
                (
                    "zoom",
                    Json::str("focal length in pixels (1000 = neutral)"),
                ),
                (
                    "focus",
                    Json::str("distance from the camera to the focal plane (pixels)"),
                ),
                (
                    "aperture",
                    Json::str("depth-of-field strength; 0 disables it"),
                ),
                (
                    "note",
                    Json::str(
                        "A camera layer projects all layers by transform.z and sorts them back-to-front.",
                    ),
                ),
            ]),
        ),
        (
            "particles",
            obj(vec![
                ("count", Json::str("1..1000")),
                ("life", Json::str("particle lifetime in seconds")),
                ("size", Json::str("base particle size in pixels")),
                ("sizeVariance", Json::str("0..1 random size variation")),
                (
                    "colors",
                    Json::str("array of colours (or color for one)"),
                ),
                (
                    "velocity",
                    Json::str("[x, y] base velocity in pixels/second"),
                ),
                ("spread", Json::str("emission cone in degrees")),
                (
                    "gravity",
                    Json::str("[x, y] acceleration in pixels/second^2"),
                ),
                (
                    "emitter",
                    Json::str("[x, y] emission offset from the anchor"),
                ),
                ("jitter", Json::str("random spawn jitter in pixels")),
                ("shape", strings(PARTICLE_SHAPES)),
                ("seed", Json::str("deterministic seed")),
            ]),
        ),
        (
            "adjustment",
            obj(vec![(
                "note",
                Json::str(
                    "An adjustment layer applies its effects (and opacity) to everything below it in the stack.",
                ),
            )]),
        ),
        (
            "media",
            obj(vec![
                (
                    "src",
                    Json::str("path to a video/image file (relative to project.json or absolute)"),
                ),
                ("width", Json::str("display width in pixels")),
                ("height", Json::str("display height in pixels")),
                ("fit", strings(FITS)),
                (
                    "note",
                    Json::str("image and video layers both use layer.media"),
                ),
            ]),
        ),
        (
            "precomp",
            obj(vec![
                (
                    "comp",
                    Json::str(
                        "id of another composition; it is rendered live inside this layer",
                    ),
                ),
                (
                    "note",
                    Json::str(
                        "position/scale/rotation/speed/in animate the nested composition",
                    ),
                ),
            ]),
        ),
        (
            "audio",
            obj(vec![
                (
                    "src",
                    Json::str("path to an audio or video file (audio layers only)"),
                ),
                (
                    "volume",
                    Json::str("gain; 0 = silent, 1 = unchanged"),
                ),
                ("enabled", Json::str("boolean")),
                ("fadeIn", Json::str("seconds")),
                ("fadeOut", Json::str("seconds")),
                (
                    "note",
                    Json::str(
                        "video layers that have audio also accept layer.audio {enabled, volume, fadeIn, fadeOut}",
                    ),
                ),
            ]),
        ),
    ])
}

fn animatable_properties() -> Json {
    obj(vec![
        (
            "common",
            strings(&[
                "transform.position",
                "transform.anchor",
                "transform.scale",
                "transform.rotation",
                "transform.opacity",
                "transform.z",
            ]),
        ),
        (
            "text",
            strings(&[
                "text.size",
                "text.letterSpacing",
                "text.lineHeight",
                "text.maxWidth",
                "text.pathOffset",
                "text.animators[<index>].range.start",
                "text.animators[<index>].range.end",
                "text.animators[<index>].range.offset",
                "text.animators[<index>].properties.position",
                "text.animators[<index>].properties.scale",
                "text.animators[<index>].properties.rotation",
                "text.animators[<index>].properties.opacity",
                "text.animators[<index>].properties.tracking",
                "text.animators[<index>].properties.blur",
            ]),
        ),
        (
            "shape",
            strings(&[
                "shape.width",
                "shape.height",
                "shape.radius",
                "shape.strokeWidth",
                "shape.trim.start",
                "shape.trim.end",
                "shape.trim.offset",
                "shape.repeat.opacity",
            ]),
        ),
        (
            "camera",
            strings(&["camera.zoom", "camera.focus", "camera.aperture"]),
        ),
        (
            "particles",
            strings(&[
                "particles.count",
                "particles.life",
                "particles.size",
                "particles.sizeVariance",
                "particles.opacity",
                "particles.spread",
                "particles.jitter",
                "particles.rotation",
            ]),
        ),
        (
            "solid",
            strings(&["solid.width", "solid.height", "solid.radius"]),
        ),
        ("media", strings(&["media.width", "media.height"])),
        ("audio", strings(&["audio.volume"])),
        ("effects", strings(&["effects[<index>].<numeric param>"])),
        (
            "masks",
            strings(&[
                "masks[<index>].feather",
                "masks[<index>].opacity",
                "masks[<index>].width",
                "masks[<index>].height",
            ]),
        ),
        (
            "aliases",
            obj(vec![
                ("position", Json::str("transform.position")),
                ("anchor", Json::str("transform.anchor")),
                ("scale", Json::str("transform.scale")),
                ("rotation", Json::str("transform.rotation")),
                ("opacity", Json::str("transform.opacity")),
                ("volume", Json::str("audio.volume")),
                ("size", Json::str("text.size")),
                ("tracking", Json::str("text.letterSpacing")),
            ]),
        ),
    ])
}

fn expressions_schema() -> Json {
    obj(vec![
        (
            "variables",
            obj(vec![
                ("t", Json::str("composition time (seconds)")),
                ("lt", Json::str("layer-local time (t - start)")),
                ("dur", Json::str("layer duration")),
                ("start", Json::str("layer start")),
                ("speed", Json::str("layer speed")),
                ("fps", Json::str("composition frame rate")),
                ("w", Json::str("composition width")),
                ("h", Json::str("composition height")),
                (
                    "value",
                    Json::str("the static or keyframed value being overridden"),
                ),
                ("index", Json::str("layer index")),
                ("layer", Json::str("the layer object")),
                ("comp", Json::str("the composition object")),
                ("thisComp", Json::str("the composition object")),
                ("thisLayer", Json::str("the current layer object")),
                (
                    "compLayer(idOrName)",
                    Json::str("another layer in the composition, or null; otherLayer is an alias"),
                ),
                (
                    "markers",
                    Json::str("the layer's markers, or the composition's when it has none"),
                ),
                (
                    "marker",
                    Json::str("{nearest(t), before(t), after(t), at(t), named(name), list}"),
                ),
            ]),
        ),
        (
            "functions",
            strings(&[
                "sin cos tan abs floor ceil round min max pow sqrt atan2 exp log",
                "lerp(a,b,t) clamp(x,lo,hi) smoothstep(a,b,x)",
                "linear(t,t0,t1,v0,v1) ease(t,t0,t1,v0,v1,style)",
                "loop(t,duration) pingpong(t,duration)",
                "wiggle(freq,amp,seed) noise(x,seed) random(seed,i) seedRandom(seed)",
                "valueAt(propertyPath, time?)",
                "compLayer('id') otherLayer('id') marker.nearest(t)",
                "deg(radians) rad(degrees) PI TAU Math",
            ]),
        ),
        (
            "examples",
            strings(&[
                "wiggle(2, 12) — shake",
                "t * 45 — spin 45° per second",
                "clamp((t-0.5)/0.8, 0, 1) — fade in from 0.5s over 0.8s",
                "Math.sin(t*4)*30 — oscillate",
                "valueAt('transform.position')[0] + 40",
            ]),
        ),
        (
            "note",
            Json::str(
                "Expressions are evaluated as JavaScript with the listed names in scope. They run locally; only use projects you trust.",
            ),
        ),
    ])
}

fn examples_schema() -> Json {
    let mut title = Json::obj();
    title
        .set("type", Json::str("text"))
        .set("name", Json::str("Title"))
        .set("start", Json::Int(0))
        .set("duration", Json::Int(4))
        .set(
            "text",
            obj(vec![
                ("value", Json::str("LOGIC MOTION")),
                ("font", Json::str("Arvo")),
                ("size", Json::Int(140)),
                ("weight", Json::str("bold")),
                ("color", Json::str("#ffffff")),
                ("align", Json::str("center")),
                ("baseline", Json::str("middle")),
            ]),
        )
        .set(
            "transform",
            obj(vec![(
                "position",
                Json::Arr(vec![Json::Int(960), Json::Int(500)]),
            )]),
        )
        .set(
            "keyframes",
            obj(vec![(
                "transform.rotation",
                Json::Arr(vec![
                    obj(vec![
                        ("t", Json::Int(0)),
                        ("v", Json::Int(-4)),
                        ("ease", Json::str("easeOut")),
                    ]),
                    obj(vec![("t", Json::Int(1)), ("v", Json::Int(0))]),
                ]),
            )]),
        )
        .set(
            "expressions",
            obj(vec![(
                "transform.opacity",
                Json::str("clamp(t/0.6, 0, 1)"),
            )]),
        );

    let mut rule = Json::obj();
    rule.set("type", Json::str("shape"))
        .set("name", Json::str("Rule"))
        .set("start", Json::num(0.3))
        .set("duration", Json::num(3.7))
        .set(
            "shape",
            obj(vec![
                ("kind", Json::str("rect")),
                ("width", Json::Int(900)),
                ("height", Json::Int(8)),
                ("fill", Json::str("#ff3366")),
            ]),
        )
        .set(
            "transform",
            obj(vec![(
                "position",
                Json::Arr(vec![Json::Int(960), Json::Int(600)]),
            )]),
        )
        .set(
            "keyframes",
            obj(vec![(
                "transform.scale",
                Json::Arr(vec![
                    obj(vec![
                        ("t", Json::num(0.3)),
                        ("v", Json::Arr(vec![Json::Int(0), Json::Int(1)])),
                        ("ease", Json::str("expoOut")),
                    ]),
                    obj(vec![
                        ("t", Json::Int(1)),
                        ("v", Json::Arr(vec![Json::Int(1), Json::Int(1)])),
                    ]),
                ]),
            )]),
        );

    let mut comp = Json::obj();
    comp.set("id", Json::str("main"))
        .set("name", Json::str("Main"))
        .set("width", Json::Int(1920))
        .set("height", Json::Int(1080))
        .set("fps", Json::Int(30))
        .set("duration", Json::Int(4))
        .set("background", Json::str("#0b0b12"))
        .set("layers", Json::Arr(vec![title, rule]));

    let mut example = Json::obj();
    example.set("comps", Json::Arr(vec![comp]));
    obj(vec![("title_card", example)])
}
