// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar plot example: a spiral and a rose curve on a radial grid with a legend.

use std::f64::consts::PI;

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::Widget;
use rust_widgets_plots::base::{Interval, PolarPoint};
use rust_widgets_plots::polar::{PolarChart, PolarCurve, PolarGrid};

use super::common::{CHART_BLUE, CHART_RED};

/// Spiral plus rose curve on a polar grid.
pub fn build_polar_plot(rect: Rect) -> Box<dyn Widget> {
    let mut chart = PolarChart::new(rect);
    chart.set_title("Polar Plot Demo");
    chart.set_margin(52.0);
    chart.set_radial_scale(Interval::new(0.0, 8.0));
    chart.set_angular_scale(Interval::new(-PI, PI));
    chart.set_tick_counts(4, 12);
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
            .with_color(CHART_BLUE)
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
        PolarCurve::new("Rose", rose).with_color(CHART_RED).with_line_width(1.6).with_legend("Rose"),
    ));
    Box::new(chart)
}
