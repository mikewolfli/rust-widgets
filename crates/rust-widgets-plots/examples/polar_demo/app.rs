//! Polar feature demo: renders a polar grid, curve and marker to SVG.

use std::fs;
use std::path::Path;

use rust_widgets::core::Rect;
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets_plots::base::PolarPoint;
use rust_widgets_plots::polar::{PolarCurve, PolarGrid, PolarMarker};
use rust_widgets_plots::widget::PolarChart;

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let mut chart = PolarChart::new(Rect::new(0, 0, 360, 360));
    chart.model_mut().add_item(Box::new(PolarGrid::new()));
    chart.model_mut().add_item(Box::new(PolarCurve::new(
        "signal",
        vec![
            PolarPoint::new(0.2, 0.0),
            PolarPoint::new(0.8, 1.0),
            PolarPoint::new(0.4, 2.0),
            PolarPoint::new(0.7, 3.0),
        ],
    )));
    chart.model_mut().add_item(Box::new(PolarMarker::new("peak", PolarPoint::new(0.8, 1.0))));
    let svg = render_to_svg(&mut chart);
    let path = dir.join("polar_chart.svg");
    let _ = fs::write(&path, svg);
    println!("polar demo wrote {}", path.display());
}
