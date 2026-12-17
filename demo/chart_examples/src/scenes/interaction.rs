// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Axis interaction example: a `Plot2D` control with wheel zoom, drag pan, a crosshair and a
//! tooltip. The crosshair and tooltip are seeded at one sample so exported SVG shows the overlay
//! state, while pointer motion drives them live in the window.

use rust_widgets::core::{Point, Rect};
use rust_widgets::widget::companions::{ChartTooltip, TooltipLine};
use rust_widgets::widget::Widget;
use rust_widgets_plots::base::Interval;
use rust_widgets_plots::engine::mapper::PointMapper;
use rust_widgets_plots::engine::ChartCrosshair;
use rust_widgets_plots::interact::PlotInteractions;
use rust_widgets_plots::items::{CurveItem, MarkerSymbol};

use super::common::{self, CHART_BLUE, CHART_PURPLE};

const X_RANGE: (f64, f64) = (0.0, 10.0);
const Y_RANGE: (f64, f64) = (-2.0, 2.0);

fn x_range() -> Interval {
    Interval::new(X_RANGE.0, X_RANGE.1)
}

fn y_range() -> Interval {
    Interval::new(Y_RANGE.0, Y_RANGE.1)
}

fn signal(x: f64) -> f64 {
    (x * 0.8).sin() * 1.6
}

/// Interactive plot with zoom/pan, crosshair and hover tooltip.
pub fn build_interaction(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(rect, "Axis Interaction", x_range(), y_range(), 6, 5);
    let points: Vec<(f64, f64)> =
        (0..=100).map(|index| (index as f64 * 0.1, signal(index as f64 * 0.1))).collect();
    let mut curve = CurveItem::new("Signal", points)
        .with_color(CHART_BLUE)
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
    let mut second = CurveItem::new("Reference", band).with_color(CHART_PURPLE);
    second.set_line_width(1.4);
    plot.model_mut().add_item(Box::new(second));

    plot.attach_interactions(PlotInteractions::new());

    let canvas = plot.model().layout_in(rect).canvas;
    let mapper = PointMapper::new(canvas, x_range(), y_range());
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
                TooltipLine::colored(format!("Signal: ({sample_x:.2}, {sample_y:.2})"), CHART_BLUE),
                TooltipLine::new("Wheel: zoom / Drag: pan"),
            ],
        );
        plot.attach_tooltip(tooltip);
    }
    Box::new(plot)
}
