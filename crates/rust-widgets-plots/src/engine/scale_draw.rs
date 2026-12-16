// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Tick label formatting and scale drawing helpers.
//!
//! [`AxisScaleDraw`] draws linear axis ticks and labels through a
//! [`ChartContext`] and accepts a formatter hook. [`RoundScaleDraw`] computes the
//! tick geometry of a circular (dial/gauge style) scale using the same formatter
//! protocol.

use std::sync::Arc;

use rust_widgets::core::{Color, Point, Rect};

use crate::base::Interval;
use crate::engine::types::ChartContext;

/// Shared formatter hook turning a tick value into a label string.
pub type LabelFormatter = Arc<dyn Fn(f64) -> String + Send + Sync>;

/// Default tick label formatting: at most four decimal places, trailing zeros removed.
pub fn format_tick_label(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_positive() { "inf".to_string() } else { "-inf".to_string() };
    }
    let rounded = if value.abs() < 5e-13 { 0.0 } else { value };
    let mut text = format!("{:.4}", rounded);
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" {
        "0".to_string()
    } else {
        text
    }
}

/// Orientation of an axis drawn by [`AxisScaleDraw`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickAxis {
    /// Horizontal axis along the bottom edge of the canvas.
    Horizontal,
    /// Vertical axis along the left edge of the canvas.
    Vertical,
}

/// Linear axis tick and label renderer with a formatter hook.
#[derive(Clone)]
pub struct AxisScaleDraw {
    tick_count: usize,
    formatter: Option<LabelFormatter>,
}

impl Default for AxisScaleDraw {
    fn default() -> Self {
        Self::new()
    }
}

impl AxisScaleDraw {
    /// Creates a scale drawing helper with five tick intervals and default formatting.
    pub fn new() -> Self {
        Self { tick_count: 5, formatter: None }
    }

    /// Sets the number of tick intervals (at least one).
    pub fn with_tick_count(mut self, tick_count: usize) -> Self {
        self.tick_count = tick_count.max(1);
        self
    }

    /// Sets the number of tick intervals (at least one).
    pub fn set_tick_count(&mut self, tick_count: usize) {
        self.tick_count = tick_count.max(1);
    }

    /// The number of tick intervals.
    pub fn tick_count(&self) -> usize {
        self.tick_count.max(1)
    }

    /// Installs a custom label formatter.
    pub fn with_formatter<F>(mut self, formatter: F) -> Self
    where
        F: Fn(f64) -> String + Send + Sync + 'static,
    {
        self.formatter = Some(Arc::new(formatter));
        self
    }

    /// Installs a custom label formatter.
    pub fn set_formatter<F>(&mut self, formatter: F)
    where
        F: Fn(f64) -> String + Send + Sync + 'static,
    {
        self.formatter = Some(Arc::new(formatter));
    }

    /// Removes any custom formatter, restoring the default formatting.
    pub fn clear_formatter(&mut self) {
        self.formatter = None;
    }

    /// Formats one tick value through the formatter hook or the default formatter.
    pub fn format_label(&self, value: f64) -> String {
        match &self.formatter {
            Some(formatter) => formatter(value),
            None => format_tick_label(value),
        }
    }

    /// The tick values over `interval`, endpoints included.
    ///
    /// Non-finite intervals produce no ticks; a degenerate interval produces a
    /// single tick at its value.
    pub fn tick_values(&self, interval: Interval) -> Vec<f64> {
        if !interval.min.is_finite() || !interval.max.is_finite() {
            return Vec::new();
        }
        if interval.max <= interval.min {
            return vec![interval.min];
        }
        let intervals = self.tick_count.max(1);
        let span = interval.max - interval.min;
        (0..=intervals)
            .map(|index| interval.min + span * (index as f64 / intervals as f64))
            .collect()
    }

    /// Tick values paired with their formatted labels.
    pub fn tick_labels(&self, interval: Interval) -> Vec<(f64, String)> {
        self.tick_values(interval)
            .into_iter()
            .map(|value| (value, self.format_label(value)))
            .collect()
    }

    /// Draws an axis line, ticks and labels along the edge of `canvas`.
    pub fn draw_axis(
        &self,
        ctx: &mut dyn ChartContext,
        interval: Interval,
        canvas: Rect,
        axis: TickAxis,
        color: Color,
    ) {
        if !interval.min.is_finite() || !interval.max.is_finite() {
            return;
        }
        let labels = self.tick_labels(interval);
        if labels.is_empty() {
            return;
        }
        let font_size = 10.0_f32;
        let span = interval.max - interval.min;
        match axis {
            TickAxis::Horizontal => {
                let baseline = canvas.y.saturating_add(canvas.height as i32);
                let left = canvas.x as f32;
                let right = left + canvas.width as f32;
                ctx.draw_line(
                    Point::from_f32(left, baseline as f32),
                    Point::from_f32(right, baseline as f32),
                    1.0,
                    color,
                );
                for (value, label) in labels {
                    let fraction = if span > 0.0 {
                        ((value - interval.min) / span).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let x = left + canvas.width as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(x, baseline as f32 - 4.0),
                        Point::from_f32(x, baseline as f32),
                        1.0,
                        color,
                    );
                    let width = ctx.measure_text(&label, font_size);
                    ctx.draw_text(
                        &label,
                        Point::from_f32(x - width * 0.5, baseline as f32 + 2.0),
                        font_size,
                        color,
                    );
                }
            }
            TickAxis::Vertical => {
                let baseline = canvas.x;
                let top = canvas.y as f32;
                let bottom = top + canvas.height as f32;
                ctx.draw_line(
                    Point::from_f32(baseline as f32, top),
                    Point::from_f32(baseline as f32, bottom),
                    1.0,
                    color,
                );
                for (value, label) in labels {
                    let fraction = if span > 0.0 {
                        ((value - interval.min) / span).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let y = bottom - canvas.height as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(baseline as f32 - 4.0, y),
                        Point::from_f32(baseline as f32, y),
                        1.0,
                        color,
                    );
                    let width = ctx.measure_text(&label, font_size);
                    ctx.draw_text(
                        &label,
                        Point::from_f32(baseline as f32 - 4.0 - width, y - font_size * 0.5),
                        font_size,
                        color,
                    );
                }
            }
        }
    }
}

/// One tick of a [`RoundScaleDraw`], with inner/outer geometry and a label.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundTick {
    /// Tick value in data space.
    pub value: f64,
    /// Position along the scale in `0.0..=1.0`.
    pub fraction: f64,
    /// Angle in radians, clockwise in screen space.
    pub angle: f64,
    /// Inner end of the tick mark.
    pub inner: (f32, f32),
    /// Outer end of the tick mark, on the scale circle.
    pub outer: (f32, f32),
    /// Anchor point just outside the tick where its label is drawn.
    pub label_pos: (f32, f32),
    /// Formatted tick label.
    pub label: String,
}

/// Circular scale renderer computing tick geometry on an arc.
#[derive(Clone)]
pub struct RoundScaleDraw {
    center: (f32, f32),
    radius: f32,
    start_angle: f64,
    end_angle: f64,
    tick_count: usize,
    tick_length: f32,
    label_offset: f32,
    formatter: Option<LabelFormatter>,
}

impl RoundScaleDraw {
    /// Creates a round scale centred at `center` with `radius`, spanning
    /// `start_angle..end_angle` radians (clockwise in screen space).
    pub fn new(center: (f32, f32), radius: f32, start_angle: f64, end_angle: f64) -> Self {
        Self {
            center,
            radius,
            start_angle,
            end_angle,
            tick_count: 10,
            tick_length: 6.0,
            label_offset: 10.0,
            formatter: None,
        }
    }

    /// Sets the number of tick intervals (at least one).
    pub fn with_tick_count(mut self, tick_count: usize) -> Self {
        self.tick_count = tick_count.max(1);
        self
    }

    /// Sets the number of tick intervals (at least one).
    pub fn set_tick_count(&mut self, tick_count: usize) {
        self.tick_count = tick_count.max(1);
    }

    /// The number of tick intervals.
    pub fn tick_count(&self) -> usize {
        self.tick_count.max(1)
    }

    /// Sets the tick mark length in pixels.
    pub fn with_tick_length(mut self, tick_length: f32) -> Self {
        self.tick_length = if tick_length.is_finite() { tick_length.max(0.0) } else { 0.0 };
        self
    }

    /// Sets the radial offset of tick labels beyond the scale circle.
    pub fn with_label_offset(mut self, label_offset: f32) -> Self {
        self.label_offset = if label_offset.is_finite() { label_offset } else { 0.0 };
        self
    }

    /// Installs a custom label formatter.
    pub fn with_formatter<F>(mut self, formatter: F) -> Self
    where
        F: Fn(f64) -> String + Send + Sync + 'static,
    {
        self.formatter = Some(Arc::new(formatter));
        self
    }

    /// Installs a custom label formatter.
    pub fn set_formatter<F>(&mut self, formatter: F)
    where
        F: Fn(f64) -> String + Send + Sync + 'static,
    {
        self.formatter = Some(Arc::new(formatter));
    }

    /// Removes any custom formatter, restoring the default formatting.
    pub fn clear_formatter(&mut self) {
        self.formatter = None;
    }

    /// Formats one tick value through the formatter hook or the default formatter.
    pub fn format_label(&self, value: f64) -> String {
        match &self.formatter {
            Some(formatter) => formatter(value),
            None => format_tick_label(value),
        }
    }

    /// The centre of the round scale.
    pub fn center(&self) -> (f32, f32) {
        self.center
    }

    /// The radius of the round scale.
    pub fn radius(&self) -> f32 {
        self.radius
    }

    /// Computes tick geometry and labels over `interval`.
    ///
    /// Degenerate geometry (non-finite centre/radius, non-positive radius) or a
    /// non-finite interval yields an empty list.
    pub fn ticks(&self, interval: Interval) -> Vec<RoundTick> {
        if !self.center.0.is_finite()
            || !self.center.1.is_finite()
            || !self.radius.is_finite()
            || self.radius <= 0.0
            || !interval.min.is_finite()
            || !interval.max.is_finite()
            || !self.start_angle.is_finite()
            || !self.end_angle.is_finite()
        {
            return Vec::new();
        }
        let intervals = self.tick_count.max(1);
        let span = interval.max - interval.min;
        let inner_radius = (self.radius - self.tick_length).max(0.0);
        let label_radius = self.radius + self.label_offset;
        let mut ticks = Vec::with_capacity(intervals + 1);
        for index in 0..=intervals {
            let fraction = index as f64 / intervals as f64;
            let value = if span > 0.0 { interval.min + span * fraction } else { interval.min };
            let angle = self.start_angle + (self.end_angle - self.start_angle) * fraction;
            let cos = angle.cos();
            let sin = angle.sin();
            let outer = (
                self.center.0 + self.radius * cos as f32,
                self.center.1 + self.radius * sin as f32,
            );
            let inner = (
                self.center.0 + inner_radius * cos as f32,
                self.center.1 + inner_radius * sin as f32,
            );
            let label_pos = (
                self.center.0 + label_radius * cos as f32,
                self.center.1 + label_radius * sin as f32,
            );
            ticks.push(RoundTick {
                value,
                fraction,
                angle,
                inner,
                outer,
                label_pos,
                label: self.format_label(value),
            });
        }
        ticks
    }

    /// Draws the tick marks and labels onto `ctx`.
    pub fn draw(
        &self,
        ctx: &mut dyn ChartContext,
        interval: Interval,
        tick_color: Color,
        label_color: Color,
    ) {
        let font_size = 10.0_f32;
        for tick in self.ticks(interval) {
            ctx.draw_line(
                Point::from_f32(tick.inner.0, tick.inner.1),
                Point::from_f32(tick.outer.0, tick.outer.1),
                1.0,
                tick_color,
            );
            let width = ctx.measure_text(&tick.label, font_size);
            ctx.draw_text(
                &tick.label,
                Point::from_f32(tick.label_pos.0 - width * 0.5, tick.label_pos.1 - font_size * 0.5),
                font_size,
                label_color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;

    #[test]
    fn default_formatter_removes_trailing_zeros_and_normalises_zero() {
        assert_eq!(format_tick_label(0.0), "0");
        assert_eq!(format_tick_label(-0.0), "0");
        assert_eq!(format_tick_label(1.5), "1.5");
        assert_eq!(format_tick_label(100.0), "100");
        assert_eq!(format_tick_label(0.123456), "0.1235");
        assert_eq!(format_tick_label(2.00001), "2");
        assert_eq!(format_tick_label(f64::NAN), "NaN");
        assert_eq!(format_tick_label(f64::INFINITY), "inf");
        assert_eq!(format_tick_label(f64::NEG_INFINITY), "-inf");
    }

    #[test]
    fn axis_scale_draw_uses_formatter_hook() {
        let draw = AxisScaleDraw::new()
            .with_tick_count(4)
            .with_formatter(|value| format!("{:.1}%", value * 100.0));
        let labels = draw.tick_labels(Interval::new(0.0, 1.0));
        assert_eq!(labels.len(), 5);
        assert_eq!(labels[0].1, "0.0%");
        assert_eq!(labels[2].1, "50.0%");
        assert_eq!(labels[4].1, "100.0%");

        let mut mutable = AxisScaleDraw::new().with_tick_count(2);
        mutable.set_formatter(|value| format!("v={value}"));
        assert_eq!(mutable.format_label(3.0), "v=3");
        mutable.clear_formatter();
        assert_eq!(mutable.format_label(3.0), "3");
    }

    #[test]
    fn axis_scale_draw_handles_degenerate_and_non_finite_intervals() {
        let draw = AxisScaleDraw::new().with_tick_count(5);
        assert_eq!(draw.tick_values(Interval::new(2.0, 2.0)), vec![2.0]);
        assert!(draw.tick_values(Interval::new(f64::NAN, 1.0)).is_empty());
        assert!(draw.tick_values(Interval::new(0.0, f64::INFINITY)).is_empty());

        let reversed = draw.tick_values(Interval::new(10.0, 0.0));
        assert_eq!(reversed.first().copied(), Some(0.0));
        assert_eq!(reversed.last().copied(), Some(10.0));
        let mut tiny = AxisScaleDraw::new();
        tiny.set_tick_count(0);
        assert_eq!(tiny.tick_count(), 1);
        assert_eq!(tiny.tick_values(Interval::new(0.0, 1.0)).len(), 2);
    }

    #[test]
    fn axis_scale_draw_emits_ticks_and_labels_for_both_orientations() {
        let draw = AxisScaleDraw::new().with_tick_count(2);
        let canvas = Rect::new(10, 10, 100, 80);
        let mut horizontal = MemoryChartContext::default();
        draw.draw_axis(
            &mut horizontal,
            Interval::new(0.0, 10.0),
            canvas,
            TickAxis::Horizontal,
            Color::BLACK,
        );
        // baseline + two interior ticks + three labels
        assert!(horizontal.commands.iter().any(|c| c.starts_with("line:")));
        assert_eq!(horizontal.commands.iter().filter(|c| c.starts_with("text:")).count(), 3);

        let mut vertical = MemoryChartContext::default();
        draw.draw_axis(
            &mut vertical,
            Interval::new(0.0, 10.0),
            canvas,
            TickAxis::Vertical,
            Color::BLACK,
        );
        assert_eq!(vertical.commands.iter().filter(|c| c.starts_with("text:")).count(), 3);
        // Non-finite interval draws nothing.
        let mut empty = MemoryChartContext::default();
        draw.draw_axis(
            &mut empty,
            Interval::new(f64::NAN, 1.0),
            canvas,
            TickAxis::Horizontal,
            Color::BLACK,
        );
        assert!(empty.commands.is_empty());
    }

    #[test]
    fn round_scale_draw_computes_arc_geometry_and_labels() {
        let scale = RoundScaleDraw::new((50.0, 50.0), 40.0, 0.0, std::f64::consts::FRAC_PI_2)
            .with_tick_count(2)
            .with_tick_length(8.0)
            .with_formatter(|value| format!("{:.0}", value));
        let ticks = scale.ticks(Interval::new(0.0, 100.0));
        assert_eq!(ticks.len(), 3);
        assert_eq!(ticks[0].label, "0");
        assert_eq!(ticks[1].label, "50");
        assert_eq!(ticks[2].label, "100");
        assert!((ticks[0].outer.0 - 90.0).abs() < 1e-4);
        assert!((ticks[0].outer.1 - 50.0).abs() < 1e-4);
        assert!((ticks[2].outer.0 - 50.0).abs() < 1e-4);
        assert!((ticks[2].outer.1 - 90.0).abs() < 1e-4);
        assert!((ticks[0].inner.0 - 82.0).abs() < 1e-4);
        assert!((ticks[1].fraction - 0.5).abs() < 1e-9);
        assert!((ticks[1].angle - std::f64::consts::FRAC_PI_4).abs() < 1e-9);

        let mut ctx = MemoryChartContext::default();
        scale.draw(&mut ctx, Interval::new(0.0, 100.0), Color::BLACK, Color::rgb(20, 20, 20));
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("text:")).count(), 3);
    }

    #[test]
    fn date_axis_ticks_format_through_the_scale_draw_formatter() {
        use crate::base::{format_date_tick, DateAxis};

        // 2023-12-01 .. 2024-02-01 Unix seconds (cross-month and cross-year).
        let ticks = DateAxis::new().divide(&Interval::new(1_701_388_800.0, 1_706_745_600.0), 4);
        assert!(!ticks.is_empty());
        let draw = AxisScaleDraw::new().with_formatter(format_date_tick);
        let labels: Vec<String> = ticks.iter().map(|tick| draw.format_label(*tick)).collect();
        assert_eq!(labels, vec!["2023-12", "2024", "2024-02"]);

        // 2020-01-01 .. 2025-01-01: every year boundary prints as a four-digit year.
        let ticks = DateAxis::new().divide(&Interval::new(1_577_836_800.0, 1_735_689_600.0), 6);
        let labels: Vec<String> = ticks.iter().map(|tick| draw.format_label(*tick)).collect();
        assert!(labels.contains(&"2021".to_string()), "{labels:?}");
        assert!(labels.contains(&"2024".to_string()), "{labels:?}");
        assert!(labels.contains(&"2025".to_string()), "{labels:?}");

        // Mid-month day ticks keep the day component.
        let day = 1_706_745_600.0; // 2024-02-01
        let ticks = DateAxis::new().divide(&Interval::new(day, day + 5.0 * 86400.0), 5);
        let labels: Vec<String> = ticks.iter().map(|tick| draw.format_label(*tick)).collect();
        assert!(labels.contains(&"2024-02-02".to_string()), "{labels:?}");
        assert!(labels.contains(&"2024-02-05".to_string()), "{labels:?}");
        assert!(!draw.tick_values(Interval::new(0.0, 10.0)).is_empty());
    }

    #[test]
    fn round_scale_degenerate_inputs_are_empty() {
        let scale = RoundScaleDraw::new((0.0, 0.0), 0.0, 0.0, 1.0);
        assert!(scale.ticks(Interval::new(0.0, 1.0)).is_empty());
        let valid = RoundScaleDraw::new((0.0, 0.0), 10.0, 0.0, 1.0);
        assert!(valid.ticks(Interval::new(f64::NAN, 1.0)).is_empty());
        assert_eq!(valid.ticks(Interval::new(5.0, 5.0)).len(), valid.tick_count() + 1);
    }
}
