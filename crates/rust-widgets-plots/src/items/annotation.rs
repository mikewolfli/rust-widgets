// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Data-anchored callout annotation with pixel offset and optional canvas clamping.
//!
//! An [`AnnotationItem`] places a text box at a data-space anchor mapped through
//! the [`PointMapper`]. The pixel offset moves the box relative to the projected
//! anchor (for example up and to the right), and clamping keeps the whole box
//! inside the canvas when the anchor is near an edge. Unlike
//! [`super::text_label::TextLabelItem`], the anchor lives in data space; unlike
//! [`super::marker::MarkerItem`], the text is rendered as a padded callout box
//! rather than a point symbol with an optional label.

use rust_widgets::core::{Color, Point, Rect};

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::util::DirtyFlag;

/// A data-anchored text callout with background, padding and edge clamping.
pub struct AnnotationItem {
    title: String,
    visible: bool,
    text: String,
    anchor: (f64, f64),
    pixel_offset: (f32, f32),
    clamp_to_canvas: bool,
    background: Option<Color>,
    text_color: Color,
    font_size: f32,
    padding: f32,
    dirty: DirtyFlag,
}

impl AnnotationItem {
    /// Creates a callout anchored at data position `(x, y)`.
    pub fn new(title: impl Into<String>, text: impl Into<String>, x: f64, y: f64) -> Self {
        Self {
            title: title.into(),
            visible: true,
            text: text.into(),
            anchor: (x, y),
            pixel_offset: (0.0, 0.0),
            clamp_to_canvas: true,
            background: Some(Color::rgba(255, 255, 255, 235)),
            text_color: Color::rgb(30, 30, 30),
            font_size: 12.0,
            padding: 3.0,
            dirty: DirtyFlag::new(),
        }
    }

    /// Builder helper setting the data-space anchor.
    pub fn with_anchor(mut self, x: f64, y: f64) -> Self {
        self.set_anchor(x, y);
        self
    }

    /// Builder helper setting the pixel offset applied after mapping the anchor.
    pub fn with_pixel_offset(mut self, dx: f32, dy: f32) -> Self {
        self.set_pixel_offset(dx, dy);
        self
    }

    /// Builder helper enabling or disabling canvas clamping.
    pub fn with_clamp(mut self, clamp: bool) -> Self {
        self.set_clamp(clamp);
        self
    }

    /// Builder helper setting the background colour.
    pub fn with_background(mut self, background: Option<Color>) -> Self {
        self.set_background(background);
        self
    }

    /// Builder helper setting the text colour.
    pub fn with_text_color(mut self, color: Color) -> Self {
        self.set_text_color(color);
        self
    }

    /// Builder helper setting the font size in pixels.
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.set_font_size(font_size);
        self
    }

    /// Builder helper setting the background padding.
    pub fn with_padding(mut self, padding: f32) -> Self {
        self.set_padding(padding);
        self
    }

    /// The annotation text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the annotation text.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.dirty.mark();
    }

    /// The data-space anchor.
    pub fn anchor(&self) -> (f64, f64) {
        self.anchor
    }

    /// Sets the data-space anchor; non-finite coordinates are ignored.
    pub fn set_anchor(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.anchor = (x, y);
            self.dirty.mark();
        }
    }

    /// The pixel offset applied to the mapped anchor.
    pub fn pixel_offset(&self) -> (f32, f32) {
        self.pixel_offset
    }

    /// Sets the pixel offset; non-finite components are ignored.
    pub fn set_pixel_offset(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() && dy.is_finite() {
            self.pixel_offset = (dx, dy);
            self.dirty.mark();
        }
    }

    /// Whether the box is clamped inside the canvas.
    pub fn clamp_to_canvas(&self) -> bool {
        self.clamp_to_canvas
    }

    /// Enables or disables canvas clamping.
    pub fn set_clamp(&mut self, clamp: bool) {
        self.clamp_to_canvas = clamp;
        self.dirty.mark();
    }

    /// The optional background colour.
    pub fn background(&self) -> Option<Color> {
        self.background
    }

    /// Sets or clears the background colour.
    pub fn set_background(&mut self, background: Option<Color>) {
        self.background = background;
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

    /// The background padding in pixels.
    pub fn padding(&self) -> f32 {
        self.padding
    }

    /// Sets the background padding, clamped to non-negative finite values.
    pub fn set_padding(&mut self, padding: f32) {
        self.padding = if padding.is_finite() { padding.max(0.0) } else { 3.0 };
        self.dirty.mark();
    }

    fn sanitised_font_size(&self) -> f32 {
        if self.font_size.is_finite() {
            self.font_size.max(1.0)
        } else {
            12.0
        }
    }

    fn sanitised_padding(&self) -> f32 {
        if self.padding.is_finite() {
            self.padding.max(0.0)
        } else {
            3.0
        }
    }

    /// Resolves the callout box `(box_rect, text_origin)` in canvas pixels.
    ///
    /// Returns `None` when the text is empty, the anchor cannot be mapped, or the
    /// canvas is degenerate.
    fn layout(&self, mapper: &PointMapper, ctx: &dyn ChartContext) -> Option<(Rect, (f32, f32))> {
        let canvas = mapper.canvas();
        if self.text.is_empty() || canvas.width == 0 || canvas.height == 0 {
            return None;
        }
        let anchor = mapper.map(self.anchor.0, self.anchor.1)?;
        let font_size = self.sanitised_font_size();
        let padding = self.sanitised_padding();
        let width = ctx.measure_text(&self.text, font_size);
        let height = (font_size * 1.2).ceil();
        let box_width = width + padding * 2.0;
        let box_height = height + padding * 2.0;
        let mut box_x = anchor.0 + self.pixel_offset.0;
        let mut box_y = anchor.1 + self.pixel_offset.1;
        if self.clamp_to_canvas {
            let left = canvas.x as f32;
            let top = canvas.y as f32;
            let right = left + canvas.width as f32;
            let bottom = top + canvas.height as f32;
            let max_x = (right - box_width).max(left);
            let max_y = (bottom - box_height).max(top);
            box_x = box_x.clamp(left, max_x);
            box_y = box_y.clamp(top, max_y);
        }
        if !box_x.is_finite() || !box_y.is_finite() {
            return None;
        }
        let rect_x = box_x.floor() as i32;
        let rect_y = box_y.floor() as i32;
        let rect = Rect::new(
            rect_x,
            rect_y,
            box_width.ceil().max(1.0) as u32,
            box_height.ceil().max(1.0) as u32,
        );
        let text_origin = (box_x + padding, box_y + padding);
        Some((rect, text_origin))
    }
}

impl PlotItem for AnnotationItem {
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
        let Some((rect, text_origin)) = self.layout(mapper, ctx) else {
            self.dirty.clear();
            return;
        };
        if let Some(background) = self.background {
            ctx.draw_rect(rect, background);
        }
        ctx.draw_text(
            &self.text,
            Point::from_f32(text_origin.0, text_origin.1),
            self.sanitised_font_size(),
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
    use crate::engine::svg::MemoryChartContext;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn anchor_and_offset_place_the_callout_box() {
        let map = mapper();
        let annotation = AnnotationItem::new("note", "peak", 5.0, 5.0)
            .with_font_size(10.0)
            .with_padding(2.0)
            .with_pixel_offset(6.0, -8.0)
            .with_background(Some(Color::rgba(240, 240, 240, 255)));
        assert_eq!(annotation.anchor(), (5.0, 5.0));
        assert_eq!(annotation.pixel_offset(), (6.0, -8.0));
        assert!(annotation.clamp_to_canvas());
        assert_eq!(annotation.text(), "peak");
        assert_eq!(annotation.padding(), 2.0);
        assert_eq!(annotation.font_size(), 10.0);
        assert_eq!(annotation.background(), Some(Color::rgba(240, 240, 240, 255)));

        let mut ctx = MemoryChartContext::default();
        annotation.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 2);
        // "peak" at 10px measures 24x12; padding 2 makes the box 28x16.
        // Anchor (5,5) maps to (50,50); offset gives top-left (56,42).
        assert_eq!(ctx.commands[0], "rect:56,42,28,16");
        assert_eq!(ctx.commands[1], "text:peak@58,44:10");
        assert!(!annotation.dirty_notify());
    }

    #[test]
    fn clamping_keeps_the_box_inside_the_canvas() {
        let map = mapper();
        let clamped = AnnotationItem::new("edge", "hi", 10.0, 0.0)
            .with_font_size(10.0)
            .with_padding(2.0)
            .with_pixel_offset(10.0, -20.0);
        let mut ctx = MemoryChartContext::default();
        clamped.draw(&map, &mut ctx);
        // Box is 12+4=16 wide and 12+4=16 high; clamped to x=84, y=0.
        assert_eq!(ctx.commands[0], "rect:84,80,16,16");

        let unclamped = clamped.with_clamp(false).with_pixel_offset(0.0, 0.0);
        let mut ctx = MemoryChartContext::default();
        unclamped.draw(&map, &mut ctx);
        assert_eq!(ctx.commands[0], "rect:100,100,16,16");

        let oversize = AnnotationItem::new("big", "a very long annotation", 9.0, 9.0)
            .with_font_size(10.0)
            .with_padding(0.0);
        let mut ctx = MemoryChartContext::default();
        oversize.draw(&map, &mut ctx);
        assert!(ctx.commands[0].starts_with("rect:0,"));
        assert!(ctx.commands[1].starts_with("text:"));
    }

    #[test]
    fn degenerate_inputs_draw_nothing() {
        let map = mapper();
        for annotation in [
            AnnotationItem::new("empty", "", 5.0, 5.0),
            AnnotationItem::new("nan", "x", f64::NAN, 5.0),
        ] {
            let mut ctx = MemoryChartContext::default();
            annotation.draw(&map, &mut ctx);
            assert!(ctx.commands.is_empty());
        }
        let zero = PointMapper::new(
            Rect::new(0, 0, 0, 0),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        );
        let mut ctx = MemoryChartContext::default();
        AnnotationItem::new("zero", "x", 1.0, 1.0).draw(&zero, &mut ctx);
        assert!(ctx.commands.is_empty());

        let mut annotation = AnnotationItem::new("set", "x", 1.0, 1.0);
        annotation.set_anchor(f64::NAN, 0.0);
        assert_eq!(annotation.anchor(), (1.0, 1.0));
        annotation.set_pixel_offset(f32::NAN, 1.0);
        assert_eq!(annotation.pixel_offset(), (0.0, 0.0));
        annotation.set_font_size(f32::NAN);
        assert_eq!(annotation.font_size(), 12.0);
        annotation.set_padding(-3.0);
        assert_eq!(annotation.padding(), 0.0);
        annotation.set_visible(false);
        assert!(!annotation.is_visible());
        annotation.set_background(None);
        assert_eq!(annotation.background(), None);
        annotation.set_text_color(Color::RED);
        assert_eq!(annotation.text_color(), Color::RED);
        annotation.set_text("updated");
        assert_eq!(annotation.text(), "updated");
        annotation.set_clamp(false);
        assert!(!annotation.clamp_to_canvas());
    }
}
