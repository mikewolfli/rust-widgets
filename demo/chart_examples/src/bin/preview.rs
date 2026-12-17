//! Renders the chart examples window offscreen in both appearances.
//!
//! Output is binary PPM (`P6`) written to `target/demo-preview/`. Any image tool can read it
//! (`sips -s format png`, ImageMagick, PIL).

use std::path::PathBuf;

use chart_examples_demo::app;

fn main() {
    let dir = PathBuf::from("target/demo-preview");
    let width = app::WINDOW_WIDTH;
    let height = app::WINDOW_HEIGHT;
    match preview_common::write_previews(&dir, width, height, "chart-examples-demo", |dark| {
        app::render_offscreen(dark, width, height)
    }) {
        Ok(written) => {
            for path in written {
                println!("wrote {path} ({width}x{height})");
            }
        }
        Err(error) => {
            eprintln!("[preview] {error}");
            std::process::exit(1);
        }
    }
}
