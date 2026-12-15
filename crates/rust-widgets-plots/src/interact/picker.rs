// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Rubber-band picker with an overlay rectangle and a cursor-tracking text label.

use rust_widgets::core::{Color, Point, Rect};

use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::selection::SelectionRect;

/// Visual style of the picker overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickerStyle {
    /// Fill colour of the rubber band.
    pub fill_color: Color,
    /// Border colour of the rubber band.
    pub border_color: Color,
    /// Text colour of the tracking label.
    pub text_color: Color,
    /// Border stroke width in pixels.
    pub border_width: f32,
    /// Tracking label font size in pixels.
    pub font_size: f32,
}

impl Default for PickerStyle {
    fn default() -> Self {
        Self {
            fill_color: Color::rgba(31, 119, 180, 40),
            border_color: Color::rgb(31, 119, 180),
            text_color: Color::rgb(30, 30, 30),
            border_width: 1.0,
            font_size: 10.0,
        }
    }
}

/// Pointer picker that draws a rubber-band rectangle and a tracking text label.
#[derive(Debug, Clone, PartialEq)]
pub struct PlotPicker {
    canvas: Rect,
    start: Option<(f32, f32)>,
    current: Option<(f32, f32)>,
    active: bool,
    style: PickerStyle,
}

impl PlotPicker {
    /// Creates an inactive picker bounded by `canvas`.
    pub fn new(canvas: Rect) -> Self {
        Self { canvas, start: None, current: None, active: false, style: PickerStyle::default() }
    }

    /// Replaces the picker style.
    pub fn with_style(mut self, style: PickerStyle) -> Self {
        self.style = style;
        self
    }

    /// The current picker style.
    pub fn style(&self) -> PickerStyle {
        self.style
    }

    /// Sets the picker style.
    pub fn set_style(&mut self, style: PickerStyle) {
        self.style = style;
    }

    /// The bounding canvas.
    pub fn canvas(&self) -> Rect {
        self.canvas
    }

    /// Changes the bounding canvas and cancels any in-progress gesture.
    pub fn set_canvas(&mut self, canvas: Rect) {
        self.canvas = canvas;
        self.cancel();
    }

    /// Whether a drag gesture is currently active.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The pixel where the current drag started.
    pub fn start(&self) -> Option<(f32, f32)> {
        self.start
    }

    /// The latest pointer pixel of the current drag.
    pub fn current(&self) -> Option<(f32, f32)> {
        self.current
    }

    /// Begins a drag at `point`, clamped to the canvas. Non-finite points are ignored.
    pub fn begin(&mut self, point: (f32, f32)) -> bool {
        let Some(clamped) = self.clamp_point(point) else {
            return false;
        };
        self.start = Some(clamped);
        self.current = Some(clamped);
        self.active = true;
        true
    }

    /// Updates the current drag point. Ignored while inactive or for non-finite input.
    pub fn update(&mut self, point: (f32, f32)) -> bool {
        if !self.active {
            return false;
        }
        let Some(clamped) = self.clamp_point(point) else {
            return false;
        };
        self.current = Some(clamped);
        true
    }

    /// Ends the drag, returning the final overlay rectangle when it has non-zero area.
    pub fn finish(&mut self) -> Option<Rect> {
        let rect = self.overlay_rect();
        self.cancel();
        rect
    }

    /// Cancels the drag and discards its start and current points.
    pub fn cancel(&mut self) {
        self.active = false;
        self.start = None;
        self.current = None;
    }

    /// The normalized pixel-space rubber-band rectangle, clamped to the canvas.
    ///
    /// Returns `None` while inactive or when the drag has zero width or height.
    pub fn overlay_rect(&self) -> Option<Rect> {
        if !self.active {
            return None;
        }
        let (sx, sy) = self.start?;
        let (cx, cy) = self.current?;
        let min_x = sx.min(cx);
        let min_y = sy.min(cy);
        let max_x = sx.max(cx);
        let max_y = sy.max(cy);
        if (max_x - min_x) <= f32::EPSILON || (max_y - min_y) <= f32::EPSILON {
            return None;
        }
        let x = min_x.floor();
        let y = min_y.floor();
        let width = (max_x - x).ceil().max(1.0);
        let height = (max_y - y).ceil().max(1.0);
        Some(Rect::new(x as i32, y as i32, width as u32, height as u32))
    }

    /// The drag rectangle converted back to data space through `mapper`.
    pub fn band_data(&self, mapper: &PointMapper) -> Option<SelectionRect> {
        if !self.active {
            return None;
        }
        let (sx, sy) = self.start?;
        let (cx, cy) = self.current?;
        let first = mapper.inv_map(sx, sy)?;
        let second = mapper.inv_map(cx, cy)?;
        let rect = SelectionRect::from_points(first, second);
        if rect.is_valid() {
            Some(rect)
        } else {
            None
        }
    }

    /// Text that follows the cursor and reports its data coordinates.
    ///
    /// Falls back to pixel coordinates when the mapper cannot invert the canvas.
    pub fn tracking_text(&self, mapper: &PointMapper) -> Option<String> {
        if !self.active {
            return None;
        }
        let (px, py) = self.current?;
        if let Some((x, y)) = mapper.inv_map(px, py) {
            Some(format!("x: {:.2}, y: {:.2}", x, y))
        } else {
            Some(format!("x: {:.1}, y: {:.1}", px, py))
        }
    }

    /// Status text shown by the picker: the tracking text when active, `"idle"` otherwise.
    pub fn status_text(&self, mapper: &PointMapper) -> String {
        self.tracking_text(mapper).unwrap_or_else(|| "idle".to_string())
    }

    /// Draws the rubber-band fill, border and tracking label into `ctx`.
    pub fn draw_overlay(&self, ctx: &mut dyn ChartContext, mapper: &PointMapper) {
        let Some(rect) = self.overlay_rect() else {
            return;
        };
        let x0 = rect.x as f32;
        let y0 = rect.y as f32;
        let x1 = x0 + rect.width as f32;
        let y1 = y0 + rect.height as f32;
        ctx.draw_rect(rect, self.style.fill_color);
        let width = self.style.border_width.max(0.1);
        let color = self.style.border_color;
        ctx.draw_line(Point::from_f32(x0, y0), Point::from_f32(x1, y0), width, color);
        ctx.draw_line(Point::from_f32(x1, y0), Point::from_f32(x1, y1), width, color);
        ctx.draw_line(Point::from_f32(x1, y1), Point::from_f32(x0, y1), width, color);
        ctx.draw_line(Point::from_f32(x0, y1), Point::from_f32(x0, y0), width, color);
        if let (Some(text), Some((px, py))) = (self.tracking_text(mapper), self.current) {
            let left = self.canvas.x as f32;
            let top = self.canvas.y as f32;
            let right = left + self.canvas.width as f32;
            let bottom = top + self.canvas.height as f32;
            let tx = (px + 6.0).clamp(left, right);
            let ty = (py - 6.0).clamp(top, bottom);
            ctx.draw_text(
                &text,
                Point::from_f32(tx, ty),
                self.style.font_size,
                self.style.text_color,
            );
        }
    }

    fn clamp_point(&self, point: (f32, f32)) -> Option<(f32, f32)> {
        if !point.0.is_finite() || !point.1.is_finite() {
            return None;
        }
        let left = self.canvas.x as f32;
        let top = self.canvas.y as f32;
        let right = left + self.canvas.width as f32;
        let bottom = top + self.canvas.height as f32;
        Some((point.0.clamp(left, right), point.1.clamp(top, bottom)))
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
    fn rubber_band_geometry_is_normalized_and_clamped() {
        let mut picker = PlotPicker::new(Rect::new(0, 0, 100, 100));
        assert!(picker.begin((80.0, 90.0)));
        assert!(picker.update((20.0, 30.0)));
        assert_eq!(picker.overlay_rect(), Some(Rect::new(20, 30, 60, 60)));

        // Points outside the canvas are clamped to its edges.
        assert!(picker.begin((-20.0, 120.0)));
        assert!(picker.update((150.0, -5.0)));
        assert_eq!(picker.overlay_rect(), Some(Rect::new(0, 0, 100, 100)));

        let finished = picker.finish();
        assert_eq!(finished, Some(Rect::new(0, 0, 100, 100)));
        assert!(!picker.is_active());
        assert!(picker.overlay_rect().is_none());

        // A zero-size drag has no rubber band.
        assert!(picker.begin((10.0, 10.0)));
        assert!(picker.update((10.0, 10.0)));
        assert!(picker.overlay_rect().is_none());
    }

    #[test]
    fn tracking_text_reports_data_and_idle_states() {
        let mut picker = PlotPicker::new(Rect::new(0, 0, 100, 100));
        let mapper = mapper();
        assert_eq!(picker.status_text(&mapper), "idle");
        assert!(picker.tracking_text(&mapper).is_none());

        assert!(picker.begin((25.0, 75.0)));
        assert_eq!(picker.tracking_text(&mapper).as_deref(), Some("x: 2.50, y: 2.50"));
        assert_eq!(picker.status_text(&mapper), "x: 2.50, y: 2.50");

        // A band needs a second point with non-zero extent.
        assert!(picker.update((50.0, 25.0)));
        let band = picker.band_data(&mapper).expect("non-zero band");
        assert!((band.min_x - 2.5).abs() < 1e-6);
        assert!((band.max_x - 5.0).abs() < 1e-6);
        assert!((band.min_y - 2.5).abs() < 1e-6);
        assert!((band.max_y - 7.5).abs() < 1e-6);

        picker.cancel();
        assert_eq!(picker.status_text(&mapper), "idle");
    }

    #[test]
    fn overlay_draws_fill_border_and_tracking_text() {
        let mut picker = PlotPicker::new(Rect::new(0, 0, 100, 100));
        let mapper = mapper();
        let mut ctx = MemoryChartContext::default();
        picker.draw_overlay(&mut ctx, &mapper);
        assert!(ctx.commands.is_empty(), "inactive picker draws nothing");

        assert!(picker.begin((10.0, 10.0)));
        assert!(picker.update((50.0, 40.0)));
        picker.draw_overlay(&mut ctx, &mapper);
        assert!(ctx.commands.iter().any(|c| c == "rect:10,10,40,30"), "fill: {:?}", ctx.commands);
        let borders = ctx.commands.iter().filter(|c| c.starts_with("line:")).count();
        assert_eq!(borders, 4, "four border segments");
        assert!(
            ctx.commands.iter().any(|c| c.starts_with("text:x: 5.00")),
            "tracking text: {:?}",
            ctx.commands
        );
    }

    #[test]
    fn degenerate_inputs_are_ignored() {
        let mut picker = PlotPicker::new(Rect::new(0, 0, 100, 100));
        assert!(!picker.begin((f32::NAN, 10.0)));
        assert!(!picker.begin((10.0, f32::INFINITY)));
        assert!(!picker.is_active());
        assert!(!picker.update((5.0, 5.0)));
        assert!(picker.begin((5.0, 5.0)));
        assert!(!picker.update((f32::NAN, 5.0)));
        assert_eq!(picker.current(), Some((5.0, 5.0)));
    }
}
