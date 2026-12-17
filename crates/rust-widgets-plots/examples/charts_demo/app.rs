//! Default charts group demo: renders the migrated 2D controls to SVG artifacts.

#[path = "../common/event_log.rs"]
mod event_log;
#[path = "../common/plot2d_harness.rs"]
mod plot2d_harness;

use std::fs;
use std::path::Path;

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::base::Interval;
use rust_widgets_plots::engine::plot2d::PlotAxis;
use rust_widgets_plots::engine::Plot2D;
use rust_widgets_plots::items::{
    BarChart, BarEntry, CurveItem, Heatmap, HeatmapCell, LineChart, Sparkline,
};
use rust_widgets_plots::polar::{PieChart, PieSlice};

/// Builds the interactive `Plot2D` widget used by the companion path.
fn build_interactive_plot(rect: Rect) -> Plot2D {
    let mut plot = Plot2D::new(rect);
    plot.set_title("Interactive revenue overview");
    plot.set_x_axis(PlotAxis::new("quarter", Interval::new(0.0, 4.0)));
    plot.set_y_axis(PlotAxis::new("revenue", Interval::new(0.0, 100.0)));
    plot.model_mut().set_grid_enabled(true);
    plot.model_mut().add_item(Box::new(CurveItem::new(
        "revenue",
        vec![(0.0, 42.0), (1.0, 55.0), (2.0, 50.0), (3.0, 72.0)],
    )));
    plot.model_mut().add_item(Box::new(CurveItem::new(
        "cost",
        vec![(0.0, 30.0), (1.0, 36.0), (2.0, 41.0), (3.0, 45.0)],
    )));
    plot
}

/// Runs the interactive Plot2D path with every companion attached.
///
/// Returns the plot SVG, the event-log panel SVG, and the recorded event lines.
pub fn render_interactive_scene() -> (String, String, Vec<String>) {
    let rect = Rect::new(0, 0, 640, 360);
    let mut plot = build_interactive_plot(rect);
    let lines = plot2d_harness::attach_and_drive(&mut plot, rect);
    let plot_svg = render_to_svg(&mut plot);
    let mut panel = event_log::EventLogPanel::new(rect, "Plot2D events", &lines);
    let events_svg = render_to_svg(&mut panel);
    (plot_svg, events_svg, lines)
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);

    let mut bar = BarChart::new(Rect::new(0, 0, 480, 280));
    bar.set_title("Revenue by quarter");
    bar.set_bars(vec![
        BarEntry::new("Q1", 42.0),
        BarEntry::new("Q2", 55.0),
        BarEntry::new("Q3", 48.0),
        BarEntry::new("Q4", 72.0),
    ]);
    let _ = fs::write(dir.join("bar_chart.svg"), render_to_svg(&mut bar));

    let mut line = LineChart::new(Rect::new(0, 0, 480, 280));
    line.set_title("Latency");
    line.set_data(vec![(0.0, 12.0), (1.0, 19.0), (2.0, 15.0), (3.0, 24.0)]);
    let _ = fs::write(dir.join("line_chart.svg"), render_to_svg(&mut line));

    let mut pie = PieChart::new(Rect::new(0, 0, 320, 320));
    pie.set_slices(vec![
        PieSlice::new("Alpha", 40.0, Color::rgb(66, 133, 244)),
        PieSlice::new("Beta", 35.0, Color::rgb(219, 68, 55)),
        PieSlice::new("Gamma", 25.0, Color::rgb(244, 180, 0)),
    ]);
    let _ = fs::write(dir.join("pie_chart.svg"), render_to_svg(&mut pie));

    let mut spark = Sparkline::new(Rect::new(0, 0, 240, 60));
    spark.set_data(vec![3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0]);
    let _ = fs::write(dir.join("sparkline.svg"), render_to_svg(&mut spark));

    let mut heatmap = Heatmap::new(Rect::new(0, 0, 320, 240));
    heatmap.set_data(
        vec!["R1".to_string(), "R2".to_string()],
        vec!["C1".to_string(), "C2".to_string(), "C3".to_string()],
        vec![
            vec![HeatmapCell::new(1.0), HeatmapCell::new(4.0), HeatmapCell::new(9.0)],
            vec![HeatmapCell::new(6.0), HeatmapCell::new(3.0), HeatmapCell::new(2.0)],
        ],
    );
    let _ = fs::write(dir.join("heatmap.svg"), render_to_svg(&mut heatmap));

    let (plot_svg, events_svg, lines) = render_interactive_scene();
    let _ = fs::write(dir.join("interactive_plot.svg"), plot_svg);
    let _ = fs::write(dir.join("charts_events.svg"), events_svg);
    println!(
        "charts demo wrote SVG files to {} ({} interactive events logged)",
        dir.display(),
        lines.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_plot_drives_the_attached_companion_family() {
        let (plot_svg, events_svg, lines) = render_interactive_scene();
        assert!(plot_svg.starts_with("<svg"), "the interactive plot exports SVG");
        assert!(plot_svg.contains("<path"), "the plot paints its curves");
        assert!(events_svg.starts_with("<svg"), "the event log exports SVG");
        assert!(!lines.is_empty(), "the companion wiring must report events");
        for expected in [
            "view_changed",
            "item_hovered",
            "zoom_strip.zoom_requested",
            "data_table.series_toggled",
            "axis_picker.axis_assigned",
            "legend.entry_toggled",
            "tooltip.shown",
            "crosshair.crosshair_moved",
        ] {
            assert!(
                lines.iter().any(|line| line.contains(expected)),
                "expected an event line containing {expected:?}, got {lines:?}"
            );
        }
    }
}
