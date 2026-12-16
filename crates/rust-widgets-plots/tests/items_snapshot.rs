// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! SVG snapshots for every 2D plot item family.

use rust_widgets::core::{Color, Point, Rect};
use rust_widgets_plots::base::{
    BoxSample, ColorMapPreset, Interval, MatrixRaster, SplineCurveFitter, VectorSample,
};
use rust_widgets_plots::engine::item::PlotItem;
use rust_widgets_plots::engine::mapper::PointMapper;
use rust_widgets_plots::engine::svg::SvgChartContext;
use rust_widgets_plots::engine::types::ChartContext;
use rust_widgets_plots::items::*;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 200;

fn mapper() -> PointMapper {
    PointMapper::new(
        Rect::new(0, 0, WIDTH, HEIGHT),
        Interval::new(0.0, 10.0),
        Interval::new(0.0, 10.0),
    )
}

fn canvas_mapper(rect: Rect) -> PointMapper {
    PointMapper::new(rect, Interval::new(0.0, 10.0), Interval::new(0.0, 10.0))
}

fn render(item: &dyn PlotItem, map: &PointMapper) -> String {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    item.draw(map, &mut svg);
    svg.to_svg_string()
}

fn assert_snapshot(name: &str, svg: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join("plots");
    let path = dir.join(format!("{name}.svg"));
    if std::env::var("UPDATE_SNAPSHOTS").is_ok() {
        std::fs::create_dir_all(&dir).expect("create snapshot dir");
        std::fs::write(&path, svg).expect("write snapshot");
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "missing snapshot {}: {error}; run UPDATE_SNAPSHOTS=1 cargo test --test items_snapshot",
            path.display()
        )
    });
    assert_eq!(expected, svg, "snapshot {name} differs");
}

fn wave_points() -> Vec<(f64, f64)> {
    vec![
        (1.0, 2.0),
        (2.0, 5.0),
        (3.0, 3.5),
        (4.0, 7.5),
        (5.0, 4.0),
        (6.0, 8.0),
        (7.0, 4.5),
        (8.0, 6.0),
        (9.0, 2.5),
    ]
}

#[test]
fn snapshot_curve() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let styles = [
        CurveStyle::Lines,
        CurveStyle::Steps,
        CurveStyle::Sticks,
        CurveStyle::Dots,
        CurveStyle::Symbols,
    ];
    for (index, style) in styles.into_iter().enumerate() {
        let rect = Rect::new(10, 6 + index as i32 * 39, 300, 32);
        let map = canvas_mapper(rect);
        let mut item = CurveItem::new(format!("curve-{index}"), wave_points())
            .with_style(style)
            .with_color(Color::rgb(31, 119, 180))
            .with_baseline(1.0)
            .with_fitter(Box::new(SplineCurveFitter::new(3)));
        item.set_symbol(MarkerSymbol::Diamond);
        item.set_symbol_size(5.0);
        item.draw(&map, &mut svg);
    }
    assert_snapshot("curve", &svg.to_svg_string());
}

#[test]
fn snapshot_bars() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let series_a = BarSeries::new("a", vec![(1.0, 5.0), (2.0, 3.0), (3.0, 7.0), (4.0, 4.0)])
        .with_color(Color::rgb(31, 119, 180));
    let series_b = BarSeries::new("b", vec![(1.0, 2.0), (2.0, 4.0), (3.0, 2.5), (4.0, 5.0)])
        .with_color(Color::rgb(255, 127, 14));
    let grouped =
        BarsItem::new("grouped").with_series(series_a.clone()).with_series(series_b.clone());
    grouped.draw(&canvas_mapper(Rect::new(10, 20, 140, 160)), &mut svg);
    let mut stacked = BarsItem::new("stacked").with_series(series_a).with_series(series_b);
    stacked.set_stacked(true);
    stacked.set_symbol(BarSymbol::RoundRect);
    stacked.draw(&canvas_mapper(Rect::new(170, 20, 140, 160)), &mut svg);
    assert_snapshot("bars", &svg.to_svg_string());
}

#[test]
fn snapshot_histogram() {
    let values = [1.0, 1.5, 2.0, 2.2, 2.5, 3.0, 3.1, 4.0, 5.0, 5.5, 6.0, 7.0, 8.0, 9.0];
    let item =
        HistogramItem::from_values("histogram", &values, 8).with_color(Color::rgb(44, 160, 44));
    let svg = render(&item, &mapper());
    assert_snapshot("histogram", &svg);
}

#[test]
fn snapshot_interval_curve() {
    let points = vec![
        IntervalPoint::new(0.5, 2.0, 4.0),
        IntervalPoint::new(2.0, 3.0, 5.5),
        IntervalPoint::new(3.5, 2.5, 6.0),
        IntervalPoint::new(5.0, 4.0, 7.5),
        IntervalPoint::new(6.5, 3.5, 6.5),
        IntervalPoint::new(8.0, 5.0, 8.5),
        IntervalPoint::new(9.5, 4.5, 7.0),
    ];
    let item = IntervalCurveItem::new("interval", points)
        .with_style(IntervalCurveStyle::Both)
        .with_symbol(IntervalBar::HLine)
        .with_fill_color(Color::rgba(148, 103, 189, 110));
    let svg = render(&item, &mapper());
    assert_snapshot("interval_curve", &svg);
}

#[test]
fn snapshot_spectro_curve() {
    let points: Vec<SpectroPoint> = (0..18)
        .map(|index| {
            let x = 0.6 + index as f64 * 0.5;
            let y = 5.0 + (index as f64 * 0.55).sin() * 3.0;
            SpectroPoint::new(x, y, index as f64 / 17.0 * 100.0)
        })
        .collect();
    let item = SpectroCurveItem::new("spectro", points)
        .with_symbol(MarkerSymbol::Circle)
        .with_value_range(0.0, 100.0);
    let svg = render(&item, &mapper());
    assert_snapshot("spectro_curve", &svg);
}

#[test]
fn snapshot_spectrogram() {
    let (rows, columns) = (10, 16);
    let mut values = Vec::with_capacity(rows * columns);
    for y in 0..rows {
        for x in 0..columns {
            let fx = x as f64 / (columns - 1) as f64;
            let fy = y as f64 / (rows - 1) as f64;
            values.push((fx * 6.0).sin() * (fy * 3.0).cos() * 5.0 + 5.0);
        }
    }
    let raster = MatrixRaster::new(
        rows,
        columns,
        values,
        Interval::new(0.0, 10.0),
        Interval::new(0.0, 10.0),
    )
    .expect("valid matrix");
    let mut item =
        SpectrogramItem::new("spectrogram", Box::new(raster)).with_mode(SpectrogramMode::Both);
    item.set_preset(ColorMapPreset::Viridis);
    item.set_automatic_contours(4);
    item.set_contour_color(Color::rgb(20, 20, 20));
    let svg = render(&item, &mapper());
    assert_snapshot("spectrogram", &svg);
}

#[test]
fn snapshot_box_plot() {
    let samples = vec![
        BoxSample::new(2.0, vec![2.0, 3.0, 3.5, 4.0, 4.5, 5.0, 6.0, 9.5]),
        BoxSample::new(5.0, vec![1.0, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5]),
        BoxSample::with_whiskers(8.0, vec![3.0, 4.0, 5.0, 6.0], 1.0, 8.0),
    ];
    let item = BoxPlotItem::new("boxes", samples).with_color(Color::rgb(148, 103, 189));
    let svg = render(&item, &mapper());
    assert_snapshot("box_plot", &svg);
}

#[test]
fn snapshot_trading() {
    let samples = vec![
        OhlcSample::new(0.8, 4.0, 5.5, 3.5, 5.0),
        OhlcSample::new(2.0, 5.0, 6.5, 4.5, 4.8),
        OhlcSample::new(3.2, 4.8, 5.2, 3.0, 3.4),
        OhlcSample::new(4.4, 3.4, 4.8, 3.2, 4.6),
        OhlcSample::new(5.6, 4.6, 7.0, 4.4, 6.5),
        OhlcSample::new(6.8, 6.5, 7.4, 5.8, 6.0),
        OhlcSample::new(8.0, 6.0, 6.8, 4.0, 4.2),
        OhlcSample::new(9.2, 4.2, 5.5, 3.8, 5.2),
    ];
    let item = TradingItem::new("prices", samples);
    let svg = render(&item, &mapper());
    assert_snapshot("trading", &svg);
}

#[test]
fn snapshot_vector_field() {
    let mut samples = Vec::new();
    for iy in 0..3 {
        for ix in 0..3 {
            let x = 2.0 + ix as f64 * 3.0;
            let y = 2.0 + iy as f64 * 3.0;
            samples.push(VectorSample::new(x, y, -(y - 5.0) * 0.35, (x - 5.0) * 0.35));
        }
    }
    let mut item = VectorFieldItem::new("field", samples)
        .with_symbol(VectorSymbol::Arrow)
        .with_color(Color::rgb(31, 119, 180));
    item.set_scale(1.5);
    item.set_line_width(1.5);
    let svg = render(&item, &mapper());
    assert_snapshot("vector_field", &svg);
}

#[test]
fn snapshot_shape() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let map = mapper();
    let shapes = [
        ShapeItem::polygon("polygon", vec![(1.0, 1.5), (4.5, 2.0), (3.2, 5.2), (1.4, 4.0)])
            .with_fill_color(Some(Color::rgba(31, 119, 180, 90)))
            .with_stroke_color(Some(Color::rgb(31, 119, 180))),
        ShapeItem::circle("circle", (7.2, 7.0), 1.6)
            .with_fill_color(Some(Color::rgba(255, 127, 14, 90)))
            .with_stroke_color(Some(Color::rgb(255, 127, 14))),
        ShapeItem::rect("rect", 1.5, 6.5, 3.0, 2.2)
            .with_fill_color(Some(Color::rgba(44, 160, 44, 90)))
            .with_stroke_color(Some(Color::rgb(44, 160, 44))),
        ShapeItem::path("path", vec![(5.2, 2.0), (6.2, 4.5), (7.4, 3.2), (8.6, 5.5)])
            .with_fill_color(None)
            .with_stroke_color(Some(Color::rgb(214, 39, 40))),
    ];
    for shape in &shapes {
        shape.draw(&map, &mut svg);
    }
    assert_snapshot("shape", &svg.to_svg_string());
}

#[test]
fn snapshot_zone() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let map = mapper();
    let vertical = ZoneItem::vertical("vertical", Interval::new(2.0, 4.0))
        .with_color(Color::rgba(255, 196, 0, 64));
    vertical.draw(&map, &mut svg);
    let horizontal = ZoneItem::horizontal("horizontal", Interval::new(6.0, 8.0))
        .with_color(Color::rgba(23, 190, 207, 64));
    horizontal.draw(&map, &mut svg);
    let rect = ZoneItem::rectangle("rect", Interval::new(6.0, 8.5), Interval::new(1.5, 4.0))
        .with_color(Color::rgba(214, 39, 40, 56));
    rect.draw(&map, &mut svg);
    assert_snapshot("zone", &svg.to_svg_string());
}

#[test]
fn snapshot_marker() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let map = mapper();
    let markers = MarkerItem::from_markers(
        "markers",
        vec![
            Marker::labelled(2.0, 3.0, "A"),
            Marker::labelled(4.5, 7.5, "B"),
            Marker::labelled(8.0, 2.5, "C"),
        ],
    )
    .with_symbol(MarkerSymbol::Star)
    .with_color(Color::rgb(214, 39, 40));
    markers.draw(&map, &mut svg);
    let arrow = ArrowMarkerItem::new("arrow", (5.5, 2.0), (8.5, 6.5))
        .with_label("head")
        .with_color(Color::rgb(70, 70, 70));
    arrow.draw(&map, &mut svg);
    assert_snapshot("marker", &svg.to_svg_string());
}

#[test]
fn snapshot_grid() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let map = mapper();
    let grid = GridItem::with_intervals("grid", Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
    grid.draw(&map, &mut svg);
    let bottom =
        AxisScaleItem::new("bottom", AxisOrientation::Horizontal, Interval::new(0.0, 10.0));
    bottom.draw(&map, &mut svg);
    let top = AxisScaleItem::new("top", AxisOrientation::Horizontal, Interval::new(0.0, 10.0))
        .with_mirrored(true);
    top.draw(&map, &mut svg);
    let left = AxisScaleItem::new("left", AxisOrientation::Vertical, Interval::new(0.0, 10.0));
    left.draw(&map, &mut svg);
    let right = AxisScaleItem::new("right", AxisOrientation::Vertical, Interval::new(0.0, 10.0))
        .with_mirrored(true);
    right.draw(&map, &mut svg);
    assert_snapshot("grid", &svg.to_svg_string());
}

#[test]
fn snapshot_symbols() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let marker_symbols = [
        MarkerSymbol::Circle,
        MarkerSymbol::Square,
        MarkerSymbol::Diamond,
        MarkerSymbol::Triangle,
        MarkerSymbol::TriangleInverted,
        MarkerSymbol::Cross,
        MarkerSymbol::Plus,
        MarkerSymbol::Star,
    ];
    for (index, symbol) in marker_symbols.into_iter().enumerate() {
        let x = 26.0 + index as f32 * 36.0;
        symbol.draw(&mut svg, (x, 28.0), 12.0, Color::rgb(31, 119, 180));
    }
    let bar_symbols = [
        BarSymbol::Rect,
        BarSymbol::RoundRect,
        BarSymbol::Triangle,
        BarSymbol::Diamond,
        BarSymbol::Line,
    ];
    for (index, symbol) in bar_symbols.into_iter().enumerate() {
        let x = 18.0 + index as f32 * 44.0;
        symbol.draw(&mut svg, x, 54.0, x + 26.0, 88.0, Color::rgb(255, 127, 14));
    }
    let interval_symbols = [IntervalBar::Bar, IntervalBar::Box, IntervalBar::HLine];
    for (index, symbol) in interval_symbols.into_iter().enumerate() {
        let x = 26.0 + index as f32 * 80.0;
        symbol.draw(&mut svg, x, 108.0, x + 48.0, 130.0, Color::rgb(44, 160, 44));
    }
    let vector_symbols = [VectorSymbol::Arrow, VectorSymbol::Feather, VectorSymbol::Rectangle];
    for (index, symbol) in vector_symbols.into_iter().enumerate() {
        let x = 40.0 + index as f32 * 90.0;
        symbol.draw(&mut svg, (x, 176.0), (x + 42.0, 150.0), 2.0, Color::rgb(214, 39, 40));
    }
    svg.draw_text("symbols", Point::new(8, 8), 10.0, Color::rgb(60, 60, 60));
    assert_snapshot("symbols", &svg.to_svg_string());
}

#[test]
fn snapshot_paint_record() {
    use rust_widgets_plots::engine::paint_record::{PaintCommand, PaintRecord};
    let mut record = PaintRecord::new();
    record.push(PaintCommand::Rect {
        rect: Rect::new(10, 10, 120, 80),
        color: Color::rgba(31, 119, 180, 80),
    });
    record.push(PaintCommand::Line {
        from: (10.0, 90.0),
        to: (130.0, 10.0),
        width: 2.0,
        color: Color::rgb(214, 39, 40),
    });
    record.push(PaintCommand::Circle {
        center: (160.0, 50.0),
        radius: 24.0,
        color: Color::rgba(44, 160, 44, 160),
    });
    record.push(PaintCommand::Polygon {
        points: vec![(200.0, 20.0), (280.0, 40.0), (240.0, 90.0)],
        color: Color::rgba(255, 127, 14, 120),
    });
    record.push(PaintCommand::Text {
        text: "record".to_string(),
        pos: (16.0, 16.0),
        font_size: 10.0,
        color: Color::rgb(30, 30, 30),
    });
    let item = PaintRecordItem::new("record", record).with_preserve_aspect(true);
    let svg = render(&item, &mapper());
    assert_snapshot("paint_record", &svg);
}

#[test]
fn snapshot_text_label() {
    let item = TextLabelItem::new("label", "Canvas label")
        .with_alignment(TextAlignment::BottomRight)
        .with_margin(8.0)
        .with_padding(2.0)
        .with_font_size(11.0)
        .with_background(Some(Color::rgba(240, 240, 240, 200)));
    let svg = render(&item, &mapper());
    assert_snapshot("text_label", &svg);
}

#[test]
fn snapshot_annotation() {
    let item = AnnotationItem::new("note", "Peak (5.0, 7.0)", 5.0, 7.0)
        .with_pixel_offset(8.0, -18.0)
        .with_padding(3.0)
        .with_font_size(11.0)
        .with_background(Some(Color::rgba(255, 255, 255, 235)))
        .with_text_color(Color::rgb(30, 30, 30));
    let svg = render(&item, &mapper());
    assert_snapshot("annotation", &svg);
}

#[test]
fn snapshot_image() {
    let pixels = vec![
        Color::rgb(255, 0, 0),
        Color::rgb(0, 255, 0),
        Color::rgb(0, 0, 255),
        Color::rgb(255, 255, 0),
    ];
    let image = ImageData::new(2, 2, pixels).expect("valid image");
    let item = ImageItem::new("image", image)
        .with_data_rect(1.0, 2.0, 4.0, 4.0)
        .with_tint(Some(Color::rgb(255, 220, 200)));
    let svg = render(&item, &mapper());
    assert_snapshot("image", &svg);
}

#[test]
fn snapshot_digital_curve() {
    let item = DigitalCurveItem::new(
        "clock",
        vec![(0.5, 0.0), (2.0, 1.0), (4.0, 1.0), (5.0, 0.0), (8.0, 1.0)],
    )
    .with_color(Color::rgb(40, 120, 220));
    let svg = render(&item, &mapper());
    assert_snapshot("digital_curve", &svg);
}

#[test]
fn snapshot_histogram2d() {
    let points = [(1.0, 1.0), (1.5, 1.5), (8.0, 8.0), (2.0, 8.0), (6.0, 3.0), (7.0, 4.0)];
    let item = Histogram2DItem::from_points(
        "hist2d",
        4,
        4,
        Interval::new(0.0, 10.0),
        Interval::new(0.0, 10.0),
        &points,
    )
    .expect("bin grid");
    let svg = render(&item, &mapper());
    assert_snapshot("histogram2d", &svg);
}

#[test]
fn snapshot_axis_tag() {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    let map = mapper();
    AxisTagItem::new("x", AxisTagAnchor::X, 3.0, "3.0").draw(&map, &mut svg);
    AxisTagItem::new("y", AxisTagAnchor::Y, 7.0, "7.0")
        .with_color(Color::rgb(214, 39, 40))
        .draw(&map, &mut svg);
    assert_snapshot("axis_tag", &svg.to_svg_string());
}

#[test]
fn snapshot_items_are_non_empty() {
    let map = mapper();
    assert!(!render(&CurveItem::new("c", wave_points()), &map).trim().is_empty());
}
