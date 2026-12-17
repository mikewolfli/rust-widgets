// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Drawable drag annotations wrapping the interaction drag tools.
//!
//! Each annotation couples one of the [`crate::interact::drag_tools`] state machines
//! with a [`PlotItem`] presentation and a typed signal outlet, so a host can both
//! see the annotation and subscribe to its data-space changes.

use rust_widgets::core::{Color, Point};
use rust_widgets::signal::Signal1;

use crate::base::Interval;
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;
use crate::interact::drag_tools::{
    DragLineTool, DragPointTool, DragPosition, DragRectTool, DragToolState, LineOrientation,
};

use super::util::{format_number, DirtyFlag};

const DEFAULT_COLOR: Color = Color::rgb(31, 119, 180);
const DEFAULT_LINE_WIDTH: f32 = 1.5;
const HANDLE_RADIUS: f32 = 3.0;
const CROSS_HALF: f32 = 5.0;
const LABEL_FONT_SIZE: f32 = 10.0;

fn sanitize_width(width: f32) -> f32 {
    if width.is_finite() && width > 0.0 {
        width
    } else {
        DEFAULT_LINE_WIDTH
    }
}

/// Drawable point annotation with a position signal.
pub struct DragPointAnnotation {
    title: String,
    visible: bool,
    label: String,
    color: Color,
    line_width: f32,
    tool: DragPointTool,
    dirty: DirtyFlag,
    /// Emitted with the data-space `(x, y)` after each drag movement.
    pub position_changed: Signal1<(f64, f64)>,
}

impl DragPointAnnotation {
    /// Creates a visible point annotation at `(x, y)`.
    pub fn new(x: f64, y: f64) -> Self {
        Self {
            title: "Drag point".to_string(),
            visible: true,
            label: String::new(),
            color: DEFAULT_COLOR,
            line_width: DEFAULT_LINE_WIDTH,
            tool: DragPointTool::new(x, y),
            dirty: DirtyFlag::new(),
            position_changed: Signal1::new(),
        }
    }

    /// Builder helper setting the item title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Builder helper setting the optional text label.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.set_label(label);
        self
    }

    /// Builder helper setting the annotation colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Builder helper setting the stroke width.
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.set_line_width(width);
        self
    }

    /// Builder helper setting x/y data-space clamp bounds.
    pub fn with_bounds(mut self, x_bounds: Interval, y_bounds: Interval) -> Self {
        self.tool = self.tool.clone().with_bounds(x_bounds, y_bounds);
        self
    }

    /// The item title.
    pub fn title_text(&self) -> &str {
        &self.title
    }

    /// The optional annotation label.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Sets the optional annotation label.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
        self.dirty.mark();
    }

    /// The annotation colour.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the annotation colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// The stroke width in pixels.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Sets the stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = sanitize_width(width);
        self.dirty.mark();
    }

    /// The current data-space position.
    pub fn position(&self) -> (f64, f64) {
        self.tool.position()
    }

    /// Sets the data-space position through the wrapped tool.
    pub fn set_position(&mut self, x: f64, y: f64) {
        self.tool.set_position(x, y);
        self.dirty.mark();
    }

    /// The wrapped drag tool.
    pub fn tool(&self) -> &DragPointTool {
        &self.tool
    }

    /// Mutable access to the wrapped drag tool.
    pub fn tool_mut(&mut self) -> &mut DragPointTool {
        &mut self.tool
    }

    /// Current feedback state.
    pub fn state(&self) -> DragToolState {
        self.tool.state()
    }

    /// Whether `pointer` is within `tolerance` of the point.
    pub fn hit_test(&self, pointer: (f64, f64), tolerance: f64) -> bool {
        self.tool.hit_test(pointer, tolerance)
    }

    /// Updates hover feedback, reporting whether the state changed.
    pub fn hover(&mut self, hit: bool) -> DragToolState {
        let before = self.tool.state();
        let state = self.tool.hover(hit);
        if state != before {
            self.dirty.mark();
        }
        state
    }

    /// Begins dragging when the pointer hits the point.
    pub fn press(&mut self, pointer: (f64, f64), tolerance: f64) -> bool {
        let changed = self.tool.press(pointer, tolerance);
        if changed {
            self.dirty.mark();
        }
        changed
    }

    /// Moves the point while dragging and emits `position_changed`.
    pub fn drag(&mut self, pointer: (f64, f64)) -> Option<DragPosition> {
        let result = self.tool.drag(pointer);
        if let Some(DragPosition::Point { x, y }) = result {
            self.position_changed.emit((x, y));
            self.dirty.mark();
        }
        result
    }

    /// Ends the drag, returning the final position when it moved.
    pub fn release(&mut self) -> Option<DragPosition> {
        let before = self.tool.state();
        let result = self.tool.release();
        if self.tool.state() != before {
            self.dirty.mark();
        }
        result
    }

    /// Cancels the drag and restores the original position.
    pub fn cancel(&mut self) -> bool {
        let changed = self.tool.cancel();
        if changed {
            self.dirty.mark();
        }
        changed
    }
}

impl PlotItem for DragPointAnnotation {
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

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        let (x, y) = self.tool.position();
        (x.is_finite() && y.is_finite()).then_some((x, y, 0.0, 0.0))
    }

    fn legend_label(&self) -> Option<&str> {
        (!self.label.is_empty()).then_some(self.label.as_str())
    }

    fn tooltip(&self, _x: f64, _y: f64) -> Option<String> {
        let (x, y) = self.tool.position();
        let name = if self.label.is_empty() { "point" } else { self.label.as_str() };
        Some(format!("{name}: ({}, {})", format_number(x), format_number(y)))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            self.dirty.clear();
            return;
        }
        let (x, y) = self.tool.position();
        let Some(center) = mapper.map(x, y) else {
            return;
        };
        let width = self.line_width;
        let color = self.color;
        ctx.draw_line(
            Point::from_f32(center.0 - CROSS_HALF, center.1),
            Point::from_f32(center.0 + CROSS_HALF, center.1),
            width,
            color,
        );
        ctx.draw_line(
            Point::from_f32(center.0, center.1 - CROSS_HALF),
            Point::from_f32(center.0, center.1 + CROSS_HALF),
            width,
            color,
        );
        ctx.draw_circle(to_core_point(center), HANDLE_RADIUS, color);
        if !self.label.is_empty() {
            ctx.draw_text(
                &self.label,
                Point::from_f32(center.0 + 6.0, center.1 - 6.0),
                LABEL_FONT_SIZE,
                color,
            );
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

/// Drawable horizontal or vertical line annotation with a value signal.
pub struct DragLineAnnotation {
    title: String,
    visible: bool,
    label: String,
    color: Color,
    line_width: f32,
    tool: DragLineTool,
    dirty: DirtyFlag,
    /// Emitted with the line's coordinate after each drag movement.
    pub value_changed: Signal1<f64>,
}

impl DragLineAnnotation {
    /// Creates a visible line annotation with an orientation and coordinate.
    pub fn new(orientation: LineOrientation, coordinate: f64) -> Self {
        Self {
            title: "Drag line".to_string(),
            visible: true,
            label: String::new(),
            color: DEFAULT_COLOR,
            line_width: DEFAULT_LINE_WIDTH,
            tool: DragLineTool::new(orientation, coordinate),
            dirty: DirtyFlag::new(),
            value_changed: Signal1::new(),
        }
    }

    /// Builder helper setting the item title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Builder helper setting the optional text label.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.set_label(label);
        self
    }

    /// Builder helper setting the annotation colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Builder helper setting the stroke width.
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.set_line_width(width);
        self
    }

    /// Builder helper setting the data-space clamp bounds.
    pub fn with_bounds(mut self, bounds: Interval) -> Self {
        self.tool = self.tool.clone().with_bounds(bounds);
        self
    }

    /// The optional annotation label.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Sets the optional annotation label.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
        self.dirty.mark();
    }

    /// The annotation colour.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the annotation colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// The stroke width in pixels.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Sets the stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = sanitize_width(width);
        self.dirty.mark();
    }

    /// The line orientation.
    pub fn orientation(&self) -> LineOrientation {
        self.tool.orientation()
    }

    /// The line coordinate (`y` for horizontal, `x` for vertical).
    pub fn coordinate(&self) -> f64 {
        self.tool.coordinate()
    }

    /// Sets the line coordinate through the wrapped tool.
    pub fn set_coordinate(&mut self, coordinate: f64) {
        self.tool.set_coordinate(coordinate);
        self.dirty.mark();
    }

    /// The wrapped drag tool.
    pub fn tool(&self) -> &DragLineTool {
        &self.tool
    }

    /// Mutable access to the wrapped drag tool.
    pub fn tool_mut(&mut self) -> &mut DragLineTool {
        &mut self.tool
    }

    /// Current feedback state.
    pub fn state(&self) -> DragToolState {
        self.tool.state()
    }

    /// Whether `pointer` is within `tolerance` of the line.
    pub fn hit_test(&self, pointer: (f64, f64), tolerance: f64) -> bool {
        self.tool.hit_test(pointer, tolerance)
    }

    /// Updates hover feedback, reporting the state.
    pub fn hover(&mut self, hit: bool) -> DragToolState {
        let before = self.tool.state();
        let state = self.tool.hover(hit);
        if state != before {
            self.dirty.mark();
        }
        state
    }

    /// Begins dragging when the pointer hits the line.
    pub fn press(&mut self, pointer: (f64, f64), tolerance: f64) -> bool {
        let changed = self.tool.press(pointer, tolerance);
        if changed {
            self.dirty.mark();
        }
        changed
    }

    /// Moves the line while dragging and emits `value_changed`.
    pub fn drag(&mut self, pointer: (f64, f64)) -> Option<DragPosition> {
        let result = self.tool.drag(pointer);
        match result {
            Some(DragPosition::HorizontalLine { y }) => self.value_changed.emit(y),
            Some(DragPosition::VerticalLine { x }) => self.value_changed.emit(x),
            _ => {}
        }
        if result.is_some() {
            self.dirty.mark();
        }
        result
    }

    /// Ends the drag, returning the final position when it moved.
    pub fn release(&mut self) -> Option<DragPosition> {
        let before = self.tool.state();
        let result = self.tool.release();
        if self.tool.state() != before {
            self.dirty.mark();
        }
        result
    }

    /// Cancels the drag and restores the original coordinate.
    pub fn cancel(&mut self) -> bool {
        let changed = self.tool.cancel();
        if changed {
            self.dirty.mark();
        }
        changed
    }
}

impl PlotItem for DragLineAnnotation {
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

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        None
    }

    fn legend_label(&self) -> Option<&str> {
        (!self.label.is_empty()).then_some(self.label.as_str())
    }

    fn tooltip(&self, _x: f64, _y: f64) -> Option<String> {
        let name = if self.label.is_empty() { "line" } else { self.label.as_str() };
        let axis = match self.tool.orientation() {
            LineOrientation::Horizontal => "y",
            LineOrientation::Vertical => "x",
        };
        Some(format!("{name}: {axis} = {}", format_number(self.tool.coordinate())))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            self.dirty.clear();
            return;
        }
        let canvas = mapper.canvas();
        let left = canvas.x as f32;
        let top = canvas.y as f32;
        let right = left + canvas.width as f32;
        let bottom = top + canvas.height as f32;
        let width = self.line_width;
        let color = self.color;
        let handle = match self.tool.orientation() {
            LineOrientation::Horizontal => {
                let Some(py) = mapper.map_y(self.tool.coordinate()) else {
                    return;
                };
                ctx.draw_line(Point::from_f32(left, py), Point::from_f32(right, py), width, color);
                ((left + right) * 0.5, py)
            }
            LineOrientation::Vertical => {
                let Some(px) = mapper.map_x(self.tool.coordinate()) else {
                    return;
                };
                ctx.draw_line(Point::from_f32(px, top), Point::from_f32(px, bottom), width, color);
                (px, (top + bottom) * 0.5)
            }
        };
        ctx.draw_circle(to_core_point(handle), HANDLE_RADIUS, color);
        if !self.label.is_empty() {
            ctx.draw_text(
                &self.label,
                Point::from_f32(handle.0 + 6.0, handle.1 - 6.0),
                LABEL_FONT_SIZE,
                color,
            );
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

/// Drawable rectangle annotation with a rect signal.
pub struct DragRectAnnotation {
    title: String,
    visible: bool,
    label: String,
    color: Color,
    line_width: f32,
    tool: DragRectTool,
    dirty: DirtyFlag,
    /// Emitted with `(x, y, width, height)` after each drag movement.
    pub rect_changed: Signal1<(f64, f64, f64, f64)>,
}

impl DragRectAnnotation {
    /// Creates a visible rectangle annotation, normalising negative sizes.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            title: "Drag rect".to_string(),
            visible: true,
            label: String::new(),
            color: DEFAULT_COLOR,
            line_width: DEFAULT_LINE_WIDTH,
            tool: DragRectTool::new(x, y, width, height),
            dirty: DirtyFlag::new(),
            rect_changed: Signal1::new(),
        }
    }

    /// Builder helper setting the item title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Builder helper setting the optional text label.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.set_label(label);
        self
    }

    /// Builder helper setting the annotation colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Builder helper setting the stroke width.
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.set_line_width(width);
        self
    }

    /// Builder helper setting x/y data-space clamp bounds.
    pub fn with_bounds(mut self, x_bounds: Interval, y_bounds: Interval) -> Self {
        self.tool = self.tool.clone().with_bounds(x_bounds, y_bounds);
        self
    }

    /// The optional annotation label.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Sets the optional annotation label.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
        self.dirty.mark();
    }

    /// The annotation colour.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the annotation colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// The stroke width in pixels.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Sets the stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = sanitize_width(width);
        self.dirty.mark();
    }

    /// The rectangle `(x, y, width, height)`.
    pub fn rect(&self) -> (f64, f64, f64, f64) {
        self.tool.rect()
    }

    /// The wrapped drag tool.
    pub fn tool(&self) -> &DragRectTool {
        &self.tool
    }

    /// Mutable access to the wrapped drag tool.
    pub fn tool_mut(&mut self) -> &mut DragRectTool {
        &mut self.tool
    }

    /// Current feedback state.
    pub fn state(&self) -> DragToolState {
        self.tool.state()
    }

    /// Whether `pointer` lies inside the rectangle expanded by `tolerance`.
    pub fn hit_test(&self, pointer: (f64, f64), tolerance: f64) -> bool {
        self.tool.hit_test(pointer, tolerance)
    }

    /// Updates hover feedback, reporting the state.
    pub fn hover(&mut self, hit: bool) -> DragToolState {
        let before = self.tool.state();
        let state = self.tool.hover(hit);
        if state != before {
            self.dirty.mark();
        }
        state
    }

    /// Begins dragging when the pointer hits the rectangle.
    pub fn press(&mut self, pointer: (f64, f64), tolerance: f64) -> bool {
        let changed = self.tool.press(pointer, tolerance);
        if changed {
            self.dirty.mark();
        }
        changed
    }

    /// Moves the rectangle while dragging and emits `rect_changed`.
    pub fn drag(&mut self, pointer: (f64, f64)) -> Option<DragPosition> {
        let result = self.tool.drag(pointer);
        if let Some(DragPosition::Rect { x, y, width, height }) = result {
            self.rect_changed.emit((x, y, width, height));
            self.dirty.mark();
        }
        result
    }

    /// Ends the drag, returning the final rectangle when it moved.
    pub fn release(&mut self) -> Option<DragPosition> {
        let before = self.tool.state();
        let result = self.tool.release();
        if self.tool.state() != before {
            self.dirty.mark();
        }
        result
    }

    /// Cancels the drag and restores the original rectangle.
    pub fn cancel(&mut self) -> bool {
        let changed = self.tool.cancel();
        if changed {
            self.dirty.mark();
        }
        changed
    }
}

impl PlotItem for DragRectAnnotation {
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

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        Some(self.tool.rect())
    }

    fn legend_label(&self) -> Option<&str> {
        (!self.label.is_empty()).then_some(self.label.as_str())
    }

    fn tooltip(&self, _x: f64, _y: f64) -> Option<String> {
        let (x, y, width, height) = self.tool.rect();
        let name = if self.label.is_empty() { "rect" } else { self.label.as_str() };
        Some(format!(
            "{name}: ({}, {}, {}, {})",
            format_number(x),
            format_number(y),
            format_number(width),
            format_number(height)
        ))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            self.dirty.clear();
            return;
        }
        let (x, y, width, height) = self.tool.rect();
        let Some(a) = mapper.map(x, y) else {
            return;
        };
        let Some(b) = mapper.map(x + width, y + height) else {
            return;
        };
        let x0 = a.0.min(b.0);
        let y0 = a.1.min(b.1);
        let x1 = a.0.max(b.0);
        let y1 = a.1.max(b.1);
        if (x1 - x0).abs() <= f32::EPSILON || (y1 - y0).abs() <= f32::EPSILON {
            return;
        }
        let stroke = self.line_width;
        let color = self.color;
        ctx.draw_line(Point::from_f32(x0, y0), Point::from_f32(x1, y0), stroke, color);
        ctx.draw_line(Point::from_f32(x1, y0), Point::from_f32(x1, y1), stroke, color);
        ctx.draw_line(Point::from_f32(x1, y1), Point::from_f32(x0, y1), stroke, color);
        ctx.draw_line(Point::from_f32(x0, y1), Point::from_f32(x0, y0), stroke, color);
        for corner in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            ctx.draw_circle(to_core_point(corner), HANDLE_RADIUS, color);
        }
        if !self.label.is_empty() {
            ctx.draw_text(&self.label, Point::from_f32(x0 + 6.0, y0 - 6.0), LABEL_FONT_SIZE, color);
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
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::compat::{lock, Arc, Mutex};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn point_annotation_drags_emits_and_draws() {
        let mut annotation = DragPointAnnotation::new(5.0, 5.0)
            .with_label("anchor")
            .with_bounds(Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&received);
        annotation.position_changed.connect(move |value| {
            lock(&sink).push(*value);
        });
        assert_eq!(annotation.title(), "Drag point");
        assert_eq!(annotation.bounding_rect(), Some((5.0, 5.0, 0.0, 0.0)));
        assert!(annotation.hit_test((5.5, 5.0), 1.0));
        assert!(!annotation.hit_test((20.0, 5.0), 1.0));
        assert!(annotation.press((5.0, 5.0), 1.0));
        let moved = annotation.drag((30.0, -5.0)).expect("clamped move");
        assert_eq!(moved, DragPosition::Point { x: 10.0, y: 0.0 });
        assert_eq!(annotation.release(), Some(DragPosition::Point { x: 10.0, y: 0.0 }));
        assert_eq!(*lock(&received), vec![(10.0, 0.0)]);

        let mut ctx = MemoryChartContext::default();
        annotation.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("circle:")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("line:")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:anchor")));
        assert!(annotation.tooltip(0.0, 0.0).unwrap().contains("anchor"));
        annotation.set_visible(false);
        let mut hidden = MemoryChartContext::default();
        annotation.draw(&mapper(), &mut hidden);
        assert!(hidden.commands.is_empty());
    }

    #[test]
    fn line_annotation_drags_emits_and_draws_both_orientations() {
        let mut horizontal =
            DragLineAnnotation::new(LineOrientation::Horizontal, 5.0).with_label("limit");
        let values = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&values);
        horizontal.value_changed.connect(move |value| {
            lock(&sink).push(*value);
        });
        assert!(horizontal.hit_test((100.0, 5.2), 0.5));
        assert!(horizontal.press((100.0, 5.0), 0.5));
        assert_eq!(horizontal.drag((0.0, 8.0)), Some(DragPosition::HorizontalLine { y: 8.0 }));
        assert_eq!(horizontal.release(), Some(DragPosition::HorizontalLine { y: 8.0 }));
        assert_eq!(*lock(&values), vec![8.0]);

        let mut ctx = MemoryChartContext::default();
        horizontal.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("line:0,")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("circle:")));

        let vertical = DragLineAnnotation::new(LineOrientation::Vertical, 3.0);
        assert_eq!(vertical.tooltip(0.0, 0.0).as_deref(), Some("line: x = 3"));
        let mut vctx = MemoryChartContext::default();
        vertical.draw(&mapper(), &mut vctx);
        assert!(vctx.commands.iter().any(|c| c.starts_with("line:")));
        assert!(vertical.bounding_rect().is_none());
    }

    #[test]
    fn rect_annotation_drags_emits_and_draws_handles() {
        let mut annotation = DragRectAnnotation::new(2.0, 2.0, 2.0, 2.0)
            .with_title("box")
            .with_label("target")
            .with_bounds(Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        let rects = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&rects);
        annotation.rect_changed.connect(move |value| {
            lock(&sink).push(*value);
        });
        assert_eq!(annotation.title(), "box");
        assert_eq!(annotation.bounding_rect(), Some((2.0, 2.0, 2.0, 2.0)));
        assert!(annotation.hit_test((3.0, 3.0), 0.0));
        assert!(annotation.press((2.5, 2.5), 0.5));
        assert_eq!(
            annotation.drag((50.0, 50.0)),
            Some(DragPosition::Rect { x: 8.0, y: 8.0, width: 2.0, height: 2.0 })
        );
        assert_eq!(
            annotation.release(),
            Some(DragPosition::Rect { x: 8.0, y: 8.0, width: 2.0, height: 2.0 })
        );
        assert_eq!(*lock(&rects), vec![(8.0, 8.0, 2.0, 2.0)]);

        let mut ctx = MemoryChartContext::default();
        annotation.draw(&mapper(), &mut ctx);
        let lines = ctx.commands.iter().filter(|c| c.starts_with("line:")).count();
        let circles = ctx.commands.iter().filter(|c| c.starts_with("circle:")).count();
        assert_eq!(lines, 4);
        assert_eq!(circles, 4);
        assert!(annotation.tooltip(0.0, 0.0).unwrap().contains("target"));
    }
}
