// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Axis tag item: a small flag anchored to a numeric X or Y axis position.

use rust_widgets::core::Color;

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::util::DirtyFlag;

/// Which axis the tag is anchored to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisTagAnchor {
    /// Horizontal (x) axis; the tag sits on the bottom edge.
    X,
    /// Vertical (y) axis; the tag sits on the left edge.
    Y,
}

/// A numeric-axis flag with label text and a pointer line.
pub struct AxisTagItem {
    title: String,
    visible: bool,
    text: String,
    anchor: AxisTagAnchor,
    value: f64,
    offset: f32,
    color: Color,
    text_color: Color,
    font_size: f32,
    dirty: DirtyFlag,
}

impl AxisTagItem {
    /// Creates an axis tag on `anchor` at data `value`.
    pub fn new(
        title: impl Into<String>,
        anchor: AxisTagAnchor,
        value: f64,
        text: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            visible: true,
            text: text.into(),
            anchor,
            value,
            offset: 24.0,
            color: Color::rgb(70, 70, 70),
            text_color: Color::rgb(30, 30, 30),
            font_size: 10.0,
            dirty: DirtyFlag::new(),
        }
    }

    /// Builder helper setting the flag text.
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.set_text(text);
        self
    }

    /// Builder helper setting the pointer length.
    pub fn with_offset(mut self, offset: f32) -> Self {
        self.set_offset(offset);
        self
    }

    /// Builder helper setting the pointer/flag colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Builder helper setting the text colour.
    pub fn with_text_color(mut self, color: Color) -> Self {
        self.set_text_color(color);
        self
    }

    /// Builder helper setting the font size.
    pub fn with_font_size(mut self, size: f32) -> Self {
        self.set_font_size(size);
        self
    }

    /// The label text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the label text.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.dirty.mark();
    }

    /// The anchor axis.
    pub fn anchor(&self) -> AxisTagAnchor {
        self.anchor
    }

    /// The anchored data value.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// Replaces the anchored data value.
    pub fn set_value(&mut self, value: f64) {
        self.value = value;
        self.dirty.mark();
    }

    /// The pointer length in pixels.
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// Sets the pointer length, clamped to non-negative finite values.
    pub fn set_offset(&mut self, offset: f32) {
        self.offset = if offset.is_finite() { offset.max(0.0) } else { 24.0 };
        self.dirty.mark();
    }

    /// Sets the pointer/flag colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Sets the text colour.
    pub fn set_text_color(&mut self, color: Color) {
        self.text_color = color;
        self.dirty.mark();
    }

    /// Sets the font size.
    pub fn set_font_size(&mut self, size: f32) {
        self.font_size = if size.is_finite() { size.max(1.0) } else { 10.0 };
        self.dirty.mark();
    }

    /// Computes the flag anchor pixel and the axis edge pixel.
    ///
    /// Out-of-range values clamp to the nearest canvas edge; non-finite values
    /// and degenerate canvases return `None`.
    pub fn flag_position(&self, mapper: &PointMapper) -> Option<((f32, f32), (f32, f32))> {
        let canvas = mapper.canvas();
        if canvas.width == 0 || canvas.height == 0 || !self.value.is_finite() {
            return None;
        }
        let left = canvas.x as f32;
        let right = left + canvas.width as f32;
        let top = canvas.y as f32;
        let bottom = top + canvas.height as f32;
        match self.anchor {
            AxisTagAnchor::X => {
                let raw = mapper.map_x(self.value)?;
                if !raw.is_finite() {
                    return None;
                }
                let x = raw.clamp(left, right);
                Some(((x, bottom - self.offset), (x, bottom)))
            }
            AxisTagAnchor::Y => {
                let raw = mapper.map_y(self.value)?;
                if !raw.is_finite() {
                    return None;
                }
                let y = raw.clamp(top, bottom);
                Some(((left + self.offset, y), (left, y)))
            }
        }
    }
}

impl PlotItem for AxisTagItem {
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
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible || self.text.is_empty() {
            return;
        }
        let Some((flag, edge)) = self.flag_position(mapper) else {
            return;
        };
        ctx.draw_line(
            rust_widgets::core::Point::from_f32(edge.0, edge.1),
            rust_widgets::core::Point::from_f32(flag.0, flag.1),
            1.0,
            self.color,
        );
        let text_pos = match self.anchor {
            AxisTagAnchor::X => (flag.0 + 4.0, flag.1 - self.font_size),
            AxisTagAnchor::Y => (flag.0 + 4.0, flag.1 - self.font_size * 0.5),
        };
        ctx.draw_text(
            &self.text,
            rust_widgets::core::Point::from_f32(text_pos.0, text_pos.1),
            self.font_size,
            self.text_color,
        );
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
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn anchor_positions_clamp_out_of_range_values() {
        let map = mapper();
        let x_tag = AxisTagItem::new("x", AxisTagAnchor::X, 5.0, "mid").with_offset(10.0);
        let (flag, edge) = x_tag.flag_position(&map).expect("x position");
        assert_eq!(edge, (50.0, 100.0));
        assert_eq!(flag, (50.0, 90.0));

        let far_x = AxisTagItem::new("x", AxisTagAnchor::X, 100.0, "far").with_offset(10.0);
        let (flag, _) = far_x.flag_position(&map).expect("clamped");
        assert_eq!(flag.0, 100.0, "out-of-range x clamps to the right edge");

        let y_tag = AxisTagItem::new("y", AxisTagAnchor::Y, 5.0, "mid").with_offset(10.0);
        let (flag, edge) = y_tag.flag_position(&map).expect("y position");
        assert_eq!(edge, (0.0, 50.0));
        assert_eq!(flag, (10.0, 50.0));

        let far_y = AxisTagItem::new("y", AxisTagAnchor::Y, -5.0, "far").with_offset(10.0);
        let (flag, _) = far_y.flag_position(&map).expect("clamped");
        assert_eq!(flag.1, 100.0, "out-of-range y clamps to the bottom edge");

        let nan = AxisTagItem::new("nan", AxisTagAnchor::X, f64::NAN, "bad");
        assert!(nan.flag_position(&map).is_none());
        let zero = PointMapper::new(
            Rect::new(0, 0, 0, 0),
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
        );
        assert!(x_tag.flag_position(&zero).is_none());
    }

    #[test]
    fn empty_text_and_degenerate_values_draw_nothing() {
        let map = mapper();
        let mut ctx = MemoryChartContext::default();
        AxisTagItem::new("empty", AxisTagAnchor::X, 5.0, "").draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty(), "empty text must not draw");

        let mut ctx = MemoryChartContext::default();
        AxisTagItem::new("nan", AxisTagAnchor::X, f64::NAN, "NaN").draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());

        let mut ctx = MemoryChartContext::default();
        AxisTagItem::new("tag", AxisTagAnchor::X, 5.0, "5").draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 2, "pointer line + label: {:?}", ctx.commands);
        assert!(ctx.commands.iter().any(|c| c.starts_with("line:")));
        assert!(ctx.commands.iter().any(|c| c == "text:5@54,66:10"), "{:?}", ctx.commands);
    }

    #[test]
    fn snapshot_renders_x_and_y_tags() {
        let map = mapper();
        let mut svg = SvgChartContext::new(100, 100);
        AxisTagItem::new("x", AxisTagAnchor::X, 2.0, "2.0").draw(&map, &mut svg);
        AxisTagItem::new("y", AxisTagAnchor::Y, 8.0, "8.0").draw(&map, &mut svg);
        let output = svg.to_svg_string();
        assert!(output.contains("2.0"));
        assert!(output.contains("8.0"));
        assert!(output.matches("<line").count() >= 2);
    }
}
