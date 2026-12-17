// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Composite 2D plot examples built from `Plot2D` controls and the item family.
//!
//! Every function takes the control rectangle and returns the composed widget, so the live
//! window and the SVG export render the same construction.

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::Widget;
use rust_widgets_plots::base::{BoxSample, ColorMapPreset, Interval, SetSample, VectorSample};
use rust_widgets_plots::engine::PlotAxis;
use rust_widgets_plots::items::{
    BoxPlotItem, CurveItem, Marker, MarkerItem, MarkerSymbol, MultiBarItem, OhlcSample,
    SpectrogramItem, TradingItem, TradingStyle, VectorFieldItem,
};

use super::common::{self, CHART_BLUE, CHART_BOX_BLUE, CHART_BOX_RED, CHART_GOLD, CHART_PURPLE};

/// Simple curve with circular symbols and a legend.
pub fn build_simple_plot(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Plot Demo",
        Interval::new(0.0, 5.0),
        Interval::new(0.0, 10.0),
        5,
        5,
    );
    let points = vec![(0.0, 4.5), (1.0, 3.0), (2.0, 4.6), (3.0, 6.9), (4.0, 8.0), (5.0, 7.2)];
    let mut curve = CurveItem::new("Some Points", points)
        .with_color(CHART_BLUE)
        .with_symbol(MarkerSymbol::Circle)
        .with_symbol_size(4.5)
        .with_show_symbols(true);
    curve.set_line_width(2.0);
    plot.model_mut().add_item(Box::new(curve));
    Box::new(plot)
}

/// Dense purple scatter point cloud.
pub fn build_scatter_plot(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Scatter Plot",
        Interval::new(0.0, 23.0),
        Interval::new(0.0, 8.0),
        6,
        4,
    );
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
    let mut item = MarkerItem::from_markers("", markers)
        .with_symbol(MarkerSymbol::Circle)
        .with_color(CHART_PURPLE);
    item.set_size(1.4);
    plot.model_mut().add_item(Box::new(item));
    Box::new(plot)
}

/// Grouped bars with three series and a legend.
pub fn build_bar_chart(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Bar Chart",
        Interval::new(-0.5, 4.5),
        Interval::new(0.0, 10.0),
        5,
        5,
    );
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
    bars.set_series_color(0, CHART_PURPLE);
    bars.set_series_color(1, CHART_BLUE);
    bars.set_series_color(2, CHART_GOLD);
    plot.model_mut().add_item(Box::new(bars));
    let legend = plot.model_mut().legend_mut();
    legend.clear();
    for (label, color) in [("Bar 0", CHART_PURPLE), ("Bar 1", CHART_BLUE), ("Bar 2", CHART_GOLD)] {
        legend.add_entry(label, color);
    }
    Box::new(plot)
}

/// Box chart with whiskers, outliers and a legend.
pub fn build_box_chart(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Box Chart Example",
        Interval::new(0.5, 4.5),
        Interval::new(0.0, 120.0),
        8,
        6,
    );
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
    blue_item.set_color(CHART_BOX_BLUE.with_alpha(220));
    blue_item.set_fill_color(CHART_BOX_BLUE.with_alpha(170));
    blue_item.set_line_width(1.4);
    blue_item.set_outlier_radius(2.5);
    let mut red_item = BoxPlotItem::new("Calculated from Raw Data", red);
    red_item.set_color(CHART_BOX_RED.with_alpha(220));
    red_item.set_fill_color(CHART_BOX_RED.with_alpha(170));
    red_item.set_line_width(1.4);
    red_item.set_outlier_radius(2.5);
    plot.model_mut().add_item(Box::new(blue_item));
    plot.model_mut().add_item(Box::new(red_item));
    plot.model_mut().layout_config_mut().legend_width = 150;
    Box::new(plot)
}

/// Spectrogram density field rendered with the viridis preset.
pub fn build_spectrogram(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Spectrogram",
        Interval::new(-1.5, 1.5),
        Interval::new(-1.5, 1.5),
        6,
        6,
    );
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
    if let Some(item) = SpectrogramItem::from_matrix(
        "",
        rows,
        columns,
        values,
        Interval::new(-1.5, 1.5),
        Interval::new(-1.5, 1.5),
    ) {
        let mut item = item;
        item.set_preset(ColorMapPreset::Viridis);
        plot.model_mut().add_item(Box::new(item));
    }
    Box::new(plot)
}

/// Vector field with arrows coloured by magnitude.
pub fn build_vector_field(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Vector Field",
        Interval::new(-10.0, 10.0),
        Interval::new(-10.0, 10.0),
        5,
        5,
    );
    let mut samples = Vec::new();
    let grid: Vec<f64> = (-10..=10).step_by(2).map(f64::from).collect();
    for &y in &grid {
        for &x in &grid {
            samples.push(VectorSample::new(x, y, -y, x));
        }
    }
    let mut field = VectorFieldItem::new("Vector Field", samples).with_color(CHART_PURPLE);
    field.set_color_map(Some(Box::new(ColorMapPreset::Plasma.linear())));
    field.set_line_width(1.4);
    plot.model_mut().add_item(Box::new(field));
    Box::new(plot)
}

/// OHLC candlestick trading chart.
pub fn build_trading_chart(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Trading Chart",
        Interval::new(0.0, 60.0),
        Interval::new(20.0, 70.0),
        6,
        5,
    );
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
    plot.model_mut().add_item(Box::new(trading));
    Box::new(plot)
}
