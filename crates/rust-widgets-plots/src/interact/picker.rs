// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Rubber-band picker with an overlay rectangle and a cursor-tracking text label.

use rust_widgets::core::{Color, Point, Rect};

use crate::base::Interval;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::selection::SelectionRect;

thread_local! {
    /// Reused cursor-label buffer for the picker overlay.
    ///
    /// `draw_overlay` formats the tracking label every frame while a drag is active; writing
    /// into one thread-local buffer keeps the steady state free of per-frame `String`s.
    static TRACKING_TEXT: rust_widgets::compat::RefCell<rust_widgets::compat::String> =
        const { rust_widgets::compat::RefCell::new(rust_widgets::compat::String::new()) };
}

/// Shape drawn by the rubber-band picker overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickerShape {
    /// Axis-aligned rectangle spanning the drag.
    #[default]
    Rect,
    /// Full-canvas crosshair at the current pointer position.
    Cross,
    /// Horizontal band spanning the canvas width.
    HLine,
    /// Vertical band spanning the canvas height.
    VLine,
    /// Ellipse fitted to the drag rectangle.
    Ellipse,
}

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
    /// Shape of the rubber-band overlay.
    pub shape: PickerShape,
}

impl Default for PickerStyle {
    fn default() -> Self {
        Self {
            fill_color: Color::rgba(31, 119, 180, 40),
            border_color: Color::rgb(31, 119, 180),
            text_color: Color::rgb(30, 30, 30),
            border_width: 1.0,
            font_size: 10.0,
            shape: PickerShape::Rect,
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

    /// Builder helper selecting the overlay shape.
    pub fn with_shape(mut self, shape: PickerShape) -> Self {
        self.style.shape = shape;
        self
    }

    /// The overlay shape.
    pub fn shape(&self) -> PickerShape {
        self.style.shape
    }

    /// Selects the overlay shape.
    pub fn set_shape(&mut self, shape: PickerShape) {
        self.style.shape = shape;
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

    fn canvas_edges(&self) -> (f32, f32, f32, f32) {
        let left = self.canvas.x as f32;
        let top = self.canvas.y as f32;
        let right = left + self.canvas.width as f32;
        let bottom = top + self.canvas.height as f32;
        (left.min(right), top.min(bottom), left.max(right), top.max(bottom))
    }

    fn drag_bounds(&self) -> Option<(f32, f32, f32, f32)> {
        if !self.active {
            return None;
        }
        let (sx, sy) = self.start?;
        let (cx, cy) = self.current?;
        Some((sx.min(cx), sy.min(cy), sx.max(cx), sy.max(cy)))
    }

    /// The normalized pixel-space rubber-band rectangle, clamped to the canvas.
    ///
    /// Returns `None` while inactive or when the drag has zero width or height.
    /// Horizontal and vertical bands extend across the canvas on the stationary axis.
    pub fn overlay_rect(&self) -> Option<Rect> {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = self.drag_bounds()?;
        let (left, top, right, bottom) = self.canvas_edges();
        match self.style.shape {
            PickerShape::HLine => {
                min_x = left;
                max_x = right;
            }
            PickerShape::VLine => {
                min_y = top;
                max_y = bottom;
            }
            PickerShape::Rect | PickerShape::Cross | PickerShape::Ellipse => {}
        }
        if (max_x - min_x) <= f32::EPSILON || (max_y - min_y) <= f32::EPSILON {
            return None;
        }
        let x = min_x.floor();
        let y = min_y.floor();
        let width = (max_x - x).ceil().max(1.0);
        let height = (max_y - y).ceil().max(1.0);
        Some(Rect::new(x as i32, y as i32, width as u32, height as u32))
    }

    fn canvas_data_ranges(mapper: &PointMapper) -> Option<(Interval, Interval)> {
        let canvas = mapper.canvas();
        let left = canvas.x as f32;
        let top = canvas.y as f32;
        let right = (canvas.x as f64 + canvas.width as f64) as f32;
        let bottom = (canvas.y as f64 + canvas.height as f64) as f32;
        let a = mapper.inv_map(left, top)?;
        let b = mapper.inv_map(right, bottom)?;
        let x = Interval::new(a.0.min(b.0), a.0.max(b.0));
        let y = Interval::new(a.1.min(b.1), a.1.max(b.1));
        (x.is_valid() && y.is_valid() && x.width() > 0.0 && y.width() > 0.0).then_some((x, y))
    }

    /// The drag band converted back to data space through `mapper`.
    ///
    /// Rectangle, crosshair and ellipse shapes select the dragged two-axis bounds;
    /// horizontal/vertical lines select the dragged axis interval plus the full
    /// visible canvas range on the other axis.
    pub fn band_data(&self, mapper: &PointMapper) -> Option<SelectionRect> {
        if !self.active {
            return None;
        }
        let (sx, sy) = self.start?;
        let (cx, cy) = self.current?;
        let first = mapper.inv_map(sx, sy)?;
        let second = mapper.inv_map(cx, cy)?;
        let rect = match self.style.shape {
            PickerShape::Rect | PickerShape::Cross | PickerShape::Ellipse => {
                SelectionRect::from_points(first, second)
            }
            PickerShape::HLine => {
                let (full_x, _) = Self::canvas_data_ranges(mapper)?;
                SelectionRect {
                    min_x: full_x.min,
                    max_x: full_x.max,
                    min_y: first.1.min(second.1),
                    max_y: first.1.max(second.1),
                }
            }
            PickerShape::VLine => {
                let (_, full_y) = Self::canvas_data_ranges(mapper)?;
                SelectionRect {
                    min_x: first.0.min(second.0),
                    max_x: first.0.max(second.0),
                    min_y: full_y.min,
                    max_y: full_y.max,
                }
            }
        };
        if rect.is_valid() {
            Some(rect)
        } else {
            None
        }
    }

    /// Writes the tracking label into `out`, reporting whether an active drag produced one.
    ///
    /// Inactive pickers return `false` without touching `out`, so callers can gate formatting
    /// on an actual drag. Falls back to pixel coordinates when the mapper cannot invert the canvas.
    fn write_tracking_text(&self, mapper: &PointMapper, out: &mut String) -> bool {
        if !self.active {
            return false;
        }
        let Some((px, py)) = self.current else {
            return false;
        };
        out.clear();
        if let Some((x, y)) = mapper.inv_map(px, py) {
            let _ = core::fmt::Write::write_fmt(out, format_args!("x: {:.2}, y: {:.2}", x, y));
        } else {
            let _ = core::fmt::Write::write_fmt(out, format_args!("x: {:.1}, y: {:.1}", px, py));
        }
        true
    }

    /// Text that follows the cursor and reports its data coordinates.
    ///
    /// Falls back to pixel coordinates when the mapper cannot invert the canvas.
    pub fn tracking_text(&self, mapper: &PointMapper) -> Option<String> {
        if !self.active || self.current.is_none() {
            return None;
        }
        TRACKING_TEXT.with(|slot| {
            let mut text = slot.borrow_mut();
            if !self.write_tracking_text(mapper, &mut text) {
                return None;
            }
            Some(String::from(text.as_str()))
        })
    }

    /// Status text shown by the picker: the tracking text when active, `"idle"` otherwise.
    pub fn status_text(&self, mapper: &PointMapper) -> String {
        self.tracking_text(mapper).unwrap_or_else(|| "idle".to_string())
    }

    /// Draws the shaped rubber-band and tracking label into `ctx`.
    pub fn draw_overlay(&self, ctx: &mut dyn ChartContext, mapper: &PointMapper) {
        let width = self.style.border_width.max(0.1);
        let color = self.style.border_color;
        match self.style.shape {
            PickerShape::Cross => {
                let Some((px, py)) = self.current else {
                    return;
                };
                let (left, top, right, bottom) = self.canvas_edges();
                ctx.draw_line(Point::from_f32(left, py), Point::from_f32(right, py), width, color);
                ctx.draw_line(Point::from_f32(px, top), Point::from_f32(px, bottom), width, color);
            }
            PickerShape::Ellipse => {
                let Some(rect) = self.overlay_rect() else {
                    return;
                };
                let x0 = rect.x as f32;
                let y0 = rect.y as f32;
                let x1 = x0 + rect.width as f32;
                let y1 = y0 + rect.height as f32;
                let center_x = (x0 + x1) * 0.5;
                let center_y = (y0 + y1) * 0.5;
                let radius_x = (x1 - x0) * 0.5;
                let radius_y = (y1 - y0) * 0.5;
                ctx.draw_ellipse(
                    Point::from_f32(center_x, center_y),
                    radius_x,
                    radius_y,
                    self.style.fill_color,
                );
                let mut outline = Vec::with_capacity(33);
                for step in 0..=32 {
                    let angle = step as f64 / 32.0 * core::f64::consts::TAU;
                    let x = center_x + radius_x * angle.cos() as f32;
                    let y = center_y + radius_y * angle.sin() as f32;
                    outline.push(Point::from_f32(x, y));
                }
                ctx.draw_path(&outline, width, color);
            }
            PickerShape::HLine | PickerShape::VLine => {
                let Some(rect) = self.overlay_rect() else {
                    return;
                };
                let x0 = rect.x as f32;
                let y0 = rect.y as f32;
                let x1 = x0 + rect.width as f32;
                let y1 = y0 + rect.height as f32;
                ctx.draw_rect(rect, self.style.fill_color);
                if self.style.shape == PickerShape::HLine {
                    ctx.draw_line(Point::from_f32(x0, y0), Point::from_f32(x1, y0), width, color);
                    ctx.draw_line(Point::from_f32(x1, y1), Point::from_f32(x0, y1), width, color);
                } else {
                    ctx.draw_line(Point::from_f32(x0, y0), Point::from_f32(x0, y1), width, color);
                    ctx.draw_line(Point::from_f32(x1, y0), Point::from_f32(x1, y1), width, color);
                }
            }
            PickerShape::Rect => {
                let Some(rect) = self.overlay_rect() else {
                    return;
                };
                let x0 = rect.x as f32;
                let y0 = rect.y as f32;
                let x1 = x0 + rect.width as f32;
                let y1 = y0 + rect.height as f32;
                ctx.draw_rect(rect, self.style.fill_color);
                ctx.draw_line(Point::from_f32(x0, y0), Point::from_f32(x1, y0), width, color);
                ctx.draw_line(Point::from_f32(x1, y0), Point::from_f32(x1, y1), width, color);
                ctx.draw_line(Point::from_f32(x1, y1), Point::from_f32(x0, y1), width, color);
                ctx.draw_line(Point::from_f32(x0, y1), Point::from_f32(x0, y0), width, color);
            }
        }
        if let Some((px, py)) = self.current {
            TRACKING_TEXT.with(|slot| {
                let mut text = slot.borrow_mut();
                if !self.write_tracking_text(mapper, &mut text) {
                    return;
                }
                let left = self.canvas.x as f32;
                let top = self.canvas.y as f32;
                let right = left + self.canvas.width as f32;
                let bottom = top + self.canvas.height as f32;
                let tx = (px + 6.0).clamp(left, right);
                let ty = (py - 6.0).clamp(top, bottom);
                ctx.draw_text(
                    text.as_str(),
                    Point::from_f32(tx, ty),
                    self.style.font_size,
                    self.style.text_color,
                );
            });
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
    fn shapes_dispatch_overlay_drawing_and_band_data() {
        let mapper = mapper();
        let run = |shape: PickerShape| -> (Vec<String>, Option<SelectionRect>) {
            let mut picker = PlotPicker::new(Rect::new(0, 0, 100, 100)).with_shape(shape);
            assert_eq!(picker.shape(), shape);
            assert!(picker.begin((10.0, 40.0)));
            assert!(picker.update((50.0, 60.0)));
            let band = picker.band_data(&mapper);
            let mut ctx = MemoryChartContext::default();
            picker.draw_overlay(&mut ctx, &mapper);
            (ctx.commands, band)
        };

        let (cross_commands, cross_band) = run(PickerShape::Cross);
        assert_eq!(cross_commands.iter().filter(|c| c.starts_with("line:")).count(), 2);
        let cross = cross_band.expect("cross band");
        assert!((cross.min_x - 1.0).abs() < 1e-6 && (cross.max_x - 5.0).abs() < 1e-6);

        let (hline_commands, hline_band) = run(PickerShape::HLine);
        assert!(hline_commands.iter().any(|c| c == "rect:0,40,100,20"), "{:?}", hline_commands);
        assert_eq!(hline_commands.iter().filter(|c| c.starts_with("line:")).count(), 2);
        let hline = hline_band.expect("hline band");
        assert!((hline.min_x - 0.0).abs() < 1e-6 && (hline.max_x - 10.0).abs() < 1e-6);
        assert!((hline.min_y - 4.0).abs() < 1e-6 && (hline.max_y - 6.0).abs() < 1e-6);

        let (vline_commands, vline_band) = run(PickerShape::VLine);
        assert!(vline_commands.iter().any(|c| c == "rect:10,0,40,100"), "{:?}", vline_commands);
        let vline = vline_band.expect("vline band");
        assert!((vline.min_x - 1.0).abs() < 1e-6 && (vline.max_x - 5.0).abs() < 1e-6);
        assert!((vline.min_y - 0.0).abs() < 1e-6 && (vline.max_y - 10.0).abs() < 1e-6);

        let (ellipse_commands, ellipse_band) = run(PickerShape::Ellipse);
        assert!(ellipse_commands.iter().any(|c| c.starts_with("ellipse:")));
        assert!(ellipse_commands.iter().any(|c| c.starts_with("path:")));
        assert!(ellipse_band.is_some());

        // The shape setter keeps the rest of the style untouched.
        let mut picker = PlotPicker::new(Rect::new(0, 0, 100, 100));
        picker.set_shape(PickerShape::Ellipse);
        assert_eq!(picker.shape(), PickerShape::Ellipse);
        assert_eq!(picker.style().shape, PickerShape::Ellipse);
    }

    #[test]
    fn tracking_text_writes_into_a_reused_buffer_only_while_dragging() {
        let mut picker = PlotPicker::new(Rect::new(0, 0, 100, 100));
        let mapper = mapper();
        let mut buffer = String::from("sentinel");
        assert!(!picker.write_tracking_text(&mapper, &mut buffer));
        assert_eq!(buffer, "sentinel", "an inactive picker must not format");

        assert!(picker.begin((25.0, 75.0)));
        assert!(picker.write_tracking_text(&mapper, &mut buffer));
        assert_eq!(buffer, "x: 2.50, y: 2.50");
        let capacity = buffer.capacity();

        assert!(picker.update((50.0, 25.0)));
        assert!(picker.write_tracking_text(&mapper, &mut buffer));
        assert_eq!(buffer, "x: 5.00, y: 7.50");
        assert!(buffer.capacity() >= capacity, "the buffer keeps its allocation");

        picker.cancel();
        let before = buffer.clone();
        assert!(!picker.write_tracking_text(&mapper, &mut buffer));
        assert_eq!(buffer, before, "cancelling stops formatting");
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
