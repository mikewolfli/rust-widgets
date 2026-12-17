// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Multi-plot figure example: four grid cells plus a spanning multi-axis cell.

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::Widget;
use rust_widgets_plots::engine::charts::{AreaChart, BarChart, LineChart, ScatterChart};
use rust_widgets_plots::engine::types::{Axis, AxisEdge, Chart, ChartSeries, DataPoint};
use rust_widgets_plots::figure::{FigureLayoutMode, FractionRect, FractionalLayout, PlotFigure};

use super::common::{CHART_BLUE, CHART_GREEN, CHART_ORANGE, CHART_PURPLE};

fn series(name: &str, color: Color, points: Vec<(f64, f64)>) -> ChartSeries {
    ChartSeries {
        name: name.to_string(),
        data: points.into_iter().map(|(x, y)| DataPoint { x, y, label: None }).collect(),
        color,
        visible: true,
    }
}

fn fraction(x: f64, y: f64, width: f64, height: f64) -> FractionRect {
    FractionRect::new(x, y, width, height).expect("the figure fractions are constant and valid")
}

fn line_panel() -> LineChart {
    let mut chart = LineChart::new();
    chart.set_title("Line Chart (Top-Left)".to_string());
    chart.set_x_axis_label("X Axis".to_string());
    chart.set_y_axis_label("Y Axis".to_string());
    chart.set_grid_enabled(true);
    chart.set_x_tick_count(5);
    chart.set_y_tick_count(4);
    chart.add_series(series(
        "signal",
        CHART_BLUE,
        vec![(0.0, 1.0), (1.0, 4.0), (2.0, 2.0), (3.0, 5.0), (4.0, 3.0)],
    ));
    chart
}

fn bar_panel() -> BarChart {
    let mut chart = BarChart::new();
    chart.set_title("Bar Chart (Top-Right)".to_string());
    chart.set_x_axis_label("Day".to_string());
    chart.set_y_axis_label("Price".to_string());
    chart.set_grid_enabled(true);
    chart.set_x_tick_count(5);
    chart.set_y_tick_count(4);
    chart.add_series(series(
        "bars",
        CHART_PURPLE,
        vec![(0.0, 6.0), (1.0, 8.0), (2.0, 5.0), (3.0, 9.0), (4.0, 4.0)],
    ));
    chart
}

fn scatter_panel() -> ScatterChart {
    let mut chart = ScatterChart::new();
    chart.set_title("Scatter Plot (Cell 1,0)".to_string());
    chart.set_x_axis_label("X Axis".to_string());
    chart.set_y_axis_label("Y Axis".to_string());
    chart.set_grid_enabled(true);
    chart.set_x_tick_count(5);
    chart.set_y_tick_count(4);
    chart.set_point_radius(2.4);
    let cloud = (0..120)
        .map(|i| {
            let x = i as f64 * 0.05;
            (x, (x * 1.7).sin() * 2.0 + 4.0 + (i % 7) as f64 * 0.1)
        })
        .collect();
    chart.add_series(series("cloud", CHART_PURPLE, cloud));
    chart
}

fn area_panel() -> AreaChart {
    let mut chart = AreaChart::new();
    chart.set_title("Interval Curve (Cell 1,1)".to_string());
    chart.set_x_axis_label("Day".to_string());
    chart.set_y_axis_label("Temp (C)".to_string());
    chart.set_grid_enabled(true);
    chart.set_x_tick_count(6);
    chart.set_y_tick_count(4);
    let wave = (0..40)
        .map(|i| {
            let x = i as f64 * 0.5;
            (x, 5.0 + (x * 0.45).sin() * 2.5)
        })
        .collect();
    chart.add_series(series("interval", CHART_GREEN, wave));
    chart
}

fn grid_panel() -> LineChart {
    let mut chart = LineChart::new();
    chart.set_title("Grid Layout (3x2, Cell 2,0-1)".to_string());
    chart.set_x_axis_label("X Axis".to_string());
    chart.set_y_axis_label("Y Axis".to_string());
    chart.set_grid_enabled(true);
    chart.set_x_tick_count(6);
    chart.set_y_tick_count(4);
    let slow = (0..=60)
        .map(|index| {
            let x = index as f64 * 10.0 / 60.0;
            (x, (x * 0.62).sin() * 1.4)
        })
        .collect();
    let fast = (0..=120)
        .map(|index| {
            let x = index as f64 * 10.0 / 120.0;
            (x, (x * 3.4).cos() * 0.9)
        })
        .collect();
    chart.add_series(series("slow", CHART_BLUE, slow));
    chart.add_series(series("fast", CHART_ORANGE, fast));
    chart.attach_axis(Axis::new("Y1 Axis Right").with_range(0.0, 1000.0), AxisEdge::Right);
    chart.attach_axis(Axis::new("X1 Axis Top").with_range(0.0, 1000.0), AxisEdge::Top);
    chart.attach_axis(Axis::new("Y2 Axis Left").with_range(-50.0, 50.0), AxisEdge::Left);
    chart
}

/// 2x2 panels plus a bottom cell spanning both columns.
pub fn build_figure_sheet(rect: Rect) -> Box<dyn Widget> {
    let mut figure = PlotFigure::with_grid(rect, 3, 2);
    figure.set_title("Figure Sheet");
    let mut layout = FractionalLayout::new();
    layout.insert(0, fraction(0.0, 0.0, 0.5, 0.34));
    layout.insert(1, fraction(0.5, 0.0, 0.5, 0.34));
    layout.insert(2, fraction(0.0, 0.34, 0.5, 0.33));
    layout.insert(3, fraction(0.5, 0.34, 0.5, 0.33));
    layout.insert(4, fraction(0.0, 0.67, 1.0, 0.33));
    let model = figure.model_mut();
    model.set_layout_mode(FigureLayoutMode::Fractional);
    model.set_fractional_layout(Some(layout));
    let _ = model.add_chart(Box::new(line_panel()));
    let _ = model.add_chart(Box::new(bar_panel()));
    let _ = model.add_chart(Box::new(scatter_panel()));
    let _ = model.add_chart(Box::new(area_panel()));
    let _ = model.add_chart(Box::new(grid_panel()));
    Box::new(figure)
}
