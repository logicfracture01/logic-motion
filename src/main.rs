//! logic-motion — dependency-free Rust motion-graphics engine.

mod cli;
mod color;
mod easing;
mod json;
mod path;
mod project;
mod schema;
mod util;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = cli::run(&argv);
    if code != 0 {
        std::process::exit(code);
    }
}
