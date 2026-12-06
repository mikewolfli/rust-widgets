//! Theme demo: opens a real window parked on Theme.
//!
//! Run with `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin theme`.
//! Add `-- --dark` to start in the dark palette.

use atlas_console_demo::app;
use atlas_console_demo::screens::ScreenId;

fn main() {
    app::run_screen(ScreenId::Theme);
}
