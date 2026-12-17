// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Gallery-style composite chart gallery.
//!
//! Every scene is rendered through the composed plot models (`Plot2D`, `PolarChart`, `PlotFigure`)
//! rather than a single sub-item, so the SVGs show axes, ticks, grid, legend and data together the
//! way the reference gallery screenshots do. Output goes to `target/plots_demo/composite/`.

#[path = "common/composite_scenes.rs"]
mod composite_scenes;

use std::fs;
use std::path::Path;

pub use composite_scenes::*;

pub fn run() {
    let dir = Path::new("target/plots_demo/composite");
    let _ = fs::create_dir_all(dir);
    let scenes = render_all();
    for (name, svg) in &scenes {
        let _ = fs::write(dir.join(format!("{name}.svg")), svg);
    }
    println!("charts gallery wrote {} SVG files to {}", scenes.len(), dir.display());
}

fn main() {
    run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_composite_scene_renders_composite_svg_content() {
        for (name, svg) in render_all() {
            assert!(svg.starts_with("<svg"), "{name} must export an SVG document");
            assert!(svg.trim_end().ends_with("</svg>"), "{name} must close its SVG document");
            assert!(
                svg.contains("<text") || svg.contains("data-text=\"1\""),
                "{name} must carry axis/label text"
            );
            assert!(svg.len() > 500, "{name} must paint real content");
        }
    }

    #[test]
    fn three_d_live_and_interaction_scenes_paint_content() {
        for name in [
            "surface_3d",
            "enrichments_3d",
            "oscilloscope",
            "realtime",
            "multi_axes",
            "dials_compass",
            "interaction",
        ] {
            let scene = render_all()
                .into_iter()
                .find(|(stem, _)| *stem == name)
                .map(|(_, svg)| svg)
                .unwrap_or_default();
            assert!(scene.starts_with("<svg"), "{name} must export an SVG document");
            assert!(scene.len() > 1000, "{name} must paint real content");
        }
    }

    #[test]
    fn bar_and_box_scenes_carry_legends_and_axes() {
        let bars = render_grouped_bars();
        for label in ["Bar 0", "Bar 1", "Bar 2"] {
            assert!(bars.contains(label), "grouped bar legend entry {label} is missing");
        }
        let box_plot = render_box_chart();
        for label in ["Pre-computed", "Calculated"] {
            assert!(box_plot.contains(label), "box legend entry {label} is missing");
        }
    }

    #[test]
    fn polar_scene_draws_plain_degree_labels_and_legend() {
        let polar = render_polar();
        for label in ["90", "180", "270", "Spiral", "Rose"] {
            assert!(polar.contains(label), "polar scene missing {label}");
        }
    }
}
