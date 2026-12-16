// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Bullet chart item: a KPI measure against a target and qualitative ranges.

use rust_widgets::core::{Color, Point, Rect};

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::util::DirtyFlag;

/// One qualitative range band ending at `end` (from the previous band's end or
/// the chart minimum to this value).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BulletRange {
    /// Upper bound of the band in chart value units.
    pub end: f64,
    /// Fill colour of the band.
    pub color: Color,
}

impl BulletRange {
    /// Creates a range band ending at `end` with `color`.
    pub fn new(end: f64, color: Color) -> Self {
        Self { end, color }
    }
}

/// A horizontal bullet chart drawn across the mapper canvas.
///
/// The bullet chart is a layout-level KPI figure rather than a data-space item:
/// its scale is defined by [`Self::minimum`] / [`Self::maximum`], and it draws
/// inside whatever canvas the mapper provides. It does not report a data
/// bounding rectangle so it cannot force the surrounding plot's axes to rescale.
pub struct BulletChartItem {
    title: String,
    visible: bool,
    value: f64,
    minimum: f64,
    maximum: f64,
    target: Option<f64>,
    ranges: Vec<BulletRange>,
    bar_color: Color,
    target_color: Color,
    band_fraction: f32,
    dirty: DirtyFlag,
}

impl BulletChartItem {
    /// Creates a bullet chart for `value` over `[minimum, maximum]`.
    ///
    /// Non-finite bounds or a non-positive span fall back to `[0.0, 1.0]`.
    pub fn new(title: impl Into<String>, value: f64, minimum: f64, maximum: f64) -> Self {
        let (minimum, maximum) = if minimum.is_finite() && maximum.is_finite() && maximum > minimum
        {
            (minimum, maximum)
        } else {
            (0.0, 1.0)
        };
        Self {
            title: title.into(),
            visible: true,
            value: if value.is_finite() { value } else { minimum },
            minimum,
            maximum,
            target: None,
            ranges: Vec::new(),
            bar_color: Color::rgb(31, 119, 180),
            target_color: Color::rgb(214, 39, 40),
            band_fraction: 0.5,
            dirty: DirtyFlag::new(),
        }
    }

    /// The measured value.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// Replaces the measured value; non-finite values are ignored.
    pub fn set_value(&mut self, value: f64) {
        if value.is_finite() {
            self.value = value;
            self.dirty.mark();
        }
    }

    /// The lower bound of the bullet scale.
    pub fn minimum(&self) -> f64 {
        self.minimum
    }

    /// The upper bound of the bullet scale.
    pub fn maximum(&self) -> f64 {
        self.maximum
    }

    /// Sets the scale bounds, refusing non-finite or non-positive spans.
    pub fn set_bounds(&mut self, minimum: f64, maximum: f64) -> bool {
        if minimum.is_finite() && maximum.is_finite() && maximum > minimum {
            self.minimum = minimum;
            self.maximum = maximum;
            self.dirty.mark();
            true
        } else {
            false
        }
    }

    /// The target marker value, when set.
    pub fn target(&self) -> Option<f64> {
        self.target
    }

    /// Sets or clears the target marker.
    pub fn set_target(&mut self, target: Option<f64>) {
        self.target = target.filter(|value| value.is_finite());
        self.dirty.mark();
    }

    /// Builder helper setting the target marker.
    pub fn with_target(mut self, target: f64) -> Self {
        self.set_target(Some(target));
        self
    }

    /// The qualitative range bands.
    pub fn ranges(&self) -> &[BulletRange] {
        &self.ranges
    }

    /// Replaces the range bands; non-finite ends are dropped and the list is ordered by end.
    pub fn set_ranges(&mut self, ranges: Vec<BulletRange>) {
        let mut ranges: Vec<BulletRange> =
            ranges.into_iter().filter(|range| range.end.is_finite()).collect();
        ranges.sort_by(|a, b| a.end.total_cmp(&b.end));
        self.ranges = ranges;
        self.dirty.mark();
    }

    /// Builder helper replacing the range bands.
    pub fn with_ranges(mut self, ranges: Vec<BulletRange>) -> Self {
        self.set_ranges(ranges);
        self
    }

    /// Sets the measure bar colour.
    pub fn set_color(&mut self, color: Color) {
        self.bar_color = color;
        self.dirty.mark();
    }

    /// Builder helper setting the measure bar colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Sets the target marker colour.
    pub fn set_target_color(&mut self, color: Color) {
        self.target_color = color;
        self.dirty.mark();
    }

    /// Builder helper setting the target marker colour.
    pub fn with_target_color(mut self, color: Color) -> Self {
        self.set_target_color(color);
        self
    }

    /// Sets the background band height as a fraction of the canvas height (`0.1..=0.9`).
    pub fn set_band_fraction(&mut self, fraction: f32) {
        self.band_fraction = if fraction.is_finite() { fraction.clamp(0.1, 0.9) } else { 0.5 };
        self.dirty.mark();
    }

    /// Builder helper setting the band height fraction.
    pub fn with_band_fraction(mut self, fraction: f32) -> Self {
        self.set_band_fraction(fraction);
        self
    }

    fn fraction(&self, value: f64) -> f32 {
        let span = self.maximum - self.minimum;
        if !span.is_finite() || span <= 0.0 {
            return 0.0;
        }
        ((value - self.minimum) / span).clamp(0.0, 1.0) as f32
    }

    fn band_rect(&self, canvas: Rect) -> Option<(f32, f32, f32, f32)> {
        if canvas.width == 0 || canvas.height == 0 {
            return None;
        }
        let left = canvas.x as f32 + 2.0;
        let right = (canvas.x + canvas.width as i32) as f32 - 2.0;
        if right <= left {
            return None;
        }
        let height = (canvas.height as f32 * self.band_fraction).max(2.0);
        let top = canvas.y as f32 + (canvas.height as f32 - height) * 0.5;
        Some((left, top, right, top + height))
    }
}

impl PlotItem for BulletChartItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.dirty.mark();
    }

    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let Some((left, top, right, bottom)) = self.band_rect(mapper.canvas()) else {
            self.dirty.clear();
            return;
        };
        let x_of = |fraction: f32| left + (right - left) * fraction;
        let height = bottom - top;

        let mut previous = self.minimum;
        for range in &self.ranges {
            let end = range.end.clamp(self.minimum, self.maximum);
            if end <= previous {
                continue;
            }
            let x0 = x_of(self.fraction(previous)).round() as i32;
            let x1 = x_of(self.fraction(end)).round() as i32;
            let width = (x1 - x0).max(1) as u32;
            ctx.draw_rect(
                Rect::new(x0, top.round() as i32, width, height.round() as u32),
                range.color,
            );
            previous = end;
        }

        let value_fraction = self.fraction(self.value);
        if value_fraction > 0.0 {
            let x0 = left;
            let x1 = x_of(value_fraction);
            let bar_height = (height * 0.42).max(2.0);
            let bar_top = top + (height - bar_height) * 0.5;
            let rect_width = (x1 - x0).ceil().max(1.0) as u32;
            ctx.draw_rect(
                Rect::new(
                    x0.round() as i32,
                    bar_top.round() as i32,
                    rect_width,
                    bar_height.round() as u32,
                ),
                self.bar_color,
            );
        }

        if let Some(target) = self.target {
            let x = x_of(self.fraction(target));
            let marker_top = (top - 3.0).max(mapper.canvas().y as f32);
            let marker_bottom =
                (bottom + 3.0).min((mapper.canvas().y + mapper.canvas().height as i32) as f32);
            ctx.draw_line(
                Point::from_f32(x, marker_top),
                Point::from_f32(x, marker_bottom),
                2.0,
                self.target_color,
            );
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::MemoryChartContext;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 200, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn bullet_draws_ranges_measure_and_target() {
        let ranges = vec![
            BulletRange::new(50.0, Color::rgb(255, 0, 0)),
            BulletRange::new(80.0, Color::rgb(255, 255, 0)),
            BulletRange::new(100.0, Color::rgb(0, 200, 0)),
        ];
        let item = BulletChartItem::new("kpi", 65.0, 0.0, 100.0)
            .with_ranges(ranges)
            .with_target(80.0)
            .with_band_fraction(0.5);
        assert_eq!(item.value(), 65.0);
        assert_eq!(item.minimum(), 0.0);
        assert_eq!(item.maximum(), 100.0);
        assert_eq!(item.target(), Some(80.0));
        assert_eq!(item.ranges().len(), 3);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        // three range bands + one measure bar + one target line
        assert_eq!(ctx.commands.len(), 5);
        assert!(ctx.commands[0].starts_with("rect:2,"));
        assert!(ctx.commands[3].starts_with("rect:2,"));
        assert!(ctx.commands[4].starts_with("line:"));
        assert!(!item.dirty_notify());

        // Unsorted ranges are put in order, and out-of-range values are clamped.
        let mut item = item;
        item.set_ranges(vec![
            BulletRange::new(80.0, Color::GREEN),
            BulletRange::new(50.0, Color::RED),
            BulletRange::new(f64::NAN, Color::BLUE),
        ]);
        assert_eq!(item.ranges()[0].end, 50.0);
        assert_eq!(item.ranges()[1].end, 80.0);
        assert!(!item.set_bounds(10.0, 10.0));
        assert!(!item.set_bounds(f64::NAN, 10.0));
        assert!(item.set_bounds(-50.0, 150.0));
        item.set_value(f64::NAN);
        assert_eq!(item.value(), 65.0);
        item.set_target(Some(f64::INFINITY));
        assert_eq!(item.target(), None);
        item.set_color(Color::BLACK);
        item.set_target_color(Color::BLUE);
        item.set_band_fraction(f32::NAN);
        assert!((item.band_fraction - 0.5).abs() < 1e-6);
        item.set_visible(false);
        assert!(!item.is_visible());
    }

    #[test]
    fn degenerate_canvas_and_empty_ranges_draw_nothing_or_just_the_bar() {
        let item = BulletChartItem::new("empty", 0.0, 0.0, 100.0);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());

        let zero = PointMapper::new(
            Rect::new(0, 0, 0, 0),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        );
        let mut ctx = MemoryChartContext::default();
        item.draw(&zero, &mut ctx);
        assert!(ctx.commands.is_empty());
        assert_eq!(item.legend_label(), Some("empty"));
        let unnamed = BulletChartItem::new("", 1.0, 0.0, 2.0);
        assert_eq!(unnamed.legend_label(), None);
        let fallback = BulletChartItem::new("fallback", 0.5, 1.0, 1.0);
        assert_eq!((fallback.minimum(), fallback.maximum()), (0.0, 1.0));
    }
}
