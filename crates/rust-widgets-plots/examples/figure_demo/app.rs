//! Figure feature demo: renders a multi-plot figure to SVG.

use std::fs;
use std::path::Path;

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::engine::charts::LineChart;
use rust_widgets_plots::engine::types::{Chart, ChartSeries, DataPoint};
use rust_widgets_plots::figure::PlotFigure;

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
}
