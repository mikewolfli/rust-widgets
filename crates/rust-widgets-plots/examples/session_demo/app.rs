//! High-level stateful session demo (B33-M18-04).
//!
//! Shows a scripted view built through `PlotSession`: styled curves, bars and a
//! scatter series are lowered to `items` primitives and exported through the
//! existing `Plot2D` SVG path. The scripted session model is a convenience layer
//! over the composable `Plot2D` model, not a parallel renderer.

use std::fs;
use std::path::Path;

use rust_widgets_plots::engine::legend::{LegendModel, PlotLegendItem};
use rust_widgets_plots::engine::session::PlotSession;

/// Builds the scripted session with its interactive legend item attached.
pub fn build_session() -> PlotSession {
    let mut session = PlotSession::new();
    session.set_title("Scripted session");
    session.set_grid_enabled(true);
    session.set_legend_visible(true);
    let wave: Vec<(f64, f64)> = (0..=40)
        .map(|index| {
            let x = index as f64 * 0.25;
            (x, (x * 2.0).sin())
        })
        .collect();
    let _ = session.plot_styled("sine", wave.clone(), "#1d70b8 - o size=4");
    let _ = session.bar("bars", vec![(0.0, 0.4), (2.0, 0.9), (4.0, 0.6), (6.0, 1.2), (8.0, 0.8)]);
    let _ = session.scatter_styled(
        "peaks",
        vec![(1.57, 1.0), (4.71, -1.0), (7.85, 1.0)],
        "orange * size=6",
    );
    let mut legend = PlotLegendItem::new(LegendModel::new());
    legend.set_interactive(true);
    legend.set_draggable(true);
    session.current_axes_mut().attach_legend_item(legend);
    session
}

/// Builds the scripted demo SVG.
pub fn render_frame() -> String {
    build_session().render_svg(560, 300)
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let svg = render_frame();
    let path = dir.join("session_demo.svg");
    let _ = fs::write(&path, svg);
    println!("session demo wrote {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_demo_renders_scripted_view() {
        let svg = render_frame();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("Scripted session"));
        assert!(svg.contains("sine"));
        assert!(svg.contains("<path"));
        assert!(svg.contains("<rect"));
    }

    #[test]
    fn session_demo_attaches_the_interactive_legend_item() {
        let session = build_session();
        let axes = session.current_axes();
        assert!(axes.is_legend_item_attached());
        let legend = axes.legend_item().expect("the legend item stays attached");
        assert!(legend.is_interactive());
        assert!(legend.is_draggable());
        assert!(!legend.entries().is_empty());
    }
}
