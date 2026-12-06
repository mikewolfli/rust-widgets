//! Dashboard demo: opens a real window parked on Dashboard.
//!
//! Run with `cargo run --manifest-path demo/atlas_console/Cargo.toml --bin dashboard`.
//! Add `-- --dark` for the dark palette.

use atlas_console_demo::app;
use atlas_console_demo::screens::ScreenId;

fn main() {
    app::run_screen(ScreenId::Dashboard);
}
