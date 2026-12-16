// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Canvas text label item with region alignment, background and margins.
//!
//! Unlike [`super::marker::MarkerItem`], whose anchor lives in data space, a
//! [`TextLabelItem`] is laid out purely inside the mapper's canvas rectangle and
//! never participates in data-coordinate mapping.

use rust_widgets::core::{Color, Point, Rect};

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::util::DirtyFlag;

/// Region anchor of a [`TextLabelItem`] inside the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlignment {
    /// Top-left corner.
    TopLeft,
    /// Top edge, horizontally centred.
    TopCenter,
    /// Top-right corner.
    TopRight,
    /// Left edge, vertically centred.
    CenterLeft,
    /// Canvas centre.
    #[default]
    Center,
    /// Right edge, vertically centred.
    CenterRight,
    /// Bottom-left corner.
    BottomLeft,
    /// Bottom edge, horizontally centred.
    BottomCenter,
    /// Bottom-right corner.
    BottomRight,
}

/// A canvas-aligned text label with optional background box and margins.
pub struct TextLabelItem {
    title: String,
    visible: bool,
    text: String,
    alignment: TextAlignment,
    margin: f32,
    padding: f32,
    background: Option<Color>,
    text_color: Color,
    font_size: f32,
    dirty: DirtyFlag,
}

impl TextLabelItem {
    /// Creates a centred label with default styling and no background.
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            text: text.into(),
            alignment: TextAlignment::Center,
            margin: 4.0,
            padding: 2.0,
            background: None,
            text_color: Color::rgb(30, 30, 30),
            font_size: 12.0,
            dirty: DirtyFlag::new(),
        }
    }

    /// Builder helper setting the region alignment.
    pub fn with_alignment(mut self, alignment: TextAlignment) -> Self {
        self.set_alignment(alignment);
        self
    }

    /// Builder helper setting the canvas margin.
    pub fn with_margin(mut self, margin: f32) -> Self {
        self.set_margin(margin);
        self
    }

    /// Builder helper setting the background padding.
    pub fn with_padding(mut self, padding: f32) -> Self {
        self.set_padding(padding);
        self
    }

    /// Builder helper setting the background colour.
    pub fn with_background(mut self, color: Option<Color>) -> Self {
        self.set_background(color);
        self
    }

    /// Builder helper setting the text colour.
    pub fn with_text_color(mut self, color: Color) -> Self {
        self.set_text_color(color);
        self
    }

    /// Builder helper setting the font size.
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.set_font_size(font_size);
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

    /// The region alignment.
    pub fn alignment(&self) -> TextAlignment {
        self.alignment
    }

    /// Sets the region alignment.
    pub fn set_alignment(&mut self, alignment: TextAlignment) {
        self.alignment = alignment;
        self.dirty.mark();
    }

    /// The canvas margin.
    pub fn margin(&self) -> f32 {
        self.margin
    }

    /// Sets the canvas margin, clamped to non-negative finite values.
    pub fn set_margin(&mut self, margin: f32) {
        self.margin = if margin.is_finite() { margin.max(0.0) } else { 4.0 };
        self.dirty.mark();
    }

    /// The background padding.
    pub fn padding(&self) -> f32 {
        self.padding
    }

    /// Sets the background padding, clamped to non-negative finite values.
    pub fn set_padding(&mut self, padding: f32) {
        self.padding = if padding.is_finite() { padding.max(0.0) } else { 2.0 };
        self.dirty.mark();
    }

    /// The optional background colour.
    pub fn background(&self) -> Option<Color> {
        self.background
    }

    /// Sets or clears the background colour.
    pub fn set_background(&mut self, color: Option<Color>) {
        self.background = color;
        self.dirty.mark();
    }

    /// The text colour.
    pub fn text_color(&self) -> Color {
        self.text_color
    }

    /// Sets the text colour.
    pub fn set_text_color(&mut self, color: Color) {
        self.text_color = color;
        self.dirty.mark();
    }

    /// The font size in pixels.
    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Sets the font size, clamped to at least one pixel.
    pub fn set_font_size(&mut self, font_size: f32) {
        self.font_size = if font_size.is_finite() { font_size.max(1.0) } else { 12.0 };
        self.dirty.mark();
    }

    /// Computes the label box `(position, size)` inside `canvas`.
    ///
    /// Returns `None` when the text is empty or the margin leaves no drawable area.
    fn layout(&self, canvas: Rect, ctx: &dyn ChartContext) -> Option<((f32, f32), (f32, f32))> {
        if self.text.is_empty() || canvas.width == 0 || canvas.height == 0 {
            return None;
        }
        let font_size = self.font_size.max(1.0);
        let margin = self.margin.max(0.0);
        let left = canvas.x as f32 + margin;
        let top = canvas.y as f32 + margin;
        let right = canvas.x as f32 + canvas.width as f32 - margin;
        let bottom = canvas.y as f32 + canvas.height as f32 - margin;
        if right <= left || bottom <= top {
            return None;
        }
        let width = ctx.measure_text(&self.text, font_size);
        let height = (font_size * 1.2).ceil();
        let x = match self.alignment {
            TextAlignment::TopLeft | TextAlignment::CenterLeft | TextAlignment::BottomLeft => left,
            TextAlignment::TopCenter | TextAlignment::Center | TextAlignment::BottomCenter => {
                (left + right) * 0.5 - width * 0.5
            }
            TextAlignment::TopRight | TextAlignment::CenterRight | TextAlignment::BottomRight => {
                right - width
            }
        };
        let y = match self.alignment {
            TextAlignment::TopLeft | TextAlignment::TopCenter | TextAlignment::TopRight => top,
            TextAlignment::CenterLeft | TextAlignment::Center | TextAlignment::CenterRight => {
                (top + bottom) * 0.5 - height * 0.5
            }
            TextAlignment::BottomLeft
            | TextAlignment::BottomCenter
            | TextAlignment::BottomRight => bottom - height,
        };
        Some(((x, y), (width, height)))
    }
}

impl PlotItem for TextLabelItem {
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
        if !self.visible {
            return;
        }
        let canvas = mapper.canvas();
        let Some(((x, y), (width, height))) = self.layout(canvas, ctx) else {
            self.dirty.clear();
            return;
        };
        if let Some(background) = self.background {
            let padding = self.padding.max(0.0);
            let rect = Rect::new(
                (x - padding).floor() as i32,
                (y - padding).floor() as i32,
                (width + padding * 2.0).ceil().max(1.0) as u32,
                (height + padding * 2.0).ceil().max(1.0) as u32,
            );
            ctx.draw_rect(rect, background);
        }
        ctx.draw_text(&self.text, Point::from_f32(x, y), self.font_size.max(1.0), self.text_color);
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

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn alignment_and_margin_place_the_label_inside_the_canvas() {
        let map = mapper();
        // "hi" at font size 10 measures 12px wide and 12px high.
        let bottom_right = TextLabelItem::new("label", "hi")
            .with_alignment(TextAlignment::BottomRight)
            .with_margin(5.0)
            .with_font_size(10.0);
        let mut ctx = MemoryChartContext::default();
        bottom_right.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 1);
        assert_eq!(ctx.commands[0], "text:hi@83,83:10");

        let top_left = TextLabelItem::new("label", "hi")
            .with_alignment(TextAlignment::TopLeft)
            .with_margin(5.0)
            .with_font_size(10.0);
        let mut ctx = MemoryChartContext::default();
        top_left.draw(&map, &mut ctx);
        assert_eq!(ctx.commands[0], "text:hi@5,5:10");

        let centre = TextLabelItem::new("label", "hi")
            .with_alignment(TextAlignment::Center)
            .with_margin(0.0)
            .with_font_size(10.0);
        let mut ctx = MemoryChartContext::default();
        centre.draw(&map, &mut ctx);
        // (100 - 12) / 2 = 44 for both axes.
        assert_eq!(ctx.commands[0], "text:hi@44,44:10");
    }

    #[test]
    fn background_uses_padding_around_the_text_box() {
        let map = mapper();
        let label = TextLabelItem::new("label", "hi")
            .with_alignment(TextAlignment::TopLeft)
            .with_margin(10.0)
            .with_padding(3.0)
            .with_font_size(10.0)
            .with_background(Some(Color::rgba(200, 200, 200, 255)));
        let mut ctx = MemoryChartContext::default();
        label.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 2);
        assert_eq!(ctx.commands[0], "rect:7,7,18,18");
        assert_eq!(ctx.commands[1], "text:hi@10,10:10");
    }

    #[test]
    fn empty_text_and_degenerate_canvas_draw_nothing() {
        let map = mapper();
        for text in ["", "   "] {
            let mut ctx = MemoryChartContext::default();
            TextLabelItem::new("label", text).draw(&map, &mut ctx);
            if text.is_empty() {
                assert!(ctx.commands.is_empty());
            }
        }
        let small = PointMapper::new(
            Rect::new(0, 0, 4, 4),
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
        );
        let mut ctx = MemoryChartContext::default();
        TextLabelItem::new("label", "hi").with_margin(5.0).draw(&small, &mut ctx);
        assert!(ctx.commands.is_empty(), "margin larger than canvas leaves no area");
    }

    #[test]
    fn snapshot_renders_text_and_background() {
        let map = mapper();
        let label = TextLabelItem::new("label", "Plot label")
            .with_alignment(TextAlignment::BottomRight)
            .with_margin(8.0)
            .with_padding(2.0)
            .with_font_size(10.0)
            .with_background(Some(Color::rgba(240, 240, 240, 200)));
        let mut svg = SvgChartContext::new(100, 100);
        label.draw(&map, &mut svg);
        let output = svg.to_svg_string();
        assert!(output.contains("<rect"));
        assert!(output.contains("Plot label"));
        assert!(!label.dirty_notify(), "draw clears the dirty flag");
    }
}
