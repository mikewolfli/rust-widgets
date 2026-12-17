// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Live-style examples: an oscilloscope waveform and a rolling real-time plot.
//!
//! Both scenes are driven by the window's shared live-control strip: `Start` advances the
//! waveform/driver state, `Clear` resets it, and `Symbols` / `Points` / `Delay` configure the
//! oscilloscope trace. The helpers here are public because the app reuses them when a control
//! changes, so the initial scene and the updated frames share one construction.

use rust_widgets::core::Rect;
use rust_widgets::widget::Widget;
use rust_widgets_plots::base::{CyclicPointSeries, Interval};
use rust_widgets_plots::engine::plot2d::PlotAxis;
use rust_widgets_plots::items::{CurveItem, MarkerSymbol};

use super::common::{self, CHART_BLUE};

/// Number of samples drawn by the initial oscilloscope trace.
pub const OSCILLOSCOPE_POINTS: usize = 1000;
/// Initial phase delay (in the spin-box units) of the oscilloscope trace.
pub const OSCILLOSCOPE_DELAY: i32 = 0;
/// Ring-buffer capacity of the real-time rolling window.
pub const REALTIME_CAPACITY: usize = 120;

/// Builds the oscilloscope trace for `points` samples, `delay` phase units and symbol overlay.
pub fn oscilloscope_curve(points: usize, delay: i32, symbols: bool) -> CurveItem {
    let count = points.clamp(2, 1000);
    let phase = delay as f64 / 100.0 * std::f64::consts::TAU * 0.5;
    let mut samples = Vec::with_capacity(count);
    for index in 0..count {
        let t = index as f64 / count as f64;
        let x = t * 1000.0;
        let y = (t * std::f64::consts::TAU * 6.0 + phase).sin() * 0.72
            + (t * std::f64::consts::TAU * 23.0 + phase * 2.0).sin() * 0.18;
        samples.push((x, y));
    }
    let mut curve = CurveItem::new("Signal", samples)
        .with_color(CHART_BLUE)
        .with_symbol(MarkerSymbol::Circle)
        .with_symbol_size(if count > 500 { 2.4 } else { 3.6 })
        .with_show_symbols(symbols);
    curve.set_line_width(1.6);
    curve
}

/// An empty oscilloscope trace used by the Clear button.
pub fn empty_oscilloscope_curve() -> CurveItem {
    CurveItem::new("Signal", Vec::new()).with_color(CHART_BLUE)
}

/// An empty real-time ring buffer used by the Clear button.
pub fn empty_realtime_series() -> CyclicPointSeries {
    CyclicPointSeries::new(REALTIME_CAPACITY).with_title("live signal").with_color(CHART_BLUE)
}

/// The oscilloscope control with the default waveform.
pub fn build_oscilloscope(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Oscilloscope",
        Interval::new(0.0, 1000.0),
        Interval::new(-1.2, 1.2),
        5,
        4,
    );
    plot.set_x_axis(PlotAxis::new("Samples", Interval::new(0.0, 1000.0)).with_tick_count(5));
    plot.set_y_axis(PlotAxis::new("Signal", Interval::new(-1.2, 1.2)).with_tick_count(4));
    plot.set_legend_visible(false);
    plot.model_mut().add_item(Box::new(oscilloscope_curve(
        OSCILLOSCOPE_POINTS,
        OSCILLOSCOPE_DELAY,
        true,
    )));
    Box::new(plot)
}

/// Sample generator for the rolling real-time signal.
pub fn realtime_value(x: f64) -> f64 {
    (x * 0.22).sin() + 0.35 * (x * 0.63).cos()
}

/// Builds a full ring buffer of deterministic samples.
pub fn initial_realtime_series() -> CyclicPointSeries {
    let mut series =
        CyclicPointSeries::new(REALTIME_CAPACITY).with_title("live signal").with_color(CHART_BLUE);
    for index in 0..REALTIME_CAPACITY {
        let x = index as f64;
        series.push(x, realtime_value(x));
    }
    series
}

/// The real-time rolling window control.
pub fn build_realtime(rect: Rect) -> Box<dyn Widget> {
    let mut plot = common::plot_widget(
        rect,
        "Real Time Plot",
        Interval::new(0.0, REALTIME_CAPACITY as f64),
        Interval::new(-1.5, 1.5),
        6,
        4,
    );
    plot.model_mut().add_item(Box::new(initial_realtime_series()));
    Box::new(plot)
}
