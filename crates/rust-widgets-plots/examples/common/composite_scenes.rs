// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared gallery-style composite scenes.
//!
//! Used by the `charts_gallery` example (writes `target/plots_demo/composite`) and by the plot snapshot
//! exporter (writes the same scenes into `snapshots/plots-svg/scene_*.svg`), so the gallery
//! and the exported snapshots can never drift apart.

#![allow(dead_code)]

use std::f64::consts::PI;

use rust_widgets::core::{Color, Point, Rect, Size};
use rust_widgets::style::WidgetStyle;
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::svg::render_widget_to_svg_on;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets_plots::base::{
    BoxSample, ColorMapPreset, CyclicPointSeries, Interval, Point3, PolarPoint, SetSample,
    VectorSample,
};
use rust_widgets_plots::engine::adapter::ChartContextAdapter;
use rust_widgets_plots::engine::charts::{
    BarChart as EngineBarChart, LineChart as EngineLineChart, ScatterChart as EngineScatterChart,
};
use rust_widgets_plots::engine::plot2d::Plot2D;
use rust_widgets_plots::engine::svg::SvgChartContext;
use rust_widgets_plots::engine::types::{Chart, ChartSeries, DataPoint};
use rust_widgets_plots::engine::{Plot2D as Plot2DWidget, PlotAxis, PlotLayoutConfig};
use rust_widgets_plots::figure::grid::FigureGrid;
use rust_widgets_plots::figure::plot_figure::PlotFigure;
use rust_widgets_plots::figure::{ParasiteEdge, ParasitePlot};

use rust_widgets_plots::items::{
    BoxPlotItem, CurveItem, Marker, MarkerItem, MarkerSymbol, MultiBarItem, OhlcSample,
    SpectrogramItem, TradingItem, TradingStyle, VectorFieldItem,
};
use rust_widgets_plots::meter::{CompassRose, Dial, Gauge, GaugeNeedleStyle, GaugeZone, RoseStyle};
use rust_widgets_plots::polar::chart::PolarChart;
use rust_widgets_plots::polar::{PolarCurve, PolarGrid};
use rust_widgets_plots::spatial3d::chart3d::Chart3D as Chart3DModel;
use rust_widgets_plots::spatial3d::{
    Arrow3D, Box3D, Camera, Chart3D as Chart3DWidget, ColorMap3DAdapter, Cone3D, CrossHair3D,
    Dot3D, Enrichment3D, Function3D, Label3D, Line3D, Scatter3D, ScatterPoint3D, Vec3,
};
const GALLERY_BLUE: Color = Color::rgb(70, 130, 180);
const GALLERY_PURPLE: Color = Color::rgb(150, 60, 190);
const GALLERY_GOLD: Color = Color::rgb(255, 215, 0);
const GALLERY_RED: Color = Color::rgb(214, 39, 40);
const GALLERY_ORANGE: Color = Color::rgb(240, 160, 60);
const GALLERY_BOX_BLUE: Color = Color::rgb(104, 158, 214);
const GALLERY_BOX_RED: Color = Color::rgb(214, 112, 112);

fn base_plot(title: &str, x: Interval, y: Interval, xt: usize, yt: usize) -> Plot2D {
    let mut plot = Plot2D::new().with_title(title);
    plot.set_x_axis(PlotAxis::new("X Axis", x).with_tick_count(xt));
    plot.set_y_axis(PlotAxis::new("Y Axis", y).with_tick_count(yt));
    plot.set_grid_enabled(true);
    plot
}

/// Gallery "Plot Demo": a sine-like line with circular markers and a legend.
pub fn render_simpleplot() -> String {
    let mut plot = base_plot("Plot Demo", Interval::new(0.0, 5.0), Interval::new(0.0, 10.0), 5, 5);
    let points = vec![(0.0, 4.5), (1.0, 3.0), (2.0, 4.6), (3.0, 6.9), (4.0, 8.0), (5.0, 7.2)];
    let mut curve = CurveItem::new("Some Points", points)
        .with_color(GALLERY_BLUE)
        .with_symbol(MarkerSymbol::Circle)
        .with_symbol_size(4.5)
        .with_show_symbols(true);
    curve.set_line_width(2.0);
    plot.add_item(Box::new(curve));
    plot.to_svg(620, 430)
}

/// Gallery "Scatter Plot": a dense purple point cloud.
pub fn render_scatterplot() -> String {
    let mut plot =
        base_plot("Scatter Plot", Interval::new(0.0, 23.0), Interval::new(0.0, 8.0), 6, 4);
    plot.set_legend_visible(false);
    let mut markers = Vec::with_capacity(4200);
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    for _ in 0..4200 {
        let t = next();
        let x = 1.0 + t * 21.5;
        let base = 0.6 + 6.4 * (1.0 - (-(x - 1.0) / 6.0).exp());
        let spread = (x - 1.0).sqrt() * 0.28 + 0.25;
        let y = (base + (next() - 0.5) * spread).clamp(0.1, 7.9);
        markers.push(Marker::new(x, y));
    }
    let item = MarkerItem::from_markers("", markers)
        .with_symbol(MarkerSymbol::Circle)
        .with_color(GALLERY_PURPLE);
    let mut item = item;
    item.set_size(1.4);
    plot.add_item(Box::new(item));
    plot.to_svg(820, 610)
}

/// Gallery "Bar Chart": grouped bars with three series and a top-right legend.
pub fn render_grouped_bars() -> String {
    let mut plot = base_plot("Bar Chart", Interval::new(-0.5, 4.5), Interval::new(0.0, 10.0), 5, 5);
    plot.set_x_axis(PlotAxis::new("Whatever", Interval::new(-0.5, 4.5)).with_tick_count(5));
    plot.set_y_axis(PlotAxis::new("Whatever", Interval::new(0.0, 10.0)).with_tick_count(5));
    let mut bars = MultiBarItem::new("").with_samples(vec![
        SetSample::new(0.0, vec![8.0, 7.0]),
        SetSample::new(1.0, vec![8.0, 5.0]),
        SetSample::new(2.0, vec![9.0, 4.0, 3.0]),
        SetSample::new(3.0, vec![9.0, 6.0, 8.0]),
        SetSample::new(4.0, vec![3.0, 9.0, 3.0]),
    ]);
    bars.set_group_width(0.72);
    bars.set_series_color(0, GALLERY_PURPLE);
    bars.set_series_color(1, GALLERY_BLUE);
    bars.set_series_color(2, GALLERY_GOLD);
    plot.add_item(Box::new(bars));
    plot.legend_mut().clear();
    for (label, color) in
        [("Bar 0", GALLERY_PURPLE), ("Bar 1", GALLERY_BLUE), ("Bar 2", GALLERY_GOLD)]
    {
        plot.legend_mut().add_entry(label, color);
    }
    plot.to_svg(602, 432)
}

/// Gallery "Box Chart": two box series, whiskers, outliers and a legend.
pub fn render_box_chart() -> String {
    let mut plot =
        base_plot("Box Chart Example", Interval::new(0.5, 4.5), Interval::new(0.0, 120.0), 8, 6);
    plot.set_x_axis(PlotAxis::new("Sample", Interval::new(0.5, 4.5)).with_tick_count(8));
    plot.set_y_axis(PlotAxis::new("Value", Interval::new(0.0, 120.0)).with_tick_count(6));

    let blue = vec![
        BoxSample::with_whiskers(1.0, vec![20.0, 30.0, 35.0, 45.0, 50.0], 10.0, 60.0),
        BoxSample::with_whiskers(2.0, vec![15.0, 25.0, 30.0, 40.0, 45.0], 5.0, 55.0),
        BoxSample::with_whiskers(3.0, vec![25.0, 35.0, 40.0, 50.0, 55.0], 5.0, 70.0),
        BoxSample::with_whiskers(4.0, vec![18.0, 25.0, 30.0, 38.0, 42.0], 10.0, 58.0),
    ];
    let red = vec![
        BoxSample::with_whiskers(1.5, vec![35.0, 45.0, 48.0, 60.0, 62.0], 5.0, 100.0),
        BoxSample::with_whiskers(2.5, vec![60.0, 64.0, 66.0, 72.0, 78.0], 30.0, 105.0),
        BoxSample::with_whiskers(3.5, vec![25.0, 35.0, 38.0, 45.0, 50.0], 10.0, 68.0),
    ];
    let mut blue_item = BoxPlotItem::new("Pre-computed (Manual)", blue);
    blue_item.set_color(GALLERY_BOX_BLUE.with_alpha(220));
    blue_item.set_fill_color(GALLERY_BOX_BLUE.with_alpha(170));
    blue_item.set_line_width(1.4);
    blue_item.set_outlier_radius(2.5);
    let mut red_item = BoxPlotItem::new("Calculated from Raw Data", red);
    red_item.set_color(GALLERY_BOX_RED.with_alpha(220));
    red_item.set_fill_color(GALLERY_BOX_RED.with_alpha(170));
    red_item.set_line_width(1.4);
    red_item.set_outlier_radius(2.5);
    plot.add_item(Box::new(blue_item));
    plot.add_item(Box::new(red_item));
    plot.layout_config_mut().legend_width = 150;
    plot.to_svg(702, 532)
}

/// Gallery "Spectrogram": a smooth viridis density field.
pub fn render_spectrogram() -> String {
    let mut plot =
        base_plot("Spectrogram", Interval::new(-1.5, 1.5), Interval::new(-1.5, 1.5), 6, 6);
    plot.set_legend_visible(false);
    let rows = 96usize;
    let columns = 96usize;
    let mut values = Vec::with_capacity(rows * columns);
    for row in 0..rows {
        let y = -1.5 + 3.0 * row as f64 / (rows - 1) as f64;
        for col in 0..columns {
            let x = -1.5 + 3.0 * col as f64 / (columns - 1) as f64;
            let blob_top = (-(x * x) / 0.04 - ((y - 0.85) * (y - 0.85)) / 0.12).exp();
            let bowl = (-((y + 0.65) * (y + 0.65)) / 0.08 - (x * x) / 1.2).exp();
            values.push(blob_top + bowl);
        }
    }
    let Some(item) = SpectrogramItem::from_matrix(
        "",
        rows,
        columns,
        values,
        Interval::new(-1.5, 1.5),
        Interval::new(-1.5, 1.5),
    ) else {
        return String::new();
    };
    let mut item = item;
    item.set_preset(ColorMapPreset::Viridis);
    plot.add_item(Box::new(item));
    plot.to_svg(610, 430)
}

/// Gallery "Vector Field": arrows coloured by magnitude.
pub fn render_vector_field() -> String {
    let mut plot =
        base_plot("Vector Field", Interval::new(-10.0, 10.0), Interval::new(-10.0, 10.0), 5, 5);
    let mut samples = Vec::new();
    let grid: Vec<f64> = (-10..=10).step_by(2).map(f64::from).collect();
    for &y in &grid {
        for &x in &grid {
            let vx = -y;
            let vy = x;
            samples.push(VectorSample::new(x, y, vx, vy));
        }
    }
    let mut field = VectorFieldItem::new("Vector Field", samples).with_color(GALLERY_PURPLE);
    field.set_color_map(Some(Box::new(ColorMapPreset::Plasma.linear())));
    field.set_line_width(1.4);
    plot.add_item(Box::new(field));
    plot.to_svg(620, 480)
}

/// Gallery "Trading Chart": OHLC candlesticks over an upward price series.
pub fn render_trading_chart() -> String {
    let mut plot =
        base_plot("Trading Chart", Interval::new(0.0, 60.0), Interval::new(20.0, 70.0), 6, 5);
    let mut samples = Vec::with_capacity(60);
    let mut price = 32.0_f64;
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    for i in 0..60 {
        let drift = 0.28 + (i as f64 * 0.05).sin() * 0.4;
        let delta = (next() - 0.45) * 2.2 + drift;
        let open = price;
        let close = (open + delta).clamp(22.0, 68.0);
        let high = open.max(close) + next() * 1.1;
        let low = open.min(close) - next() * 1.1;
        samples.push(OhlcSample::new(i as f64, open, high, low, close));
        price = close;
    }
    let mut trading = TradingItem::new("BMW", samples).with_style(TradingStyle::Candlestick);
    trading.set_up_color(Color::rgb(220, 60, 60));
    trading.set_down_color(Color::rgb(20, 130, 120));
    trading.set_bar_width(0.62);
    plot.add_item(Box::new(trading));
    plot.to_svg(610, 420)
}

/// Gallery "Polar Plot Demo": spiral + rose curves with circular markers and a legend.
pub fn render_polar() -> String {
    let rect = Rect::new(0, 0, 640, 580);
    let mut chart = PolarChart::from_rect("Polar Plot Demo", rect)
        .with_margin(52.0)
        .with_radial_scale(Interval::new(0.0, 8.0))
        .with_angular_scale(Interval::new(-PI, PI))
        .with_tick_counts(4, 12);
    chart.add_item(Box::new(
        PolarGrid::new().with_ticks(4, 12).with_color(Color::rgb(190, 190, 190)),
    ));
    let mut spiral = Vec::new();
    for index in 0..240 {
        let t = index as f64 / 239.0;
        let angle = -PI + t * 2.0 * PI * 2.0;
        let radius = 0.8 + 6.8 * t;
        spiral.push(PolarPoint::new(radius, angle));
    }
    chart.add_item(Box::new(
        PolarCurve::new("Spiral", spiral)
            .with_color(GALLERY_BLUE)
            .with_line_width(1.6)
            .with_markers(2.0)
            .with_legend("Spiral"),
    ));
    let mut rose = Vec::new();
    for index in 0..360 {
        let angle = -PI + index as f64 / 359.0 * 2.0 * PI;
        let radius = 4.0 + 3.7 * (angle * 4.0).cos().abs();
        rose.push(PolarPoint::new(radius, angle));
    }
    chart.add_item(Box::new(
        PolarCurve::new("Rose", rose)
            .with_color(GALLERY_RED)
            .with_line_width(1.6)
            .with_legend("Rose"),
    ));
    chart.render_svg()
}

fn series(name: &str, color: Color, points: Vec<(f64, f64)>) -> ChartSeries {
    ChartSeries {
        name: name.to_string(),
        data: points.into_iter().map(|(x, y)| DataPoint { x, y, label: None }).collect(),
        color,
        visible: true,
    }
}

/// Classic style 2x2 figure with line, trading-like bars, interval-like area and box-like plots.
pub fn render_figure() -> String {
    let rect = Rect::new(0, 0, 960, 620);
    let grid = FigureGrid::new(2, 2).expect("2x2 grid");
    let mut figure = PlotFigure::new(rect, grid).with_title("Figure Sheet");
    let mut line = EngineLineChart::new();
    line.set_title("Line Chart".to_string());
    line.set_grid_enabled(true);
    line.set_x_tick_count(5);
    line.set_y_tick_count(4);
    line.add_series(series(
        "signal",
        GALLERY_BLUE,
        vec![(0.0, 1.0), (1.0, 4.0), (2.0, 2.0), (3.0, 5.0), (4.0, 3.0)],
    ));
    let _ = figure.add_chart(Box::new(line));

    let mut bars = EngineBarChart::new();
    bars.set_title("Bar Chart".to_string());
    bars.set_grid_enabled(true);
    bars.add_series(series(
        "bars",
        GALLERY_PURPLE,
        vec![(0.0, 6.0), (1.0, 8.0), (2.0, 5.0), (3.0, 9.0), (4.0, 4.0)],
    ));
    let _ = figure.add_chart(Box::new(bars));

    let mut scatter = EngineScatterChart::new();
    scatter.set_title("Scatter Plot".to_string());
    scatter.set_grid_enabled(true);
    let cloud = (0..120)
        .map(|i| {
            let x = i as f64 * 0.05;
            (x, (x * 1.7).sin() * 2.0 + 4.0 + (i % 7) as f64 * 0.1)
        })
        .collect();
    scatter.add_series(series("cloud", GALLERY_PURPLE, cloud));
    let _ = figure.add_chart(Box::new(scatter));

    let mut area = EngineLineChart::new();
    area.set_title("Interval Curve".to_string());
    area.set_grid_enabled(true);
    let wave = (0..40)
        .map(|i| {
            let x = i as f64 * 0.5;
            (x, 5.0 + (x * 0.45).sin() * 2.5)
        })
        .collect();
    area.add_series(series("interval", Color::rgb(70, 170, 130), wave));
    let _ = figure.add_chart(Box::new(area));

    let mut ctx = SvgChartContext::new(rect.width, rect.height);
    figure.draw(&mut ctx);
    ctx.to_svg_string()
}

/// The active appearance's surface and ink, falling back to the classic light pair.
fn scene_surface_ink() -> (Color, Color) {
    rust_widgets::style::palette_shared()
        .map(|colors| (colors.background, colors.foreground))
        .unwrap_or((Color::WHITE, Color::rgb(40, 40, 40)))
}

/// The active appearance's backdrop, used for transparent composite edges.
fn scene_backdrop() -> Color {
    rust_widgets::style::palette_shared().map(|colors| colors.background).unwrap_or(Color::WHITE)
}

/// Draws a composed widget into an SVG document on the active appearance's surface.
fn render_widget_svg(widget: &mut dyn Widget, width: u32, height: u32) -> String {
    let rect = Rect::new(0, 0, width, height);
    match widget.as_draw_mut() {
        Some(draw) => render_widget_to_svg_on(draw, rect, scene_backdrop()),
        None => String::new(),
    }
}

fn add_bounding_box(
    model: &mut Chart3DModel,
    half_x: f64,
    half_y: f64,
    low_z: f64,
    high_z: f64,
    ink: Color,
) {
    let corners = [
        Point3::new(-half_x, -half_y, low_z),
        Point3::new(half_x, -half_y, low_z),
        Point3::new(half_x, half_y, low_z),
        Point3::new(-half_x, half_y, low_z),
        Point3::new(-half_x, -half_y, high_z),
        Point3::new(half_x, -half_y, high_z),
        Point3::new(half_x, half_y, high_z),
        Point3::new(-half_x, half_y, high_z),
    ];
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (index, (from, to)) in edges.into_iter().enumerate() {
        let line = Line3D::new(vec![corners[from], corners[to]]).with_color(ink).with_width(1.2);
        model.add_line(format!("bounds_{index}"), line);
    }
}

fn add_axis_labels(
    model: &mut Chart3DModel,
    half_x: f64,
    half_y: f64,
    low_z: f64,
    high_z: f64,
    ink: Color,
) {
    model.add_label(
        "axis_x",
        Label3D::new("X", Point3::new(half_x + 0.6, 0.0, low_z))
            .with_color(ink)
            .with_font_size(15.0),
    );
    model.add_label(
        "axis_y",
        Label3D::new("Y", Point3::new(0.0, -half_y - 0.6, low_z))
            .with_color(ink)
            .with_font_size(15.0),
    );
    model.add_label(
        "axis_z",
        Label3D::new("Z", Point3::new(-half_x - 0.4, -half_y - 0.4, high_z + 0.2))
            .with_color(ink)
            .with_font_size(15.0),
    );
}

fn ripple_radius(x: f64, y: f64) -> f64 {
    let r = (x * x + y * y).sqrt();
    0.55 * (r * 2.6).cos() * (-(r * r) / 8.0).exp()
}

/// 3D ripple surface with a colour map, a bounding box and axis labels.
pub fn render_surface_3d() -> String {
    let (width, height) = (820, 600);
    let rect = Rect::new(0, 0, width, height);
    let (surface, ink) = scene_surface_ink();
    let mut chart = Chart3DWidget::new(rect);
    chart.set_title("Surface 3D - Ripple");
    {
        let model = chart.model_mut();
        model.set_background(surface);
        model.set_camera(Camera::new(
            Vec3::new(4.2, -5.2, 3.6),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ));
        let domain = Interval::new(-2.4, 2.4);
        if let Ok(function) = Function3D::new(domain, domain, 37, 37) {
            let function =
                function.with_color_map(ColorMap3DAdapter::preset(ColorMapPreset::Viridis));
            if let Ok(surface_mesh) = function.sample(ripple_radius) {
                if let Ok(mesh) = surface_mesh.to_mesh() {
                    model.add_mesh("ripple", mesh);
                }
            }
        }
        add_bounding_box(model, 2.4, 2.4, -0.75, 0.75, ink);
        add_axis_labels(model, 2.4, 2.4, -0.75, 0.75, ink);
    }
    render_widget_svg(&mut chart, width, height)
}

/// 3D scene combining cones, boxes, arrows, dots, crosshairs, a helix and a scatter ring.
pub fn render_enrichments_3d() -> String {
    let (width, height) = (820, 600);
    let rect = Rect::new(0, 0, width, height);
    let (surface, ink) = scene_surface_ink();
    let mut chart = Chart3DWidget::new(rect);
    chart.set_title("3D Enrichments");
    {
        let model = chart.model_mut();
        model.set_background(surface);
        model.set_camera(Camera::new(
            Vec3::new(3.6, -4.4, 3.1),
            Vec3::new(0.0, 0.0, 0.35),
            Vec3::new(0.0, 0.0, 1.0),
        ));

        let domain = Interval::new(-1.7, 1.7);
        if let Ok(function) = Function3D::new(domain, domain, 15, 15) {
            let function =
                function.with_color_map(ColorMap3DAdapter::preset(ColorMapPreset::Turbo));
            if let Ok(surface_mesh) = function.sample(|x, y| 0.05 + 0.05 * (x * x - y * y)) {
                if let Ok(mesh) = surface_mesh.to_mesh() {
                    model.add_mesh("surface", mesh);
                }
            }
        }

        let cone = Cone3D::new(Point3::new(-1.35, -0.7, 0.08), 0.25, 0.75)
            .with_color(Color::rgb(240, 160, 60));
        if let Ok(mesh) = cone.to_mesh() {
            model.add_mesh("cone", mesh);
        }
        let cube = Box3D::new(Point3::new(0.0, -1.15, 0.38), Point3::new(0.5, 0.5, 0.6))
            .with_color(Color::rgb(80, 150, 220));
        if let Ok(mesh) = cube.to_mesh() {
            model.add_mesh("box", mesh);
        }
        let arrow = Arrow3D::new(Point3::new(0.75, 0.75, 0.08), Point3::new(0.75, 0.75, 1.05))
            .with_color(Color::rgb(250, 210, 60));
        if let Ok(mesh) = arrow.to_mesh() {
            model.add_mesh("arrow", mesh);
        }
        let dot =
            Dot3D::new(Point3::new(-0.65, 0.95, 0.3), 0.2).with_color(Color::rgb(220, 70, 70));
        if let Ok(mesh) = dot.to_mesh() {
            model.add_mesh("dot", mesh);
        }
        let cross = CrossHair3D::new(Point3::new(0.0, 0.0, 0.85), 0.85)
            .with_color(Color::rgb(120, 120, 120));
        if let Ok(mesh) = cross.to_mesh() {
            model.add_mesh("crosshair", mesh);
        }

        let helix: Vec<Point3> = (0..=120)
            .map(|index| {
                let t = index as f64 / 120.0;
                let angle = t * std::f64::consts::TAU * 2.0;
                Point3::new(1.1 * angle.cos(), 1.1 * angle.sin(), 0.12 + 0.95 * t)
            })
            .collect();
        model.add_line(
            "helix",
            Line3D::new(helix).with_color(Color::rgb(150, 60, 190)).with_width(2.0),
        );

        let ring: Vec<ScatterPoint3D> = (0..96)
            .map(|index| {
                let angle = index as f64 / 96.0 * std::f64::consts::TAU;
                let radius = 1.25 + 0.12 * (angle * 6.0).sin();
                ScatterPoint3D::new(
                    Vec3::new(
                        (radius * angle.cos()) as f32,
                        (radius * angle.sin()) as f32,
                        (0.55 + 0.35 * (angle * 4.0).sin()) as f32,
                    ),
                    Color::rgb(90, 170, 130),
                )
            })
            .collect();
        model.add_scatter("ring", Scatter3D::from_points(ring).with_point_size(5.0));

        model.add_label(
            "label_cone",
            Label3D::new("Cone", Point3::new(-1.35, -0.7, 1.05))
                .with_color(ink)
                .with_font_size(11.0),
        );
        model.add_label(
            "label_box",
            Label3D::new("Box", Point3::new(0.0, -1.55, 0.8)).with_color(ink).with_font_size(11.0),
        );
        model.add_label(
            "label_arrow",
            Label3D::new("Arrow", Point3::new(0.75, 0.75, 1.3))
                .with_color(ink)
                .with_font_size(11.0),
        );
        model.add_label(
            "label_dot",
            Label3D::new("Dot", Point3::new(-1.25, 1.15, 0.7)).with_color(ink).with_font_size(11.0),
        );
        model.add_label(
            "label_cross",
            Label3D::new("CrossHair", Point3::new(0.15, -0.15, 1.5))
                .with_color(ink)
                .with_font_size(11.0),
        );
    }
    render_widget_svg(&mut chart, width, height)
}

/// Oscilloscope trace: 1000 samples of the two-tone signal with symbol overlay.
pub fn render_oscilloscope() -> String {
    let mut plot =
        base_plot("Oscilloscope", Interval::new(0.0, 1000.0), Interval::new(-1.2, 1.2), 5, 4);
    plot.set_x_axis(PlotAxis::new("Samples", Interval::new(0.0, 1000.0)).with_tick_count(5));
    plot.set_y_axis(PlotAxis::new("Signal", Interval::new(-1.2, 1.2)).with_tick_count(4));
    plot.set_legend_visible(false);
    let count = 1000usize;
    let mut samples = Vec::with_capacity(count);
    for index in 0..count {
        let t = index as f64 / count as f64;
        let x = t * 1000.0;
        let y = (t * std::f64::consts::TAU * 6.0).sin() * 0.72
            + (t * std::f64::consts::TAU * 23.0).sin() * 0.18;
        samples.push((x, y));
    }
    let mut curve = CurveItem::new("Signal", samples)
        .with_color(GALLERY_BLUE)
        .with_symbol(MarkerSymbol::Circle)
        .with_symbol_size(2.4)
        .with_show_symbols(true);
    curve.set_line_width(1.6);
    plot.add_item(Box::new(curve));
    plot.to_svg(900, 560)
}

/// Rolling real-time plot backed by a full cyclic point buffer.
pub fn render_realtime() -> String {
    let mut plot =
        base_plot("Real Time Plot", Interval::new(0.0, 120.0), Interval::new(-1.5, 1.5), 6, 4);
    let mut series = CyclicPointSeries::new(120).with_title("live signal").with_color(GALLERY_BLUE);
    for index in 0..120 {
        let x = index as f64;
        let y = (x * 0.22).sin() + 0.35 * (x * 0.63).cos();
        let _ = series.push(x, y);
    }
    plot.add_item(Box::new(series));
    plot.to_svg(900, 560)
}

/// A composed multi-axis plot: `Plot2D` items inside a `ParasitePlot` canvas.
struct MultiAxisPlot {
    base: BaseWidget,
    parasite: ParasitePlot,
    plot: Plot2D,
}

fn multi_axis_plot_model() -> Plot2D {
    let mut plot = Plot2D::new();
    *plot.layout_config_mut() =
        PlotLayoutConfig::new().without_title().without_legend().without_axes();
    plot.set_show_title(false);
    plot.set_show_axes(false);
    plot.set_legend_visible(false);
    plot.set_title("");
    plot.set_x_axis(PlotAxis::new("X Axis", Interval::new(0.0, 10.0)).with_tick_count(5));
    plot.set_y_axis(PlotAxis::new("Y Axis", Interval::new(-1.5, 1.5)).with_tick_count(4));
    plot.set_grid_enabled(true);

    let mut bars = MultiBarItem::new("");
    bars.set_samples(
        (0..10)
            .map(|index| {
                let x = index as f64 + 0.5;
                let value = 0.35 + 0.85 * (0.6 * x + 0.4).sin().abs();
                SetSample::new(x, vec![value])
            })
            .collect(),
    );
    bars.set_group_width(0.82);
    bars.set_series_color(0, GALLERY_ORANGE.with_alpha(170));
    bars.set_baseline(0.0);
    plot.add_item(Box::new(bars));

    let signal: Vec<(f64, f64)> = (0..=200)
        .map(|index| {
            let x = index as f64 * 10.0 / 200.0;
            (x, 1.35 * (x * 0.62 + 0.1).sin())
        })
        .collect();
    let mut curve = CurveItem::new("", signal).with_color(GALLERY_BLUE);
    curve.set_line_width(2.0);
    plot.add_item(Box::new(curve));

    let fast: Vec<(f64, f64)> = (0..=400)
        .map(|index| {
            let x = index as f64 * 10.0 / 400.0;
            (x, 1.35 * (x * 3.6).sin())
        })
        .collect();
    let mut fast_curve = CurveItem::new("", fast).with_color(GALLERY_PURPLE);
    fast_curve.set_line_width(1.4);
    plot.add_item(Box::new(fast_curve));
    plot
}

impl MultiAxisPlot {
    fn new(geometry: Rect) -> Self {
        let mut parasite = ParasitePlot::new(geometry);
        parasite.model_mut().set_gutter_width(54);
        parasite.attach_axis_with_range(ParasiteEdge::Left, "Y1 Axis Left", -1.5, 1.5);
        parasite.attach_axis_with_range(ParasiteEdge::Left, "Y2 Axis Left", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Left, "Y3 Axis Left", -50.0, 50.0);
        parasite.attach_axis_with_range(ParasiteEdge::Right, "Y1 Axis Right", 0.0, 100.0);
        parasite.attach_axis_with_range(ParasiteEdge::Right, "Y2 Right Axis", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Right, "Y3 Right Axis", -100.0, 100.0);
        parasite.attach_axis_with_range(ParasiteEdge::Top, "X1 Axis Top", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Top, "X2 Top Axis", 0.0, 1000.0);
        parasite.attach_axis_with_range(ParasiteEdge::Bottom, "X1 Axis Bottom", 0.0, 10.0);
        parasite.attach_axis_with_range(ParasiteEdge::Bottom, "X2 Bottom Axis", 0.0, 20.0);
        Self {
            base: BaseWidget::new(WidgetKind::Panel, geometry, "MultiAxisPlot"),
            parasite,
            plot: multi_axis_plot_model(),
        }
    }
}

impl Widget for MultiAxisPlot {
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(720, 420)
    }

    fn accessible_name(&self) -> String {
        "Multi Axes Plot".to_string()
    }

    rust_widgets::impl_draw_bridge!();
}

impl EventHandler for MultiAxisPlot {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        let rect = self.base.geometry();
        if self.parasite.geometry() != rect {
            self.parasite.set_geometry(rect);
        }
        self.parasite.handle_event(event);
    }
}

impl Draw for MultiAxisPlot {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        if self.parasite.geometry() != rect {
            self.parasite.set_geometry(rect);
        }
        self.parasite.model_mut().set_host_rect(rect);
        let canvas = self.parasite.model().canvas_rect();
        {
            let mut adapter = ChartContextAdapter::new(context);
            self.plot.draw(&mut adapter, canvas);
        }
        self.parasite.draw(context);
    }
}

/// Shared canvas surrounded by parasite axes on all four sides.
pub fn render_multi_axes() -> String {
    let (width, height) = (960, 620);
    let mut widget = MultiAxisPlot::new(Rect::new(0, 0, width, height));
    render_widget_svg(&mut widget, width, height)
}

const METER_GAP: i32 = 16;

fn meter_child_rects(geometry: Rect) -> [Rect; 6] {
    let width = geometry.width as i32;
    let height = geometry.height as i32;
    let cell_w = ((width - METER_GAP * 2) / 3).max(1);
    let cell_h = ((height - METER_GAP) / 2).max(1);
    let mut rects = [Rect::new(0, 0, 1, 1); 6];
    for (index, slot) in rects.iter_mut().enumerate() {
        let column = (index % 3) as i32;
        let row = (index / 3) as i32;
        let x = geometry.x + column * (cell_w + METER_GAP);
        let y = geometry.y + row * (cell_h + METER_GAP);
        *slot = Rect::new(x, y, cell_w as u32, cell_h as u32);
    }
    rects
}

fn meter_pointer_position(event: &Event) -> Option<Point> {
    match event {
        Event::MousePress { pos, .. }
        | Event::MouseRelease { pos, .. }
        | Event::MouseMove { pos, .. }
        | Event::MouseDoubleClick { pos, .. }
        | Event::PointerPress { pos, .. }
        | Event::PointerRelease { pos, .. }
        | Event::PointerMove { pos, .. } => Some(*pos),
        _ => None,
    }
}

/// Three compass roses, two dials and a gauge arranged in a 3x2 grid.
struct DialsCompass {
    base: BaseWidget,
    rose: CompassRose,
    fan: CompassRose,
    rose_fine: CompassRose,
    dial: Dial,
    dial_wrap: Dial,
    gauge: Gauge,
}

impl DialsCompass {
    fn new(geometry: Rect) -> Self {
        let rects = meter_child_rects(geometry);
        let light = rust_widgets::style::palette_shared()
            .map(|colors| colors.background.relative_luminance() > 0.5)
            .unwrap_or(true);
        let (gray_face, gray_ink, gray_border) = if light {
            (Color::rgb(196, 196, 196), Color::rgb(45, 45, 45), Color::rgb(115, 115, 115))
        } else {
            (Color::rgb(66, 66, 66), Color::rgb(232, 232, 232), Color::rgb(150, 150, 150))
        };
        let (blue_face, blue_ink, blue_border) = if light {
            (Color::rgb(20, 40, 150), Color::rgb(248, 248, 248), Color::rgb(120, 130, 160))
        } else {
            (Color::rgb(12, 26, 92), Color::rgb(238, 240, 255), Color::rgb(140, 155, 195))
        };
        let (dial_face, dial_ink, dial_border) = if light {
            (Color::rgb(18, 52, 190), Color::rgb(248, 248, 248), Color::rgb(110, 115, 130))
        } else {
            (Color::rgb(12, 34, 122), Color::rgb(238, 240, 250), Color::rgb(150, 155, 175))
        };
        let gauge_style = WidgetStyle::default()
            .with_background(Color::rgb(12, 12, 12))
            .with_text_color(Color::rgb(250, 215, 30))
            .with_border(Color::rgb(90, 90, 90), 1, 0);
        let gray_style = WidgetStyle::default()
            .with_background(gray_face)
            .with_text_color(gray_ink)
            .with_border(gray_border, 1, 0);
        let blue_style = WidgetStyle::default()
            .with_background(blue_face)
            .with_text_color(blue_ink)
            .with_border(blue_border, 1, 0);
        let dial_style = WidgetStyle::default()
            .with_background(dial_face)
            .with_text_color(dial_ink)
            .with_border(dial_border, 1, 0);

        let mut rose = CompassRose::new(rects[0]);
        rose.set_rays(8);
        rose.set_heading(0.0);
        rose.set_size_ratio(0.72);
        rose.set_style(gray_style.clone());

        let mut fan = CompassRose::new(rects[1]);
        fan.set_rose_style(RoseStyle::Fan);
        fan.set_rays(4);
        fan.set_heading(45.0);
        fan.set_size_ratio(0.68);
        fan.set_style(gray_style.clone());

        let mut rose_fine = CompassRose::new(rects[2]);
        rose_fine.set_rays(12);
        rose_fine.set_heading(300.0);
        rose_fine.set_size_ratio(0.76);
        rose_fine.set_style(blue_style);

        let mut dial = Dial::new(rects[3]);
        dial.set_range(0, 300);
        dial.set_value(30);
        dial.set_notches_visible(true);
        dial.set_style(dial_style);

        let mut dial_wrap = Dial::new(rects[4]);
        dial_wrap.set_range(-180, 180);
        dial_wrap.set_value(-45);
        dial_wrap.set_notches_visible(true);
        dial_wrap.set_wrapping(true);
        dial_wrap.set_style(gray_style);

        let mut gauge = Gauge::new(rects[5]);
        gauge.set_value(72.0);
        gauge.set_needle_style(GaugeNeedleStyle::Triangle);
        gauge.set_tick_count(10);
        gauge.set_style(gauge_style);
        gauge.set_zones(vec![
            GaugeZone::new(0.0, 50.0, Color::rgb(80, 180, 120)),
            GaugeZone::new(50.0, 80.0, Color::rgb(240, 190, 70)),
            GaugeZone::new(80.0, 100.0, Color::rgb(220, 80, 70)),
        ]);

        Self {
            base: BaseWidget::new(WidgetKind::Panel, geometry, "DialsCompass"),
            rose,
            fan,
            rose_fine,
            dial,
            dial_wrap,
            gauge,
        }
    }

    fn update_geometry(&mut self, rects: &[Rect; 6]) {
        self.rose.set_geometry(rects[0]);
        self.fan.set_geometry(rects[1]);
        self.rose_fine.set_geometry(rects[2]);
        self.dial.set_geometry(rects[3]);
        self.dial_wrap.set_geometry(rects[4]);
        self.gauge.set_geometry(rects[5]);
    }
}

impl Widget for DialsCompass {
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(640, 420)
    }

    fn accessible_name(&self) -> String {
        "Dials and Compass".to_string()
    }

    rust_widgets::impl_draw_bridge!();
}

impl EventHandler for DialsCompass {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        let rects = meter_child_rects(self.base.geometry());
        self.update_geometry(&rects);
        if let Some(pos) = meter_pointer_position(event) {
            if rects[0].contains_point(pos) {
                self.rose.handle_event(event);
            }
            if rects[1].contains_point(pos) {
                self.fan.handle_event(event);
            }
            if rects[2].contains_point(pos) {
                self.rose_fine.handle_event(event);
            }
            if rects[3].contains_point(pos) {
                self.dial.handle_event(event);
            }
            if rects[4].contains_point(pos) {
                self.dial_wrap.handle_event(event);
            }
            if rects[5].contains_point(pos) {
                self.gauge.handle_event(event);
            }
        } else if matches!(event, Event::MouseLeave { .. }) {
            self.rose.handle_event(event);
            self.fan.handle_event(event);
            self.rose_fine.handle_event(event);
            self.dial.handle_event(event);
            self.dial_wrap.handle_event(event);
            self.gauge.handle_event(event);
        }
    }
}

impl Draw for DialsCompass {
    fn draw(&mut self, context: &mut RenderContext) {
        let geometry = self.base.geometry();
        if geometry.width == 0 || geometry.height == 0 {
            return;
        }
        let rects = meter_child_rects(geometry);
        self.update_geometry(&rects);
        self.rose.draw(context);
        self.fan.draw(context);
        self.rose_fine.draw(context);
        self.dial.draw(context);
        self.dial_wrap.draw(context);
        self.gauge.draw(context);
    }
}

/// Meter board combining three compass roses, two dials and a gauge.
pub fn render_dials_compass() -> String {
    let (width, height) = (760, 500);
    let mut widget = DialsCompass::new(Rect::new(0, 0, width, height));
    render_widget_svg(&mut widget, width, height)
}

/// Interactive plot with zoom/pan, a seeded crosshair and a hover tooltip.
pub fn render_interaction() -> String {
    use rust_widgets::widget::companions::{ChartTooltip, TooltipLine};
    use rust_widgets_plots::engine::mapper::PointMapper;
    use rust_widgets_plots::engine::ChartCrosshair;
    use rust_widgets_plots::interact::PlotInteractions;

    let (width, height) = (900, 560);
    let rect = Rect::new(0, 0, width, height);
    let x_range = Interval::new(0.0, 10.0);
    let y_range = Interval::new(-2.0, 2.0);
    let signal = |x: f64| (x * 0.8).sin() * 1.6;
    let mut plot = Plot2DWidget::new(rect);
    plot.set_title("Axis Interaction");
    plot.set_x_axis(PlotAxis::new("X Axis", x_range).with_tick_count(6));
    plot.set_y_axis(PlotAxis::new("Y Axis", y_range).with_tick_count(5));
    plot.set_grid_enabled(true);
    let points: Vec<(f64, f64)> =
        (0..=100).map(|index| (index as f64 * 0.1, signal(index as f64 * 0.1))).collect();
    let mut curve = CurveItem::new("Signal", points)
        .with_color(GALLERY_BLUE)
        .with_symbol(MarkerSymbol::Circle)
        .with_symbol_size(3.5)
        .with_show_symbols(true);
    curve.set_line_width(2.0);
    plot.model_mut().add_item(Box::new(curve));
    let band: Vec<(f64, f64)> = (0..=100)
        .map(|index| {
            let x = index as f64 * 0.1;
            (x, 0.9 * (x * 1.3 + 0.6).cos())
        })
        .collect();
    let mut second = CurveItem::new("Reference", band).with_color(GALLERY_PURPLE);
    second.set_line_width(1.4);
    plot.model_mut().add_item(Box::new(second));
    plot.attach_interactions(PlotInteractions::new());

    let canvas = plot.model().layout_in(rect).canvas;
    let mapper = PointMapper::new(canvas, x_range, y_range);
    let sample_x = 2.5;
    let sample_y = signal(sample_x);
    if let Some((px, py)) = mapper.map(sample_x, sample_y) {
        let anchor = Point::new(px.round() as i32, py.round() as i32);
        let mut crosshair = ChartCrosshair::new(canvas);
        crosshair.show_at_data(anchor, (sample_x, sample_y));
        plot.attach_crosshair(crosshair);
        let mut tooltip = ChartTooltip::new(rect);
        tooltip.show_at(
            anchor,
            vec![
                TooltipLine::colored(
                    format!("Signal: ({sample_x:.2}, {sample_y:.2})"),
                    GALLERY_BLUE,
                ),
                TooltipLine::new("Wheel: zoom / Drag: pan"),
            ],
        );
        plot.attach_tooltip(tooltip);
    }
    render_widget_svg(&mut plot, width, height)
}

/// Renders every gallery-style scene into `(file stem, svg)` pairs.
pub fn render_all() -> Vec<(&'static str, String)> {
    vec![
        ("simpleplot", render_simpleplot()),
        ("scatterplot", render_scatterplot()),
        ("bar_chart_grouped", render_grouped_bars()),
        ("box_chart", render_box_chart()),
        ("spectrogram", render_spectrogram()),
        ("vector_field", render_vector_field()),
        ("trading_chart", render_trading_chart()),
        ("polar_plot", render_polar()),
        ("figure_sheet", render_figure()),
        ("surface_3d", render_surface_3d()),
        ("enrichments_3d", render_enrichments_3d()),
        ("oscilloscope", render_oscilloscope()),
        ("realtime", render_realtime()),
        ("multi_axes", render_multi_axes()),
        ("dials_compass", render_dials_compass()),
        ("interaction", render_interaction()),
    ]
}
