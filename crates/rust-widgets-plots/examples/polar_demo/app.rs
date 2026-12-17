//! Polar feature demo: renders the polar chart, pie chart and radar chart to SVG artifacts.

use std::fs;
use std::path::Path;

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::svg::render_to_svg;
use rust_widgets::widget::Legend;
use rust_widgets_plots::base::PolarPoint;
use rust_widgets_plots::engine::chart_surface::ChartCrosshair;
use rust_widgets_plots::polar::{
    PieChart, PieSlice, PolarChart, PolarCurve, PolarGrid, PolarMarker, RadarChart,
};

/// Builds every polar-family demo SVG, paired with its output file name.
pub fn render_charts() -> Vec<(&'static str, String)> {
    let mut rendered = Vec::new();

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
    rendered.push(("polar_chart.svg", render_to_svg(&mut chart)));

    let mut pie = PieChart::new(Rect::new(0, 0, 360, 320));
    pie.set_title("Traffic share");
    pie.set_show_labels(true);
    pie.set_show_percentages(true);
    pie.set_show_tooltip(true);
    pie.set_explode_on_hover(true);
    pie.set_slices(vec![
        PieSlice::new("Alpha", 42.0, Color::rgb(66, 133, 244)),
        PieSlice::new("Beta", 28.0, Color::rgb(219, 68, 55)),
        PieSlice::new("Gamma", 18.0, Color::rgb(244, 180, 0)),
        PieSlice::new("Delta", 12.0, Color::rgb(15, 157, 88)),
    ]);
    pie.set_legend(Some(Legend::new(Rect::new(250, 20, 100, 110))));
    pie.set_crosshair(Some(ChartCrosshair::new(Rect::new(0, 0, 360, 320))));
    rendered.push(("polar_pie_chart.svg", render_to_svg(&mut pie)));

    let mut radar = RadarChart::new(Rect::new(0, 0, 420, 360));
    let _ = radar.set_axes(vec![
        "Speed".to_string(),
        "Power".to_string(),
        "Range".to_string(),
        "Agility".to_string(),
        "Comfort".to_string(),
    ]);
    radar.set_series_names(vec!["Model A".to_string(), "Model B".to_string()]);
    radar.set_series(vec![vec![82.0, 74.0, 66.0, 90.0, 60.0], vec![70.0, 88.0, 80.0, 68.0, 76.0]]);
    radar.set_ring_count(5);
    radar.set_show_grid(true);
    radar.set_show_axis_labels(true);
    radar.set_legend(Some(Legend::new(Rect::new(300, 20, 110, 90))));
    radar.set_crosshair(Some(ChartCrosshair::new(Rect::new(0, 0, 420, 360))));
    rendered.push(("radar_chart.svg", render_to_svg(&mut radar)));

    rendered
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let charts = render_charts();
    for (name, svg) in &charts {
        let path = dir.join(name);
        let _ = fs::write(&path, svg);
        println!("polar demo wrote {}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polar_demo_renders_polar_pie_and_radar_charts() {
        let charts = render_charts();
        let names: Vec<&str> = charts.iter().map(|(name, _)| *name).collect();
        assert!(names.contains(&"polar_chart.svg"));
        assert!(names.contains(&"polar_pie_chart.svg"));
        assert!(names.contains(&"radar_chart.svg"));
        for (name, svg) in &charts {
            assert!(svg.starts_with("<svg"), "{name} must export an SVG document");
            assert!(svg.contains("</svg>"), "{name} must close its SVG document");
            assert!(svg.len() > 200, "{name} must paint its content, not a blank frame");
        }
    }
}
