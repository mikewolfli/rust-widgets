// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Tick label formatting and scale drawing helpers.
//!
//! [`AxisScaleDraw`] draws linear, logarithmic or calendar axis ticks and
//! labels through a [`ChartContext`] and accepts a formatter hook. [`RoundScaleDraw`] computes the
//! tick geometry of a circular (dial/gauge style) scale using the same formatter
//! protocol.

use core::cell::{Ref, RefCell};
use std::sync::Arc;

use rust_widgets::core::{Color, Point, Rect};

use crate::base::scale::DateInterval;
use crate::base::{format_date_tick, DateAxis, Interval};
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

/// How an axis maps and labels its tick values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisKind {
    /// Evenly spaced linear ticks (default).
    #[default]
    Linear,
    /// Logarithmic tick spacing over a strictly positive interval.
    Log,
    /// Calendar ticks with date-formatted labels.
    Date,
}

/// The inputs that decide an [`AxisScaleDraw`]'s label list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AxisLabelKey {
    min_bits: u64,
    max_bits: u64,
    tick_count: usize,
    axis_kind: AxisKind,
    interval_hint: DateInterval,
    nice_ticks: bool,
    /// Identity of the installed formatter, or `None` for the default formatter.
    formatter: Option<usize>,
}

/// Cached tick values and labels for one [`AxisLabelKey`].
#[derive(Debug, Clone, PartialEq)]
struct AxisLabelCache {
    key: AxisLabelKey,
    labels: Vec<(f64, String)>,
}

/// Axis tick and label renderer with a formatter hook.
#[derive(Clone)]
pub struct AxisScaleDraw {
    tick_count: usize,
    formatter: Option<LabelFormatter>,
    axis_kind: AxisKind,
    interval_hint: DateInterval,
    nice_ticks: bool,
    /// The tick values and labels, rebuilt only when the key changes.
    tick_label_cache: RefCell<Option<AxisLabelCache>>,
}

impl Default for AxisScaleDraw {
    fn default() -> Self {
        Self::new()
    }
}

impl AxisScaleDraw {
    /// Creates a scale drawing helper with five tick intervals and default formatting.
    pub fn new() -> Self {
        Self {
            tick_count: 5,
            formatter: None,
            axis_kind: AxisKind::Linear,
            interval_hint: DateInterval::Auto,
            nice_ticks: false,
            tick_label_cache: RefCell::new(None),
        }
    }

    fn invalidate_tick_label_cache(&self) {
        *self.tick_label_cache.borrow_mut() = None;
    }

    /// Builder helper selecting the axis kind.
    pub fn with_axis_kind(mut self, axis_kind: AxisKind) -> Self {
        self.axis_kind = axis_kind;
        self.invalidate_tick_label_cache();
        self
    }

    /// Selects the axis kind.
    pub fn set_axis_kind(&mut self, axis_kind: AxisKind) {
        self.axis_kind = axis_kind;
        self.invalidate_tick_label_cache();
    }

    /// The selected axis kind.
    pub fn axis_kind(&self) -> AxisKind {
        self.axis_kind
    }

    /// Builder helper selecting the calendar interval hint for date axes.
    pub fn with_interval_hint(mut self, interval_hint: DateInterval) -> Self {
        self.interval_hint = interval_hint;
        self.invalidate_tick_label_cache();
        self
    }

    /// Selects the calendar interval hint for date axes.
    pub fn set_interval_hint(&mut self, interval_hint: DateInterval) {
        self.interval_hint = interval_hint;
        self.invalidate_tick_label_cache();
    }

    /// The selected calendar interval hint for date axes.
    pub fn interval_hint(&self) -> DateInterval {
        self.interval_hint
    }

    /// Sets the number of tick intervals (at least one).
    pub fn with_tick_count(mut self, tick_count: usize) -> Self {
        self.tick_count = tick_count.max(1);
        self.invalidate_tick_label_cache();
        self
    }

    /// Sets the number of tick intervals (at least one).
    pub fn set_tick_count(&mut self, tick_count: usize) {
        self.tick_count = tick_count.max(1);
        self.invalidate_tick_label_cache();
    }

    /// The number of tick intervals.
    pub fn tick_count(&self) -> usize {
        self.tick_count.max(1)
    }

    /// Builder helper selecting 1-2-5 rounded major ticks (classic gallery style).
    pub fn with_nice_ticks(mut self, nice_ticks: bool) -> Self {
        self.nice_ticks = nice_ticks;
        self.invalidate_tick_label_cache();
        self
    }

    /// Enables or disables 1-2-5 rounded major ticks.
    pub fn set_nice_ticks(&mut self, nice_ticks: bool) {
        self.nice_ticks = nice_ticks;
        self.invalidate_tick_label_cache();
    }

    /// Whether major ticks round to a 1-2-5 step.
    pub fn nice_ticks(&self) -> bool {
        self.nice_ticks
    }

    /// Installs a custom label formatter.
    pub fn with_formatter<F>(mut self, formatter: F) -> Self
    where
        F: Fn(f64) -> String + Send + Sync + 'static,
    {
        self.formatter = Some(Arc::new(formatter));
        self.invalidate_tick_label_cache();
        self
    }

    /// Installs a custom label formatter.
    pub fn set_formatter<F>(&mut self, formatter: F)
    where
        F: Fn(f64) -> String + Send + Sync + 'static,
    {
        self.formatter = Some(Arc::new(formatter));
        self.invalidate_tick_label_cache();
    }

    /// Removes any custom formatter, restoring the default formatting.
    pub fn clear_formatter(&mut self) {
        self.formatter = None;
        self.invalidate_tick_label_cache();
    }

    /// Formats one tick value through the formatter hook or the axis-kind default.
    pub fn format_label(&self, value: f64) -> String {
        match &self.formatter {
            Some(formatter) => formatter(value),
            None => match self.axis_kind {
                AxisKind::Date => format_date_tick(value),
                AxisKind::Linear | AxisKind::Log => format_tick_label(value),
            },
        }
    }

    /// The tick values over `interval` for the selected axis kind.
    ///
    /// Non-finite intervals produce no ticks; a degenerate interval produces a
    /// single tick at its value. Log axes require a strictly positive interval
    /// and Date axes use calendar divisions.
    pub fn tick_values(&self, interval: Interval) -> Vec<f64> {
        if !interval.min.is_finite() || !interval.max.is_finite() {
            return Vec::new();
        }
        if interval.max <= interval.min {
            return vec![interval.min];
        }
        let intervals = self.tick_count.max(1);
        match self.axis_kind {
            AxisKind::Linear if self.nice_ticks => nice_linear_ticks(interval, intervals),
            AxisKind::Linear => {
                let span = interval.max - interval.min;
                (0..=intervals)
                    .map(|index| interval.min + span * (index as f64 / intervals as f64))
                    .collect()
            }
            AxisKind::Log => {
                if interval.min <= 0.0 {
                    return Vec::new();
                }
                let log_min = interval.min.log10();
                let log_max = interval.max.log10();
                (0..=intervals)
                    .map(|index| {
                        10.0_f64
                            .powf(log_min + (log_max - log_min) * index as f64 / intervals as f64)
                    })
                    .collect()
            }
            AxisKind::Date => {
                let ticks = DateAxis::new()
                    .with_interval_hint(self.interval_hint)
                    .divide(&interval, intervals);
                if ticks.is_empty() {
                    vec![interval.min, interval.max]
                } else {
                    ticks
                }
            }
        }
    }

    /// Returns the cached tick labels for `interval`, rebuilding them only when the key changes.
    fn cached_tick_labels(&self, interval: Interval) -> Ref<'_, AxisLabelCache> {
        let key = AxisLabelKey {
            min_bits: interval.min.to_bits(),
            max_bits: interval.max.to_bits(),
            tick_count: self.tick_count(),
            axis_kind: self.axis_kind,
            interval_hint: self.interval_hint,
            nice_ticks: self.nice_ticks,
            formatter: self.formatter.as_ref().map(|f| Arc::as_ptr(f) as *const () as usize),
        };
        let needs_rebuild =
            self.tick_label_cache.borrow().as_ref().is_none_or(|cached| cached.key != key);
        if needs_rebuild {
            let labels = self
                .tick_values(interval)
                .into_iter()
                .map(|value| (value, self.format_label(value)))
                .collect();
            *self.tick_label_cache.borrow_mut() = Some(AxisLabelCache { key, labels });
        }
        Ref::map(self.tick_label_cache.borrow(), |cache| {
            cache.as_ref().expect("tick label cache is populated")
        })
    }

    /// Tick values paired with their formatted labels.
    pub fn tick_labels(&self, interval: Interval) -> Vec<(f64, String)> {
        self.cached_tick_labels(interval).labels.clone()
    }

    /// Visits each cached tick value and label without allocating or cloning.
    ///
    /// The callback receives every `(value, label)` pair from the same cache
    /// [`Self::draw_axis`] paints, so a caller that draws gridlines or helper
    /// marks alongside an axis computes the tick list once per configuration
    /// rather than once per consumer.
    pub(crate) fn for_each_tick(&self, interval: Interval, mut visit: impl FnMut(f64, &str)) {
        let cached = self.cached_tick_labels(interval);
        for (value, label) in &cached.labels {
            visit(*value, label);
        }
    }

    /// The normalised `0.0..=1.0` canvas fraction of one tick value for the
    /// selected axis kind.
    fn tick_fraction(&self, interval: Interval, value: f64) -> f64 {
        match self.axis_kind {
            AxisKind::Log => {
                if interval.min <= 0.0 || interval.max <= 0.0 || value <= 0.0 {
                    return 0.5;
                }
                let min = interval.min.log10();
                let max = interval.max.log10();
                let span = max - min;
                if span > 0.0 {
                    ((value.log10() - min) / span).clamp(0.0, 1.0)
                } else {
                    0.5
                }
            }
            AxisKind::Linear | AxisKind::Date => {
                let span = interval.max - interval.min;
                if span > 0.0 {
                    ((value - interval.min) / span).clamp(0.0, 1.0)
                } else {
                    0.5
                }
            }
        }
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
        let cached = self.cached_tick_labels(interval);
        let labels = &cached.labels;
        if labels.is_empty() {
            return;
        }
        let font_size = 10.0_f32;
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
                for (value, _) in self.minor_tick_values(interval) {
                    let fraction = self.tick_fraction(interval, value);
                    let x = left + canvas.width as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(x, baseline as f32),
                        Point::from_f32(x, baseline as f32 + 2.5),
                        1.0,
                        color,
                    );
                }
                for (value, label) in labels {
                    let value = *value;
                    let fraction = self.tick_fraction(interval, value);
                    let x = left + canvas.width as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(x, baseline as f32),
                        Point::from_f32(x, baseline as f32 + 4.0),
                        1.0,
                        color,
                    );
                    let width = ctx.measure_text(label, font_size);
                    ctx.draw_text(
                        label,
                        Point::from_f32(x - width * 0.5, baseline as f32 + 6.0),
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
                for (value, _) in self.minor_tick_values(interval) {
                    let fraction = self.tick_fraction(interval, value);
                    let y = bottom - canvas.height as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(baseline as f32 - 2.5, y),
                        Point::from_f32(baseline as f32, y),
                        1.0,
                        color,
                    );
                }
                for (value, label) in labels {
                    let value = *value;
                    let fraction = self.tick_fraction(interval, value);
                    let y = bottom - canvas.height as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(baseline as f32 - 4.0, y),
                        Point::from_f32(baseline as f32, y),
                        1.0,
                        color,
                    );
                    let width = ctx.measure_text(label, font_size);
                    ctx.draw_text(
                        label,
                        Point::from_f32(baseline as f32 - 6.0 - width, y - font_size * 0.5),
                        font_size,
                        color,
                    );
                }
            }
        }
    }

    /// Minor tick values between the major ticks (not drawn for log or date axes).
    pub fn minor_tick_values(&self, interval: Interval) -> Vec<(f64, String)> {
        if self.axis_kind != AxisKind::Linear {
            return Vec::new();
        }
        let cached = self.cached_tick_labels(interval);
        if cached.labels.len() < 2 {
            return Vec::new();
        }
        let step = cached.labels[1].0 - cached.labels[0].0;
        let Some(minor_step) = minor_tick_step(step) else {
            return Vec::new();
        };
        let mut minor = Vec::new();
        for pair in cached.labels.windows(2) {
            let (start, end) = (pair[0].0, pair[1].0);
            let mut value = start + minor_step;
            let mut guard = 0usize;
            while value < end - minor_step * 1e-6 && guard < 64 {
                minor.push((value, String::new()));
                value += minor_step;
                guard += 1;
            }
        }
        minor
    }
}

/// Computes a 1-2-5 major tick step for a span and target interval count.
fn nice_linear_step(span: f64, target_intervals: usize) -> f64 {
    if !span.is_finite() || span <= 0.0 {
        return 1.0;
    }
    let target = target_intervals.max(1) as f64;
    let raw = span / target;
    let magnitude = 10.0_f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let nice = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * magnitude
}

/// Major ticks snapped to a 1-2-5 step inside `interval`.
fn nice_linear_ticks(interval: Interval, target_intervals: usize) -> Vec<f64> {
    let step = nice_linear_step(interval.max - interval.min, target_intervals);
    let first = (interval.min / step - 1e-9).ceil() * step;
    let mut values = Vec::new();
    let mut value = first;
    while value <= interval.max + step * 1e-9 && values.len() < 256 {
        let cleaned = if value.abs() < step * 1e-9 { 0.0 } else { value };
        values.push(cleaned);
        value += step;
    }
    if values.is_empty() {
        values.push(interval.min);
    }
    values
}

/// Subdivision step for minor ticks: half a 2-step, a fifth of a 1- or 5-step.
pub fn minor_tick_step(step: f64) -> Option<f64> {
    if !step.is_finite() || step <= 0.0 {
        return None;
    }
    let magnitude = 10.0_f64.powf(step.log10().floor());
    let mantissa = step / magnitude;
    let subdivisions = if mantissa < 1.5 {
        5.0
    } else if mantissa < 3.5 {
        2.0
    } else {
        5.0
    };
    let minor = step / subdivisions;
    (minor.is_finite() && minor > 0.0).then_some(minor)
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
    fn axis_scale_draw_date_interval_hint_aligns_and_invalidates_cache() {
        use crate::base::scale::DateInterval;

        // 2024-01-03 .. 2024-01-13 (10 days): Auto chooses weekly ticks.
        let interval = Interval::new(1_704_240_000.0, 1_705_104_000.0);
        let mut draw = AxisScaleDraw::new().with_axis_kind(AxisKind::Date).with_tick_count(10);
        assert_eq!(draw.interval_hint(), DateInterval::Auto);
        let auto_labels = draw.tick_labels(interval);
        assert_eq!(auto_labels.len(), 1);
        assert_eq!(auto_labels[0].1, "2024-01-08");

        draw.set_interval_hint(DateInterval::Day);
        assert_eq!(draw.interval_hint(), DateInterval::Day);
        let day_labels = draw.tick_labels(interval);
        assert_eq!(day_labels.len(), 11);
        assert_eq!(day_labels[0].1, "2024-01-03");
        assert_eq!(day_labels[10].1, "2024-01-13");

        let weekly = AxisScaleDraw::new()
            .with_axis_kind(AxisKind::Date)
            .with_tick_count(10)
            .with_interval_hint(DateInterval::Week);
        assert_eq!(weekly.interval_hint(), DateInterval::Week);
        assert_eq!(weekly.tick_labels(interval), auto_labels);

        draw.set_interval_hint(DateInterval::Month);
        let month_labels = draw.tick_labels(interval);
        assert_eq!(month_labels.len(), 2);
        assert_eq!(month_labels[0].1, "2024-01-03");
        assert_eq!(month_labels[1].1, "2024-01-13");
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
