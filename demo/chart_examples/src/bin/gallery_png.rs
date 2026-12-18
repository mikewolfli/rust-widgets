//! Exports a six-scene chart gallery contact sheet to `docs/screenshots/charts-gallery.png`.
//!
//! Usage:
//! ```text
//! cargo run --manifest-path demo/chart_examples/Cargo.toml --bin gallery_png
//! ```

use std::path::Path;

use chart_examples_demo::scenes;

fn main() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/screenshots/charts-gallery.png");
    match scenes::export_gallery_png(&path) {
        Ok(()) => println!("wrote {}", path.display()),
        Err(error) => {
            eprintln!("[gallery_png] {error}");
            std::process::exit(1);
        }
    }
}
