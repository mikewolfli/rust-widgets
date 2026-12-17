// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Gallery of the item-level capabilities: orientation, minor grid, styles, tube fill, contour
//! colours, multi-bar groups, value tracking, drag annotations and configurable symbol outlines.

use std::fs;
use std::path::Path;

use rust_widgets::core::{Color, Rect};
use rust_widgets_plots::base::{Interval, IntervalSample, MatrixRaster, SetSample};
use rust_widgets_plots::engine::item::PlotItem;
use rust_widgets_plots::engine::mapper::PointMapper;
use rust_widgets_plots::engine::svg::SvgChartContext;
use rust_widgets_plots::items::{
    BarSeries, BarsItem, CurveItem, DragLineAnnotation, DragPointAnnotation, DragRectAnnotation,
    GridItem, HistogramItem, HistogramStyle, IntervalCurveItem, IntervalCurveStyle, IntervalPoint,
    MarkerSymbol, MultiBarItem, SpectrogramItem, SpectrogramMode, ValueTracker,
};

const WIDTH: u32 = 720;
const HEIGHT: u32 = 540;

fn mapper(rect: Rect) -> PointMapper {
    PointMapper::new(rect, Interval::new(0.0, 10.0), Interval::new(0.0, 10.0))
}

fn interval_points() -> Vec<IntervalPoint> {
    vec![
        IntervalPoint::new(1.0, 2.0, 3.0),
        IntervalPoint::new(2.0, 2.8, 4.8),
        IntervalPoint::new(3.0, 3.2, 5.6),
        IntervalPoint::new(4.0, 4.5, 7.4),
        IntervalPoint::new(5.0, 4.0, 6.8),
        IntervalPoint::new(6.0, 5.2, 8.6),
        IntervalPoint::new(7.0, 5.0, 7.8),
        IntervalPoint::new(8.0, 6.0, 9.0),
    ]
}

fn histogram_samples() -> Vec<IntervalSample> {
    (0..10)
        .map(|index| {
            let start = index as f64;
            IntervalSample::new(Interval::new(start, start + 1.0), (index % 4 + 1) as f64)
        })
        .collect()
}

fn spectrogram_field() -> MatrixRaster {
    let rows = 12usize;
    let columns = 18usize;
    let values: Vec<f64> = (0..rows * columns)
        .map(|index| {
            let x = (index % columns) as f64;
            let y = (index / columns) as f64;
            ((x * 0.5).sin() * (y * 0.4).cos() * 0.5 + 0.5).clamp(0.0, 1.0)
        })
        .collect();
    MatrixRaster::new(rows, columns, values, Interval::new(0.0, 10.0), Interval::new(0.0, 10.0))
        .expect("the gallery raster is well formed")
}

/// Renders every new item capability into one SVG.
pub fn render_gallery() -> String {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);

    // Grid minor lines behind the horizontal bars.
    let bars_rect = Rect::new(10, 10, 320, 150);
    let bars_mapper = mapper(bars_rect);
    let mut grid =
        GridItem::with_intervals("minor grid", Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
    grid.set_minor_per_major(3);
    grid.set_minor_color(Some(Color::rgba(120, 140, 160, 90)));
    grid.draw(&bars_mapper, &mut svg);
    let mut bars = BarsItem::new("horizontal bars")
        .with_series(BarSeries::new("load", vec![(2.0, 3.0), (4.0, 6.0), (6.0, 4.0), (8.0, 8.0)]));
    bars.set_horizontal(true);
    bars.set_color(Color::rgb(31, 119, 180));
    bars.draw(&bars_mapper, &mut svg);

    // Grouped / stacked multi-value bars.
    let multi_rect = Rect::new(370, 10, 320, 150);
    let multi_mapper = mapper(multi_rect);
    let mut multi = MultiBarItem::new("grouped bars").with_samples(vec![
        SetSample::new(2.0, vec![2.0, 4.0, 3.0]),
        SetSample::new(5.0, vec![3.0, 2.0, 5.0]),
        SetSample::new(8.0, vec![4.0, 4.0, 2.0]),
    ]);
    multi.set_group_width(0.6);
    multi.set_stacked(true);
    multi.set_labels(vec!["Alpha".to_string(), "Beta".to_string(), "Gamma".to_string()]);
    multi.draw(&multi_mapper, &mut svg);

    // Histogram styles: outline / columns / lines, with one horizontal variant.
    let hist_rect = Rect::new(10, 190, 320, 150);
    let hist_mapper = mapper(hist_rect);
    let mut outline = HistogramItem::new("outline", histogram_samples())
        .with_style(HistogramStyle::Outline)
        .with_color(Color::rgb(214, 39, 40));
    outline.set_outline_color(Some(Color::rgb(120, 20, 20)));
    outline.set_horizontal(true);
    outline.draw(&hist_mapper, &mut svg);
    let mut lines = HistogramItem::new("lines", histogram_samples());
    lines.set_style(HistogramStyle::Lines);
    lines.set_color(Color::rgb(44, 160, 44));
    lines.draw(&hist_mapper, &mut svg);

    // Interval curve with the tube style and a horizontal variant.
    let tube_rect = Rect::new(370, 190, 320, 150);
    let tube_mapper = mapper(tube_rect);
    let mut tube =
        IntervalCurveItem::new("tube", interval_points()).with_style(IntervalCurveStyle::Tube);
    tube.set_line_color(Color::rgb(148, 103, 189));
    tube.set_fill_color(Color::rgb(148, 103, 189));
    tube.draw(&tube_mapper, &mut svg);

    // Spectrogram with per-level contour colours and reduced raster opacity.
    let spec_rect = Rect::new(10, 370, 320, 150);
    let spec_mapper = mapper(spec_rect);
    let mut spec = SpectrogramItem::new("contours", spectrogram_field());
    spec.set_mode(SpectrogramMode::Contours);
    spec.set_automatic_contours(4);
    spec.set_contour_width(1.5);
    spec.set_contour_colors(vec![
        Color::rgb(31, 119, 180),
        Color::rgb(255, 127, 14),
        Color::rgb(44, 160, 44),
        Color::rgb(214, 39, 40),
    ]);
    spec.set_raster_alpha(0.65);
    spec.draw(&spec_mapper, &mut svg);

    // Cross-series value tracker over two curves, with a dragged point annotation.
    let track_rect = Rect::new(370, 370, 320, 150);
    let track_mapper = mapper(track_rect);
    let first = CurveItem::new("revenue", vec![(1.0, 2.0), (4.0, 5.0), (8.0, 7.0)]);
    let second = CurveItem::new("cost", vec![(1.0, 1.0), (4.0, 3.0), (8.0, 5.0)]);
    first.draw(&track_mapper, &mut svg);
    second.draw(&track_mapper, &mut svg);
    let mut tracker = ValueTracker::new("tracker").with_group(vec![&first, &second]);
    let _ = tracker.hover(4.0);
    tracker.draw(&track_mapper, &mut svg);

    let mut point =
        DragPointAnnotation::new(3.0, 7.0).with_label("pin").with_color(Color::rgb(214, 39, 40));
    let _ = point.press((3.0, 7.0), 0.5);
    let _ = point.drag((4.0, 8.0));
    let _ = point.release();
    point.draw(&track_mapper, &mut svg);
    let line = DragLineAnnotation::new(
        rust_widgets_plots::interact::drag_tools::LineOrientation::Horizontal,
        6.0,
    )
    .with_label("limit");
    line.draw(&track_mapper, &mut svg);
    let rect_annotation = DragRectAnnotation::new(6.0, 1.0, 3.0, 3.0).with_label("zone");
    rect_annotation.draw(&track_mapper, &mut svg);

    // Configurable symbol outline widths: default (None) and an explicit wider stroke.
    let symbol_center = (700.0, 8.0);
    MarkerSymbol::Diamond.draw_with_outline(
        &mut svg,
        symbol_center,
        8.0,
        Color::rgb(31, 119, 180),
        None,
    );
    MarkerSymbol::Plus.draw_with_outline(
        &mut svg,
        (symbol_center.0 - 20.0, symbol_center.1),
        8.0,
        Color::rgb(31, 119, 180),
        Some(3.0),
    );
    MarkerSymbol::Plus.draw_with_outline(
        &mut svg,
        (symbol_center.0 - 40.0, symbol_center.1),
        8.0,
        Color::rgb(31, 119, 180),
        Some(5.0),
    );

    svg.to_svg_string()
}

pub fn run() {
    let dir = Path::new("target/plots_demo");
    let _ = fs::create_dir_all(dir);
    let path = dir.join("items_gallery.svg");
    let _ = fs::write(&path, render_gallery());
    println!("items gallery wrote {}", path.display());
}

fn main() {
    run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_renders_every_new_item_capability() {
        let svg = render_gallery();
        assert!(svg.starts_with("<svg"), "the gallery exports SVG");
        assert!(svg.contains("<polygon") || svg.contains("<polyline") || svg.contains("<line"));
        assert!(svg.contains("<path") || svg.contains("<rect"), "items draw geometry");
        assert!(
            svg.matches("<rect").count() >= 4,
            "the spectrogram paints its raster cells before contour lines"
        );
        assert!(
            svg.contains("stroke-width=\"5.00\""),
            "the explicit outline width reaches the SVG"
        );
    }
}
