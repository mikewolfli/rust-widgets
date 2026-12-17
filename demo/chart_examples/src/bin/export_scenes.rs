//! Exports every composed chart scene to `target/chart_examples_svg/` as an SVG document.
//!
//! Usage:
//! ```text
//! cargo run --manifest-path demo/chart_examples/Cargo.toml --bin export_scenes
//! ```

use std::path::PathBuf;

use chart_examples_demo::scenes;

fn main() {
    let dir = PathBuf::from("target/chart_examples_svg");
    match scenes::export_all_svgs(&dir) {
        Ok(written) => {
            for path in written {
                println!("wrote {path}");
            }
        }
        Err(error) => {
            eprintln!("[export_scenes] {error}");
            std::process::exit(1);
        }
    }
}
