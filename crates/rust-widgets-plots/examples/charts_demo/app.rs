//! Default charts group demo: renders the migrated 2D controls to SVG artifacts.

use std::fs;
use std::path::Path;

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::items::{BarChart, BarEntry, Heatmap, HeatmapCell, LineChart, Sparkline};
use rust_widgets_plots::polar::{PieChart, PieSlice};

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

    println!("charts demo wrote SVG files to {}", dir.display());
}
