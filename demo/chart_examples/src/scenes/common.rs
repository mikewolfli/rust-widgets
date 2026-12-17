// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared colours and the base `Plot2D` control setup used by the 2D scenes.

use rust_widgets::core::{Color, Rect};
use rust_widgets_plots::base::Interval;
use rust_widgets_plots::engine::plot2d::PlotAxis;
use rust_widgets_plots::engine::Plot2D;

/// Gallery blue used for the primary curve.
pub const CHART_BLUE: Color = Color::rgb(70, 130, 180);
/// Gallery purple used for the scatter cloud and one bar series.
pub const CHART_PURPLE: Color = Color::rgb(150, 60, 190);
/// Gallery gold used for the third bar series.
pub const CHART_GOLD: Color = Color::rgb(255, 215, 0);
/// Gallery red used for the rose curve.
pub const CHART_RED: Color = Color::rgb(214, 39, 40);
/// Gallery orange used for the multi-axis bars.
pub const CHART_ORANGE: Color = Color::rgb(240, 160, 60);
/// Gallery green used for the interval curve.
pub const CHART_GREEN: Color = Color::rgb(70, 170, 130);
/// Box chart blue.
pub const CHART_BOX_BLUE: Color = Color::rgb(104, 158, 214);
/// Box chart red.
pub const CHART_BOX_RED: Color = Color::rgb(214, 112, 112);
/// Dark ink for labels and 3D frame lines on a light backdrop.
pub const CHART_INK: Color = Color::rgb(40, 40, 40);

/// Builds a gallery-styled `Plot2D` control with grid, title and both axes configured.
pub fn plot_widget(
    rect: Rect,
    title: &str,
    x: Interval,
    y: Interval,
    x_ticks: usize,
    y_ticks: usize,
) -> Plot2D {
    let mut plot = Plot2D::new(rect);
    plot.set_title(title);
    plot.set_x_axis(PlotAxis::new("X Axis", x).with_tick_count(x_ticks));
    plot.set_y_axis(PlotAxis::new("Y Axis", y).with_tick_count(y_ticks));
    plot.set_grid_enabled(true);
    plot
}
