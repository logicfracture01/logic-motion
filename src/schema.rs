//! Machine-readable format reference. Kept in sync with `src/project.rs`.

use crate::json::Json;
use crate::project::{
    BLENDS, FITS, FONT_WEIGHTS, LAYER_TYPES, MASK_KINDS, MASK_MODES, PARTICLE_SHAPES, SHAPE_KINDS,
    TEXT_ALIGNS, TEXT_BASELINES, TEXT_RANGE_UNITS, VERSION,
};

fn strings(items: &[&str]) -> Json {
    Json::Arr(items.iter().map(|s| Json::str(*s)).collect())
}

pub fn schema_json() -> String {
    let mut s = Json::obj();
    s.set("version", Json::Int(VERSION))
        .set("layerTypes", strings(LAYER_TYPES))
        .set("shapeKinds", strings(SHAPE_KINDS))
        .set("maskKinds", strings(MASK_KINDS))
        .set("maskModes", strings(MASK_MODES))
        .set("fits", strings(FITS))
        .set("particleShapes", strings(PARTICLE_SHAPES))
        .set("textRangeUnits", strings(TEXT_RANGE_UNITS))
        .set("blends", strings(BLENDS))
        .set("textAligns", strings(TEXT_ALIGNS))
        .set("textBaselines", strings(TEXT_BASELINES))
        .set("fontWeights", strings(FONT_WEIGHTS));
    s.set(
        "time",
        Json::str("seconds; keyframes use composition time"),
    )
    .set(
        "properties",
        strings(&[
            "transform.position",
            "transform.anchor",
            "transform.scale",
            "transform.rotation",
            "transform.opacity",
            "transform.z",
            "text.size",
            "text.letterSpacing",
            "text.lineHeight",
            "text.maxWidth",
            "shape.width",
            "shape.height",
            "shape.trim.start",
            "shape.trim.end",
            "shape.trim.offset",
            "effects[0].amount",
            "masks[0].feather",
            "masks[0].opacity",
            "audio.volume",
            "camera.zoom",
            "camera.focus",
            "camera.aperture",
        ]),
    );
    s.stringify()
}
