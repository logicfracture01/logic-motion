//! logic-motion — dependency-free Rust motion-graphics engine.
//!
//! The binary target is a thin wrapper over [`cli::run`]; everything else lives
//! here so the parity test suite can exercise the engine directly.

pub mod anim;
pub mod assets;
pub mod audio;
pub mod captions;
pub mod checkpoint;
pub mod cli;
pub mod color;
pub mod easing;
pub mod effects;
pub mod expr;
pub mod ffmpeg;
pub mod fonts;
pub mod json;
pub mod layers;
pub mod limiter;
pub mod mcp;
pub mod media;
pub mod ops;
pub mod path;
pub mod project;
pub mod render;
pub mod scene;
pub mod schema;
pub mod util;
