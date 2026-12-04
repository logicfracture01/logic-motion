//! logic-motion — dependency-free Rust motion-graphics engine.

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = logic_motion::cli::run(&argv);
    if code != 0 {
        std::process::exit(code);
    }
}
