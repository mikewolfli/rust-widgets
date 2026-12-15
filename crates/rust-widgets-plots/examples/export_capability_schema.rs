// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Exports the combined capability schema after explicitly installing the plots extension.
//!
//! Usage:
//!   cargo run --manifest-path crates/rust-widgets-plots/Cargo.toml --example export_capability_schema [-- <path>]

use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let factory = rust_widgets::widget::capability::WidgetFactory::new_with_extensions(&[
        rust_widgets_plots::install,
    ])
    .map_err(|error| error.to_string())?;
    let json = rust_widgets::widget::capability::all_capability_manifests_json(&factory)
        .map_err(|error| error.to_string())?;
    let path = std::env::args().nth(1).map(PathBuf::from);
    if let Some(path) = path {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, &json)?;
        println!("wrote {} ({} bytes)", path.display(), json.len());
    } else {
        println!("{json}");
    }
    Ok(())
}
