//! logic-motion — dependency-free Rust motion-graphics engine.

mod anim;
mod assets;
mod audio;
mod captions;
mod checkpoint;
mod cli;
mod color;
mod easing;
mod effects;
mod expr;
mod ffmpeg;
mod fonts;
mod json;
mod layers;
mod limiter;
mod mcp;
mod media;
mod ops;
mod path;
mod project;
mod render;
mod scene;
mod schema;
mod util;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = cli::run(&argv);
    if code != 0 {
        std::process::exit(code);
    }
}
