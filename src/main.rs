//! logic-motion — dependency-free Rust motion-graphics engine.

mod anim;
mod cli;
mod color;
mod easing;
mod effects;
mod expr;
mod json;
mod layers;
mod media;
mod path;
mod project;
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
