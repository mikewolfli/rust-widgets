// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Color bar item: a colour-map legend strip with ticks and labels.

use rust_widgets::core::{Color, Point, Rect};

use crate::base::{ColorMap, ColorMapPreset, Interval};
use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::scale_draw::format_tick_label;
use crate::engine::types::ChartContext;

use super::util::pixel_rect;

/// Orientation of a [`ColorBarItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorBarOrientation {
    /// Colour varies vertically.
    #[default]
    Vertical,
    /// Colour varies horizontally.
    Horizontal,
}

/// Which canvas edge the colour bar occupies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorBarPosition {
    /// Right edge (vertical orientation default).
    #[default]
    Right,
    /// Left edge.
    Left,
    /// Top edge (horizontal orientation default).
    Top,
    /// Bottom edge.
    Bottom,
}

/// A colour-map legend strip drawn along one edge of the mapper canvas.
pub struct ColorBarItem {
    title: String,
    visible: bool,
    color_map: Box<dyn ColorMap>,
    range: Interval,
    orientation: ColorBarOrientation,
    position: ColorBarPosition,
    thickness: f32,
    margin: f32,
    tick_count: usize,
    show_labels: bool,
    border_color: Color,
    text_color: Color,
}

impl ColorBarItem {
    /// Creates a vertical right-edge colour bar for `range` and `color_map`.
    ///
    /// A degenerate or non-finite range falls back to `0..=1`.
    pub fn new(title: impl Into<String>, color_map: Box<dyn ColorMap>, range: Interval) -> Self {
        let range = if range.min.is_finite() && range.max.is_finite() && range.max > range.min {
            range
        } else {
            Interval::new(0.0, 1.0)
        };
        Self {
            title: title.into(),
            visible: true,
            color_map,
            range,
            orientation: ColorBarOrientation::Vertical,
            position: ColorBarPosition::Right,
            thickness: 12.0,
            margin: 4.0,
            tick_count: 4,
            show_labels: true,
            border_color: Color::rgb(90, 90, 90),
            text_color: Color::rgb(40, 40, 40),
        }
    }

    /// Creates a colour bar from a preset colour map.
    pub fn from_preset(title: impl Into<String>, preset: ColorMapPreset, range: Interval) -> Self {
        Self::new(title, Box::new(preset.linear()), range)
    }

    /// The colour map.
    pub fn color_map(&self) -> &dyn ColorMap {
        self.color_map.as_ref()
    }

    /// Replaces the colour map.
    pub fn set_color_map(&mut self, color_map: Box<dyn ColorMap>) {
        self.color_map = color_map;
    }

    /// The mapped value range.
    pub fn range(&self) -> Interval {
        self.range
    }

    /// Sets the mapped range; non-finite or non-positive spans are ignored.
    pub fn set_range(&mut self, range: Interval) -> bool {
        if range.min.is_finite() && range.max.is_finite() && range.max > range.min {
            self.range = range;
            true
        } else {
            false
        }
    }

    /// Builder helper setting the range.
    pub fn with_range(mut self, range: Interval) -> Self {
        let _ = self.set_range(range);
        self
    }

    /// The orientation.
    pub fn orientation(&self) -> ColorBarOrientation {
        self.orientation
    }

    /// Sets the orientation and resets the position to its matching default edge.
    pub fn set_orientation(&mut self, orientation: ColorBarOrientation) {
        self.orientation = orientation;
        self.position = match orientation {
            ColorBarOrientation::Vertical => ColorBarPosition::Right,
            ColorBarOrientation::Horizontal => ColorBarPosition::Bottom,
        };
    }

    /// Builder helper setting the orientation.
    pub fn with_orientation(mut self, orientation: ColorBarOrientation) -> Self {
        self.set_orientation(orientation);
        self
    }

    /// The canvas edge the bar sits on.
    pub fn position(&self) -> ColorBarPosition {
        self.position
    }

    /// Sets the canvas edge the bar sits on.
    pub fn set_position(&mut self, position: ColorBarPosition) {
        self.position = position;
    }

    /// Builder helper setting the position.
    pub fn with_position(mut self, position: ColorBarPosition) -> Self {
        self.set_position(position);
        self
    }

    /// Sets the bar thickness in pixels.
    pub fn set_thickness(&mut self, thickness: f32) {
        self.thickness = if thickness.is_finite() { thickness.max(2.0) } else { 12.0 };
    }

    /// Builder helper setting the thickness.
    pub fn with_thickness(mut self, thickness: f32) -> Self {
        self.set_thickness(thickness);
        self
    }

    /// Sets the number of tick intervals.
    pub fn set_tick_count(&mut self, count: usize) {
        self.tick_count = count.max(1);
    }

    /// Builder helper setting the tick count.
    pub fn with_tick_count(mut self, count: usize) -> Self {
        self.set_tick_count(count);
        self
    }

    /// Enables or disables tick labels.
    pub fn set_show_labels(&mut self, show: bool) {
        self.show_labels = show;
    }

    /// Builder helper toggling tick labels.
    pub fn with_show_labels(mut self, show: bool) -> Self {
        self.set_show_labels(show);
        self
    }

    fn bar_rect(&self, canvas: Rect) -> Option<Rect> {
        if canvas.width == 0 || canvas.height == 0 {
            return None;
        }
        let margin = self.margin.max(0.0);
        let thickness = self.thickness.max(2.0);
        let left = canvas.x as f32 + margin;
        let top = canvas.y as f32 + margin;
        let right = (canvas.x + canvas.width as i32) as f32 - margin;
        let bottom = (canvas.y + canvas.height as i32) as f32 - margin;
        if right <= left || bottom <= top {
            return None;
        }
        match (self.orientation, self.position) {
            (ColorBarOrientation::Vertical, ColorBarPosition::Right) => Some(Rect::new(
                (right - thickness).round() as i32,
                top.round() as i32,
                thickness.round().max(1.0) as u32,
                (bottom - top).max(1.0).round() as u32,
            )),
            (ColorBarOrientation::Vertical, ColorBarPosition::Left) => Some(Rect::new(
                left.round() as i32,
                top.round() as i32,
                thickness.round().max(1.0) as u32,
                (bottom - top).max(1.0).round() as u32,
            )),
            (ColorBarOrientation::Horizontal, ColorBarPosition::Top) => Some(Rect::new(
                left.round() as i32,
                top.round() as i32,
                (right - left).max(1.0).round() as u32,
                thickness.round().max(1.0) as u32,
            )),
            (ColorBarOrientation::Horizontal, ColorBarPosition::Bottom) => Some(Rect::new(
                left.round() as i32,
                (bottom - thickness).round() as i32,
                (right - left).max(1.0).round() as u32,
                thickness.round().max(1.0) as u32,
            )),
            (ColorBarOrientation::Vertical, ColorBarPosition::Top | ColorBarPosition::Bottom) => {
                Some(Rect::new(
                    (right - thickness).round() as i32,
                    top.round() as i32,
                    thickness.round().max(1.0) as u32,
                    (bottom - top).max(1.0).round() as u32,
                ))
            }
            (ColorBarOrientation::Horizontal, ColorBarPosition::Left | ColorBarPosition::Right) => {
                Some(Rect::new(
                    left.round() as i32,
                    (bottom - thickness).round() as i32,
                    (right - left).max(1.0).round() as u32,
                    thickness.round().max(1.0) as u32,
                ))
            }
        }
    }
}

impl PlotItem for ColorBarItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let canvas = mapper.canvas();
        let Some(bar) = self.bar_rect(canvas) else {
            return;
        };
        if self.range.max <= self.range.min {
            return;
        }
        let segments = 64usize;
        let vertical = self.orientation == ColorBarOrientation::Vertical;
        for index in 0..segments {
            let t0 = index as f64 / segments as f64;
            let t1 = (index + 1) as f64 / segments as f64;
            let color = self.color_map.color((t0 + t1) * 0.5);
            let rect = if vertical {
                let y0 = bar.y as f32 + bar.height as f32 * (1.0 - t1 as f32);
                let y1 = bar.y as f32 + bar.height as f32 * (1.0 - t0 as f32);
                pixel_rect(canvas, bar.x as f32, y0, (bar.x + bar.width as i32) as f32, y1)
            } else {
                let x0 = bar.x as f32 + bar.width as f32 * t0 as f32;
                let x1 = bar.x as f32 + bar.width as f32 * t1 as f32;
                pixel_rect(canvas, x0, bar.y as f32, x1, (bar.y + bar.height as i32) as f32)
            };
            if let Some(rect) = rect {
                ctx.draw_rect(rect, color);
            }
        }
        let left = bar.x as f32;
        let top = bar.y as f32;
        let right = left + bar.width as f32;
        let bottom = top + bar.height as f32;
        for (a, b) in [
            (Point::from_f32(left, top), Point::from_f32(right, top)),
            (Point::from_f32(right, top), Point::from_f32(right, bottom)),
            (Point::from_f32(right, bottom), Point::from_f32(left, bottom)),
            (Point::from_f32(left, bottom), Point::from_f32(left, top)),
        ] {
            ctx.draw_line(a, b, 1.0, self.border_color);
        }

        let ticks = self.tick_count.max(1);
        let font_size = 9.0_f32;
        for index in 0..=ticks {
            let fraction = index as f64 / ticks as f64;
            let value = self.range.min + (self.range.max - self.range.min) * fraction;
            let label = format_tick_label(value);
            if vertical {
                let y = bottom - (bottom - top) * fraction as f32;
                let tick_x0 = right;
                let tick_x1 = right + 3.0;
                ctx.draw_line(
                    Point::from_f32(tick_x0, y),
                    Point::from_f32(tick_x1, y),
                    1.0,
                    self.border_color,
                );
                if self.show_labels {
                    let width = ctx.measure_text(&label, font_size);
                    let label_x =
                        (tick_x1 + 2.0).min((canvas.x + canvas.width as i32) as f32 - width);
                    let label_y = (y - font_size * 0.6).clamp(
                        canvas.y as f32,
                        (canvas.y + canvas.height as i32) as f32 - font_size,
                    );
                    ctx.draw_text(
                        &label,
                        Point::from_f32(label_x, label_y),
                        font_size,
                        self.text_color,
                    );
                }
            } else {
                let x = left + (right - left) * fraction as f32;
                let tick_y0 = bottom;
                let tick_y1 = bottom + 3.0;
                ctx.draw_line(
                    Point::from_f32(x, tick_y0),
                    Point::from_f32(x, tick_y1),
                    1.0,
                    self.border_color,
                );
                if self.show_labels {
                    let width = ctx.measure_text(&label, font_size);
                    let label_x = x - width * 0.5;
                    let label_y =
                        (tick_y1 + 1.0).min((canvas.y + canvas.height as i32) as f32 - font_size);
                    ctx.draw_text(
                        &label,
                        Point::from_f32(label_x, label_y),
                        font_size,
                        self.text_color,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 200, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn color_bar_draws_segments_border_and_labels() {
        let item = ColorBarItem::from_preset(
            "viridis",
            ColorMapPreset::Viridis,
            Interval::new(0.0, 100.0),
        )
        .with_tick_count(4)
        .with_thickness(10.0);
        assert_eq!(item.title(), "viridis");
        assert_eq!(item.range(), Interval::new(0.0, 100.0));
        assert_eq!(item.orientation(), ColorBarOrientation::Vertical);
        assert_eq!(item.position(), ColorBarPosition::Right);
        assert!(item.color_map().color(0.5).a > 0);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().filter(|c| c.starts_with("rect:")).count() >= 64);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("line:")).count(), 4 + 5);
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:0@")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:100@")));

        let horizontal =
            ColorBarItem::from_preset("h", ColorMapPreset::Viridis, Interval::new(0.0, 1.0))
                .with_orientation(ColorBarOrientation::Horizontal)
                .with_show_labels(false);
        assert_eq!(horizontal.position(), ColorBarPosition::Bottom);
        let mut ctx = MemoryChartContext::default();
        horizontal.draw(&mapper(), &mut ctx);
        assert!(!ctx.commands.iter().any(|c| c.starts_with("text:")));

        let left = horizontal
            .with_orientation(ColorBarOrientation::Vertical)
            .with_position(ColorBarPosition::Left);
        assert_eq!(left.position(), ColorBarPosition::Left);
        let top = left
            .with_orientation(ColorBarOrientation::Horizontal)
            .with_position(ColorBarPosition::Top);
        let mut ctx = MemoryChartContext::default();
        top.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("rect:")));
    }

    #[test]
    fn color_bar_handles_degenerate_ranges_and_canvas() {
        let mut item =
            ColorBarItem::from_preset("bad", ColorMapPreset::Viridis, Interval::new(5.0, 5.0));
        assert_eq!(item.range(), Interval::new(0.0, 1.0));
        assert!(!item.set_range(Interval::new(10.0, 10.0)));
        assert!(item.set_range(Interval::new(0.0, 10.0)));
        item.set_thickness(f32::NAN);
        item.set_tick_count(0);
        item.set_visible(false);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());

        let zero = PointMapper::new(
            Rect::new(0, 0, 0, 0),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        );
        let mut ctx = MemoryChartContext::default();
        ColorBarItem::from_preset("zero", ColorMapPreset::Viridis, Interval::new(0.0, 1.0))
            .draw(&zero, &mut ctx);
        assert!(ctx.commands.is_empty());
        assert_eq!(
            ColorBarItem::from_preset("", ColorMapPreset::Viridis, Interval::new(0.0, 1.0))
                .legend_label(),
            None
        );
    }
}
