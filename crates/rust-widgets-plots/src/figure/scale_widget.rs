// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Standalone axis widget and read-only scale display part.
//!
//! # Mounting (W9-05, principle #21)
//!
//! [`ScaleWidget`] and [`ScaleDisplay`] are **standalone-mount components**, not implicitly woven
//! into `PlotFigure`: the host assembles them beside the plot (or mounts them through the capability
//! factory as `scale_widget` / `scale_display`), because which edge carries the scale and which
//! plot it annotates is a composition decision. `PlotFigure` therefore does not attach a scale on
//! its own. The unit tests below cover layout and drawing directly, and
//! `tests/figure_features.rs` mounts both controls through the capability factory and asserts
//! their geometry, properties and rendered SVG.

use core::cell::{Ref, RefCell};

use rust_widgets::core::{Color, Point, Rect};

use crate::base::Interval;
use crate::engine::scale_draw::AxisScaleDraw;
use crate::engine::types::ChartContext;

/// Which edge of its rectangle an axis part draws along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleSide {
    /// Left edge (vertical axis).
    #[default]
    Left,
    /// Right edge (vertical axis).
    Right,
    /// Top edge (horizontal axis).
    Top,
    /// Bottom edge (horizontal axis).
    Bottom,
}

impl ScaleSide {
    /// Whether the axis is vertical.
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// Height of the optional title band.
const TITLE_BAND: u32 = 18;

/// The inputs that decide a [`ScaleWidget`]'s tick labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScaleLabelKey {
    min_bits: u64,
    max_bits: u64,
    tick_count: usize,
}

/// Cached tick values and labels for one [`ScaleLabelKey`].
#[derive(Debug, Clone, PartialEq)]
struct ScaleLabelCache {
    key: ScaleLabelKey,
    labels: Vec<(f64, String)>,
}

/// A standalone axis part with a title, side/orientation and tick labels.
#[derive(Debug, Clone)]
pub struct ScaleWidget {
    title: String,
    side: ScaleSide,
    interval: Interval,
    tick_count: usize,
    axis_color: Color,
    label_color: Color,
    title_color: Color,
    font_size: f32,
    tick_length: f32,
    /// The tick values and labels, rebuilt only when the interval or tick count changes.
    tick_label_cache: RefCell<Option<ScaleLabelCache>>,
}

impl PartialEq for ScaleWidget {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.side == other.side
            && self.interval == other.interval
            && self.tick_count == other.tick_count
            && self.axis_color == other.axis_color
            && self.label_color == other.label_color
            && self.title_color == other.title_color
            && self.font_size == other.font_size
            && self.tick_length == other.tick_length
    }
}

impl ScaleWidget {
    /// Creates an axis part along `side` over `interval`.
    pub fn new(title: impl Into<String>, side: ScaleSide, interval: Interval) -> Self {
        Self {
            title: title.into(),
            side,
            interval,
            tick_count: 5,
            axis_color: Color::rgb(90, 90, 90),
            label_color: Color::rgb(55, 55, 55),
            title_color: Color::rgb(30, 30, 30),
            font_size: 10.0,
            tick_length: 5.0,
            tick_label_cache: RefCell::new(None),
        }
    }

    fn invalidate_tick_label_cache(&self) {
        *self.tick_label_cache.borrow_mut() = None;
    }

    /// Builder helper setting the tick count (at least one interval).
    pub fn with_tick_count(mut self, tick_count: usize) -> Self {
        self.tick_count = tick_count.max(1);
        self.invalidate_tick_label_cache();
        self
    }

    /// Builder helper setting the axis side.
    pub fn with_side(mut self, side: ScaleSide) -> Self {
        self.side = side;
        self
    }

    /// The axis title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Replaces the axis title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.invalidate_tick_label_cache();
    }

    /// The axis side.
    pub fn side(&self) -> ScaleSide {
        self.side
    }

    /// Replaces the axis side.
    pub fn set_side(&mut self, side: ScaleSide) {
        self.side = side;
        self.invalidate_tick_label_cache();
    }

    /// The scale interval.
    pub fn interval(&self) -> Interval {
        self.interval
    }

    /// Replaces the scale interval.
    pub fn set_interval(&mut self, interval: Interval) {
        self.interval = interval;
        self.invalidate_tick_label_cache();
    }

    /// The tick interval count.
    pub fn tick_count(&self) -> usize {
        self.tick_count.max(1)
    }

    /// Returns the cached tick labels, rebuilding them only when the key changes.
    fn cached_tick_labels(&self) -> Ref<'_, ScaleLabelCache> {
        let key = ScaleLabelKey {
            min_bits: self.interval.min.to_bits(),
            max_bits: self.interval.max.to_bits(),
            tick_count: self.tick_count(),
        };
        let needs_rebuild =
            self.tick_label_cache.borrow().as_ref().is_none_or(|cached| cached.key != key);
        if needs_rebuild {
            let labels =
                AxisScaleDraw::new().with_tick_count(self.tick_count).tick_labels(self.interval);
            *self.tick_label_cache.borrow_mut() = Some(ScaleLabelCache { key, labels });
        }
        Ref::map(self.tick_label_cache.borrow(), |cache| {
            cache.as_ref().expect("tick label cache is populated")
        })
    }

    /// The formatted tick labels.
    pub fn tick_labels(&self) -> Vec<(f64, String)> {
        self.cached_tick_labels().labels.clone()
    }

    /// Splits `rect` into the title band and the remaining axis area.
    pub fn layout(&self, rect: Rect) -> (Rect, Rect) {
        if self.title.is_empty() || rect.height == 0 {
            return (Rect::new(rect.x, rect.y, rect.width, 0), rect);
        }
        let band = TITLE_BAND.min(rect.height);
        let title_band = Rect::new(rect.x, rect.y, rect.width, band);
        let axis_area = Rect::new(rect.x, rect.y + band as i32, rect.width, rect.height - band);
        (title_band, axis_area)
    }

    /// Draws the title and the axis ticks/labels inside `rect`.
    pub fn draw(&self, ctx: &mut dyn ChartContext, rect: Rect) {
        let (title_band, area) = self.layout(rect);
        if !self.title.is_empty() && title_band.height > 0 {
            let line = ctx.text_line(title_band, 11.0);
            ctx.draw_text(&self.title, Point::new(rect.x + 2, line.y), 11.0, self.title_color);
        }
        if area.width == 0 || area.height == 0 || !self.interval.is_valid() {
            return;
        }
        let cached = self.cached_tick_labels();
        let labels = &cached.labels;
        if labels.is_empty() {
            return;
        }
        let left = area.x as f32;
        let top = area.y as f32;
        let right = left + area.width as f32;
        let bottom = top + area.height as f32;
        let span = self.interval.max - self.interval.min;
        match self.side {
            ScaleSide::Left | ScaleSide::Right => {
                let x = if self.side == ScaleSide::Left { left + 1.0 } else { right - 1.0 };
                let direction = if self.side == ScaleSide::Left { 1.0 } else { -1.0 };
                ctx.draw_line(
                    Point::from_f32(x, top),
                    Point::from_f32(x, bottom),
                    1.0,
                    self.axis_color,
                );
                for (value, label) in labels {
                    let value = *value;
                    let fraction = if span > 0.0 {
                        ((value - self.interval.min) / span).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let y = bottom - area.height as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(x, y),
                        Point::from_f32(x + direction * self.tick_length, y),
                        1.0,
                        self.axis_color,
                    );
                    let width = ctx.measure_text(label, self.font_size);
                    let label_x = if direction > 0.0 {
                        x + self.tick_length + 2.0
                    } else {
                        x - self.tick_length - 2.0 - width
                    };
                    ctx.draw_text(
                        label,
                        Point::from_f32(label_x, y - self.font_size * 0.5),
                        self.font_size,
                        self.label_color,
                    );
                }
            }
            ScaleSide::Top | ScaleSide::Bottom => {
                let y = if self.side == ScaleSide::Top { top + 1.0 } else { bottom - 1.0 };
                let direction = if self.side == ScaleSide::Top { 1.0 } else { -1.0 };
                ctx.draw_line(
                    Point::from_f32(left, y),
                    Point::from_f32(right, y),
                    1.0,
                    self.axis_color,
                );
                for (value, label) in labels {
                    let value = *value;
                    let fraction = if span > 0.0 {
                        ((value - self.interval.min) / span).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let x = left + area.width as f32 * fraction as f32;
                    ctx.draw_line(
                        Point::from_f32(x, y),
                        Point::from_f32(x, y + direction * self.tick_length),
                        1.0,
                        self.axis_color,
                    );
                    let width = ctx.measure_text(label, self.font_size);
                    let label_y = if direction > 0.0 {
                        y + self.tick_length + 1.0
                    } else {
                        y - self.tick_length - self.font_size * 1.2
                    };
                    ctx.draw_text(
                        label,
                        Point::from_f32(x - width * 0.5, label_y),
                        self.font_size,
                        self.label_color,
                    );
                }
            }
        }
    }
}

/// A read-only scale display part: ticks, labels and title without interaction.
#[derive(Debug, Clone, PartialEq)]
pub struct ScaleDisplay {
    widget: ScaleWidget,
}

impl ScaleDisplay {
    /// Creates a read-only scale display from title, side and interval.
    pub fn new(title: impl Into<String>, side: ScaleSide, interval: Interval) -> Self {
        Self { widget: ScaleWidget::new(title, side, interval) }
    }

    /// Always `true`: this part has no interactive editing semantics.
    pub fn is_read_only(&self) -> bool {
        true
    }

    /// The wrapped scale geometry.
    pub fn widget(&self) -> &ScaleWidget {
        &self.widget
    }

    /// The axis title.
    pub fn title(&self) -> &str {
        self.widget.title()
    }

    /// The axis side.
    pub fn side(&self) -> ScaleSide {
        self.widget.side()
    }

    /// The scale interval.
    pub fn interval(&self) -> Interval {
        self.widget.interval()
    }

    /// Splits `rect` into title band and visible tick area.
    pub fn layout(&self, rect: Rect) -> (Rect, Rect) {
        self.widget.layout(rect)
    }

    /// The formatted tick labels.
    pub fn tick_labels(&self) -> Vec<(f64, String)> {
        self.widget.tick_labels()
    }

    /// Draws the read-only scale.
    pub fn draw(&self, ctx: &mut dyn ChartContext, rect: Rect) {
        self.widget.draw(ctx, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};

    #[test]
    fn title_and_side_layout_positions_ticks_per_edge() {
        for side in [ScaleSide::Left, ScaleSide::Right, ScaleSide::Top, ScaleSide::Bottom] {
            let widget =
                ScaleWidget::new("Value", side, Interval::new(0.0, 10.0)).with_tick_count(2);
            assert_eq!(widget.title(), "Value");
            assert_eq!(widget.side(), side);
            assert_eq!(widget.tick_count(), 2);
            assert_eq!(widget.tick_labels().len(), 3);
            let (title, area) = widget.layout(Rect::new(0, 0, 120, 100));
            assert_eq!(title, Rect::new(0, 0, 120, 18));
            assert_eq!(area, Rect::new(0, 18, 120, 82));
            let mut ctx = MemoryChartContext::default();
            widget.draw(&mut ctx, Rect::new(0, 0, 120, 100));
            let lines = ctx.commands.iter().filter(|c| c.starts_with("line:")).count();
            let texts = ctx.commands.iter().filter(|c| c.starts_with("text:")).count();
            assert_eq!(lines, 4, "{side:?}: axis line + 3 ticks");
            assert_eq!(texts, 4, "{side:?}: title + 3 labels");
            match side {
                ScaleSide::Left | ScaleSide::Right => {
                    let axis_line =
                        ctx.commands.iter().find(|c| c.starts_with("line:")).expect("axis line");
                    let expected_x = if side == ScaleSide::Left { "1" } else { "119" };
                    assert!(axis_line.contains(&format!("line:{expected_x},")), "{axis_line}");
                }
                ScaleSide::Top | ScaleSide::Bottom => {
                    let axis_line =
                        ctx.commands.iter().find(|c| c.starts_with("line:")).expect("axis line");
                    let expected_y = if side == ScaleSide::Top { "19" } else { "99" };
                    assert!(
                        axis_line.starts_with(&format!("line:0,{expected_y}->")),
                        "{axis_line}"
                    );
                }
            }
        }
        // No title leaves the full rect as the axis area.
        let untitled = ScaleWidget::new("", ScaleSide::Bottom, Interval::new(0.0, 1.0));
        let (title, area) = untitled.layout(Rect::new(0, 0, 80, 40));
        assert_eq!(title.height, 0);
        assert_eq!(area, Rect::new(0, 0, 80, 40));
    }

    #[test]
    fn scale_widget_snapshot_and_degenerate_interval() {
        let widget = ScaleWidget::new("Temperature", ScaleSide::Left, Interval::new(0.0, 100.0))
            .with_tick_count(4);
        let mut svg = SvgChartContext::new(140, 120);
        widget.draw(&mut svg, Rect::new(0, 0, 140, 120));
        let output = svg.to_svg_string();
        assert!(output.contains("Temperature"));
        assert!(output.contains("100"));

        let invalid = ScaleWidget::new("bad", ScaleSide::Top, Interval::empty());
        let mut ctx = MemoryChartContext::default();
        invalid.draw(&mut ctx, Rect::new(0, 0, 100, 100));
        assert_eq!(ctx.commands.len(), 1, "only the title is drawn");
    }

    #[test]
    fn scale_display_is_read_only_and_delegates_drawing() {
        let display = ScaleDisplay::new("Read only", ScaleSide::Bottom, Interval::new(0.0, 5.0));
        assert!(display.is_read_only());
        assert_eq!(display.title(), "Read only");
        assert_eq!(display.side(), ScaleSide::Bottom);
        assert_eq!(display.interval(), Interval::new(0.0, 5.0));
        assert_eq!(display.tick_labels().len(), 6);
        let (title, area) = display.layout(Rect::new(0, 0, 100, 80));
        assert_eq!(title.height, 18);
        assert_eq!(area.height, 62);
        let mut ctx = MemoryChartContext::default();
        display.draw(&mut ctx, Rect::new(0, 0, 100, 80));
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:Read only@")));
        let mut svg = SvgChartContext::new(100, 80);
        display.draw(&mut svg, Rect::new(0, 0, 100, 80));
        assert!(svg.to_svg_string().contains("Read only"));
    }
}
