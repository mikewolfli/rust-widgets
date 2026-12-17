//! Figure feature demo: renders a multi-plot figure and interactive parasite axes to SVG.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::engine::charts::LineChart;
use rust_widgets_plots::engine::types::{Chart, ChartSeries, DataPoint};
use rust_widgets_plots::figure::{ParasiteEdge, ParasitePlot, PlotFigure};

/// Renders the parasite-axes path after attaching axes through the real `attach_*` API.
///
/// Returns the exported SVG and the recorded `axis_attached` / `axis_removed` event lines.
pub fn render_interactive_axes() -> (String, Vec<String>) {
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut plot = ParasitePlot::new(Rect::new(0, 0, 480, 300));
    plot.set_title("Interactive parasite axes");

    let sink = Arc::clone(&events);
    plot.axis_attached.connect(move |id| {
        if let Ok(mut lines) = sink.lock() {
            lines.push(format!("axis_attached: {}", *id));
        }
    });
    let sink = Arc::clone(&events);
    plot.axis_removed.connect(move |id| {
        if let Ok(mut lines) = sink.lock() {
            lines.push(format!("axis_removed: {}", *id));
        }
    });

    let _left = plot.attach_axis(ParasiteEdge::Left, "primary");
    let _right = plot.attach_axis_with_range(ParasiteEdge::Right, "secondary", 0.0, 100.0);
    let _bottom = plot.attach_axis_with_range(ParasiteEdge::Bottom, "time", -10.0, 10.0);
    let temporary = plot.attach_axis(ParasiteEdge::Top, "temporary");
    let _ = plot.remove_axis(temporary);

    let svg = render_to_svg(&mut plot);
    let lines = events.lock().map(|lines| lines.clone()).unwrap_or_default();
    (svg, lines)
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let mut figure = PlotFigure::with_grid(Rect::new(0, 0, 480, 320), 1, 2);
    figure.set_title("Multi-plot Figure");
    for index in 0..2 {
        let mut chart = LineChart::new();
        chart.set_title(format!("Panel {}", index + 1));
        chart.add_series(ChartSeries {
            name: "series".to_string(),
            data: vec![
                DataPoint { x: 0.0, y: 1.0 + index as f64, label: None },
                DataPoint { x: 1.0, y: 3.0, label: None },
                DataPoint { x: 2.0, y: 2.0, label: None },
            ],
            color: if index == 0 { Color::BLUE } else { Color::RED },
            visible: true,
        });
        let _ = figure.model_mut().add_chart(Box::new(chart));
    }
    let svg = render_to_svg(&mut figure);
    let path = dir.join("plot_figure.svg");
    let _ = fs::write(&path, svg);
    println!("figure demo wrote {}", path.display());

    let (axes_svg, lines) = render_interactive_axes();
    let axes_path = dir.join("figure_parasite_axes.svg");
    let _ = fs::write(&axes_path, axes_svg);
    println!(
        "figure demo wrote {} ({} axis events logged)",
        axes_path.display(),
        lines.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figure_demo_attaches_parasite_axes_and_logs_events() {
        let (svg, lines) = render_interactive_axes();
        assert!(svg.starts_with("<svg"), "the parasite plot exports SVG");
        assert!(svg.contains("</svg>"), "the parasite plot closes its SVG document");
        assert!(lines.iter().any(|line| line == "axis_attached: 0"), "{lines:?}");
        assert!(lines.iter().any(|line| line == "axis_attached: 3"), "{lines:?}");
        assert!(lines.iter().any(|line| line == "axis_removed: 3"), "{lines:?}");
    }
}
