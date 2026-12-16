// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Draggable annotation tools: point, horizontal/vertical line and rectangle.
//!
//! Each tool exposes a three-state feedback machine (`Idle` / `Hover` /
//! `Pressed`), updates its data-space position while dragging, clamps ranges to
//! optional bounds, and reports the final position on release.

use crate::base::Interval;

/// Three-state pointer feedback of a drag tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragToolState {
    /// No pointer over the annotation.
    #[default]
    Idle,
    /// Pointer is hovering the annotation.
    Hover,
    /// Pointer pressed and dragging the annotation.
    Pressed,
}

/// Line orientation of [`DragLineTool`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineOrientation {
    /// Horizontal line (dragged along y).
    Horizontal,
    /// Vertical line (dragged along x).
    Vertical,
}

/// Data-space position reported after a drag update or release.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragPosition {
    /// A draggable point.
    Point {
        /// X coordinate.
        x: f64,
        /// Y coordinate.
        y: f64,
    },
    /// A horizontal line at `y`.
    HorizontalLine {
        /// Line y coordinate.
        y: f64,
    },
    /// A vertical line at `x`.
    VerticalLine {
        /// Line x coordinate.
        x: f64,
    },
    /// An axis-aligned rectangle.
    Rect {
        /// Left edge.
        x: f64,
        /// Top edge.
        y: f64,
        /// Width.
        width: f64,
        /// Height.
        height: f64,
    },
}

fn clamp_optional(value: f64, bounds: Option<Interval>) -> f64 {
    match bounds.filter(Interval::is_valid) {
        Some(interval) => value.clamp(interval.min, interval.max),
        None => value,
    }
}

/// Draggable point annotation.
#[derive(Debug, Clone, PartialEq)]
pub struct DragPointTool {
    position: (f64, f64),
    bounds: Option<(Interval, Interval)>,
    state: DragToolState,
    grab_offset: (f64, f64),
    original: (f64, f64),
    moved: bool,
}

impl DragPointTool {
    /// Creates an idle point tool at `(x, y)`.
    pub fn new(x: f64, y: f64) -> Self {
        let x = if x.is_finite() { x } else { 0.0 };
        let y = if y.is_finite() { y } else { 0.0 };
        Self {
            position: (x, y),
            bounds: None,
            state: DragToolState::Idle,
            grab_offset: (0.0, 0.0),
            original: (x, y),
            moved: false,
        }
    }

    /// Builder helper setting x/y clamp bounds.
    pub fn with_bounds(mut self, x_bounds: Interval, y_bounds: Interval) -> Self {
        self.bounds = Some((x_bounds, y_bounds));
        self
    }

    /// Current position.
    pub fn position(&self) -> (f64, f64) {
        self.position
    }

    /// Sets the position (clamped to bounds).
    pub fn set_position(&mut self, x: f64, y: f64) {
        self.position = (self.clamp_x(x), self.clamp_y(y));
    }

    /// Current feedback state.
    pub fn state(&self) -> DragToolState {
        self.state
    }

    /// Updates hover feedback when the pointer enters/leaves the hit radius.
    pub fn hover(&mut self, hit: bool) -> DragToolState {
        if self.state != DragToolState::Pressed {
            self.state = if hit { DragToolState::Hover } else { DragToolState::Idle };
        }
        self.state
    }

    /// Whether the pointer is within `tolerance` of the point.
    pub fn hit_test(&self, pointer: (f64, f64), tolerance: f64) -> bool {
        if !pointer.0.is_finite()
            || !pointer.1.is_finite()
            || !tolerance.is_finite()
            || tolerance < 0.0
        {
            return false;
        }
        let dx = pointer.0 - self.position.0;
        let dy = pointer.1 - self.position.1;
        (dx * dx + dy * dy).sqrt() <= tolerance
    }

    /// Begins dragging when the pointer hits the point.
    pub fn press(&mut self, pointer: (f64, f64), tolerance: f64) -> bool {
        if self.state == DragToolState::Pressed || !self.hit_test(pointer, tolerance) {
            return false;
        }
        self.state = DragToolState::Pressed;
        self.grab_offset = (pointer.0 - self.position.0, pointer.1 - self.position.1);
        self.original = self.position;
        self.moved = false;
        true
    }

    /// Updates the position while dragging.
    pub fn drag(&mut self, pointer: (f64, f64)) -> Option<DragPosition> {
        if self.state != DragToolState::Pressed || !pointer.0.is_finite() || !pointer.1.is_finite()
        {
            return None;
        }
        let next = (
            self.clamp_x(pointer.0 - self.grab_offset.0),
            self.clamp_y(pointer.1 - self.grab_offset.1),
        );
        if next != self.position {
            self.position = next;
            self.moved = true;
            Some(DragPosition::Point { x: next.0, y: next.1 })
        } else {
            None
        }
    }

    /// Ends the drag, returning the new position when it moved.
    pub fn release(&mut self) -> Option<DragPosition> {
        if self.state != DragToolState::Pressed {
            return None;
        }
        self.state = DragToolState::Idle;
        if self.moved {
            Some(DragPosition::Point { x: self.position.0, y: self.position.1 })
        } else {
            None
        }
    }

    /// Cancels the drag and restores the original position.
    pub fn cancel(&mut self) -> bool {
        let changed = self.position != self.original;
        if self.state == DragToolState::Pressed {
            self.position = self.original;
        }
        self.state = DragToolState::Idle;
        self.moved = false;
        changed
    }

    fn clamp_x(&self, value: f64) -> f64 {
        clamp_optional(value, self.bounds.map(|(x, _)| x))
    }

    fn clamp_y(&self, value: f64) -> f64 {
        clamp_optional(value, self.bounds.map(|(_, y)| y))
    }
}

/// Draggable horizontal or vertical line annotation.
#[derive(Debug, Clone, PartialEq)]
pub struct DragLineTool {
    orientation: LineOrientation,
    coordinate: f64,
    bounds: Option<Interval>,
    state: DragToolState,
    grab_offset: f64,
    original: f64,
    moved: bool,
}

impl DragLineTool {
    /// Creates an idle line tool at `coordinate` with an orientation.
    pub fn new(orientation: LineOrientation, coordinate: f64) -> Self {
        let coordinate = if coordinate.is_finite() { coordinate } else { 0.0 };
        Self {
            orientation,
            coordinate,
            bounds: None,
            state: DragToolState::Idle,
            grab_offset: 0.0,
            original: coordinate,
            moved: false,
        }
    }

    /// Builder helper setting the clamp bounds.
    pub fn with_bounds(mut self, bounds: Interval) -> Self {
        self.bounds = bounds.is_valid().then_some(bounds);
        self
    }

    /// The line orientation.
    pub fn orientation(&self) -> LineOrientation {
        self.orientation
    }

    /// The line coordinate (`y` for horizontal, `x` for vertical).
    pub fn coordinate(&self) -> f64 {
        self.coordinate
    }

    /// Sets the line coordinate (clamped to bounds).
    pub fn set_coordinate(&mut self, coordinate: f64) {
        if coordinate.is_finite() {
            self.coordinate = clamp_optional(coordinate, self.bounds);
        }
    }

    /// Current feedback state.
    pub fn state(&self) -> DragToolState {
        self.state
    }

    /// Updates hover feedback.
    pub fn hover(&mut self, hit: bool) -> DragToolState {
        if self.state != DragToolState::Pressed {
            self.state = if hit { DragToolState::Hover } else { DragToolState::Idle };
        }
        self.state
    }

    /// Whether the pointer is within `tolerance` of the line's coordinate.
    pub fn hit_test(&self, pointer: (f64, f64), tolerance: f64) -> bool {
        if !pointer.0.is_finite()
            || !pointer.1.is_finite()
            || !tolerance.is_finite()
            || tolerance < 0.0
        {
            return false;
        }
        let value = self.pointer_coordinate(pointer);
        (value - self.coordinate).abs() <= tolerance
    }

    /// Begins dragging when the pointer hits the line.
    pub fn press(&mut self, pointer: (f64, f64), tolerance: f64) -> bool {
        if self.state == DragToolState::Pressed || !self.hit_test(pointer, tolerance) {
            return false;
        }
        self.state = DragToolState::Pressed;
        self.grab_offset = self.pointer_coordinate(pointer) - self.coordinate;
        self.original = self.coordinate;
        self.moved = false;
        true
    }

    /// Updates the line coordinate while dragging.
    pub fn drag(&mut self, pointer: (f64, f64)) -> Option<DragPosition> {
        if self.state != DragToolState::Pressed || !pointer.0.is_finite() || !pointer.1.is_finite()
        {
            return None;
        }
        let next = clamp_optional(self.pointer_coordinate(pointer) - self.grab_offset, self.bounds);
        if next == self.coordinate {
            return None;
        }
        self.coordinate = next;
        self.moved = true;
        Some(self.position_variant())
    }

    /// Ends the drag, returning the new position when it moved.
    pub fn release(&mut self) -> Option<DragPosition> {
        if self.state != DragToolState::Pressed {
            return None;
        }
        self.state = DragToolState::Idle;
        self.moved.then(|| self.position_variant())
    }

    /// Cancels the drag and restores the original coordinate.
    pub fn cancel(&mut self) -> bool {
        let changed = self.coordinate != self.original;
        if self.state == DragToolState::Pressed {
            self.coordinate = self.original;
        }
        self.state = DragToolState::Idle;
        self.moved = false;
        changed
    }

    fn pointer_coordinate(&self, pointer: (f64, f64)) -> f64 {
        match self.orientation {
            LineOrientation::Horizontal => pointer.1,
            LineOrientation::Vertical => pointer.0,
        }
    }

    fn position_variant(&self) -> DragPosition {
        match self.orientation {
            LineOrientation::Horizontal => DragPosition::HorizontalLine { y: self.coordinate },
            LineOrientation::Vertical => DragPosition::VerticalLine { x: self.coordinate },
        }
    }
}

/// Draggable rectangle annotation; dragging moves the whole rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct DragRectTool {
    rect: (f64, f64, f64, f64),
    bounds: Option<(Interval, Interval)>,
    state: DragToolState,
    grab_offset: (f64, f64),
    original: (f64, f64, f64, f64),
    moved: bool,
}

impl DragRectTool {
    /// Creates an idle rectangle tool, normalising negative sizes.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        let rect = normalize_rect(x, y, width, height);
        Self {
            rect,
            bounds: None,
            state: DragToolState::Idle,
            grab_offset: (0.0, 0.0),
            original: rect,
            moved: false,
        }
    }

    /// Builder helper setting x/y clamp bounds.
    pub fn with_bounds(mut self, x_bounds: Interval, y_bounds: Interval) -> Self {
        self.bounds = Some((x_bounds, y_bounds));
        self
    }

    /// The rectangle `(x, y, width, height)`.
    pub fn rect(&self) -> (f64, f64, f64, f64) {
        self.rect
    }

    /// Current feedback state.
    pub fn state(&self) -> DragToolState {
        self.state
    }

    /// Updates hover feedback.
    pub fn hover(&mut self, hit: bool) -> DragToolState {
        if self.state != DragToolState::Pressed {
            self.state = if hit { DragToolState::Hover } else { DragToolState::Idle };
        }
        self.state
    }

    /// Whether the pointer lies inside the rectangle expanded by `tolerance`.
    pub fn hit_test(&self, pointer: (f64, f64), tolerance: f64) -> bool {
        if !pointer.0.is_finite()
            || !pointer.1.is_finite()
            || !tolerance.is_finite()
            || tolerance < 0.0
        {
            return false;
        }
        let (x, y, width, height) = self.rect;
        pointer.0 >= x - tolerance
            && pointer.0 <= x + width + tolerance
            && pointer.1 >= y - tolerance
            && pointer.1 <= y + height + tolerance
    }

    /// Begins dragging when the pointer hits the rectangle.
    pub fn press(&mut self, pointer: (f64, f64), tolerance: f64) -> bool {
        if self.state == DragToolState::Pressed || !self.hit_test(pointer, tolerance) {
            return false;
        }
        self.state = DragToolState::Pressed;
        self.grab_offset = (pointer.0 - self.rect.0, pointer.1 - self.rect.1);
        self.original = self.rect;
        self.moved = false;
        true
    }

    /// Moves the rectangle while dragging, clamping it inside bounds.
    pub fn drag(&mut self, pointer: (f64, f64)) -> Option<DragPosition> {
        if self.state != DragToolState::Pressed || !pointer.0.is_finite() || !pointer.1.is_finite()
        {
            return None;
        }
        let (_, _, width, height) = self.rect;
        let mut next_x = pointer.0 - self.grab_offset.0;
        let mut next_y = pointer.1 - self.grab_offset.1;
        if let Some((x_bounds, _)) = self.bounds.filter(|(x, y)| x.is_valid() && y.is_valid()) {
            let max_x = (x_bounds.max - width).max(x_bounds.min);
            next_x = next_x.clamp(x_bounds.min, max_x);
        }
        if let Some((_, y_bounds)) = self.bounds.filter(|(x, y)| x.is_valid() && y.is_valid()) {
            let max_y = (y_bounds.max - height).max(y_bounds.min);
            next_y = next_y.clamp(y_bounds.min, max_y);
        }
        if (next_x, next_y) == (self.rect.0, self.rect.1) {
            return None;
        }
        self.rect = (next_x, next_y, width, height);
        self.moved = true;
        Some(DragPosition::Rect { x: next_x, y: next_y, width, height })
    }

    /// Ends the drag, returning the new rectangle when it moved.
    pub fn release(&mut self) -> Option<DragPosition> {
        if self.state != DragToolState::Pressed {
            return None;
        }
        self.state = DragToolState::Idle;
        let (x, y, width, height) = self.rect;
        self.moved.then_some(DragPosition::Rect { x, y, width, height })
    }

    /// Cancels the drag and restores the original rectangle.
    pub fn cancel(&mut self) -> bool {
        let changed = self.rect != self.original;
        if self.state == DragToolState::Pressed {
            self.rect = self.original;
        }
        self.state = DragToolState::Idle;
        self.moved = false;
        changed
    }
}

fn normalize_rect(x: f64, y: f64, width: f64, height: f64) -> (f64, f64, f64, f64) {
    let x = if x.is_finite() { x } else { 0.0 };
    let y = if y.is_finite() { y } else { 0.0 };
    let width = if width.is_finite() { width } else { 0.0 };
    let height = if height.is_finite() { height } else { 0.0 };
    let left = x.min(x + width);
    let top = y.min(y + height);
    (left, top, width.abs(), height.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_tool_updates_clamps_and_cancels() {
        let mut tool = DragPointTool::new(5.0, 5.0)
            .with_bounds(Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        assert_eq!(tool.hover(false), DragToolState::Idle);
        assert_eq!(tool.hover(true), DragToolState::Hover);
        assert!(tool.hit_test((5.5, 5.0), 1.0));
        assert!(!tool.hit_test((20.0, 5.0), 1.0));
        assert!(!tool.press((20.0, 5.0), 1.0), "miss leaves the state untouched");
        assert_eq!(tool.state(), DragToolState::Hover);

        assert!(tool.press((5.0, 5.0), 1.0));
        assert_eq!(tool.state(), DragToolState::Pressed);
        assert_eq!(tool.drag((20.0, -5.0)), Some(DragPosition::Point { x: 10.0, y: 0.0 }));
        assert_eq!(tool.state(), DragToolState::Pressed);
        assert_eq!(tool.release(), Some(DragPosition::Point { x: 10.0, y: 0.0 }));
        assert_eq!(tool.state(), DragToolState::Idle);
        assert_eq!(tool.release(), None);

        assert!(tool.press((10.0, 0.0), 1.0));
        assert_eq!(tool.drag((7.0, 7.0)), Some(DragPosition::Point { x: 7.0, y: 7.0 }));
        assert!(tool.cancel());
        assert_eq!(tool.position(), (10.0, 0.0));
        assert_eq!(tool.state(), DragToolState::Idle);
        assert!(!tool.cancel());
        assert!(!tool.drag((1.0, 1.0)).is_some());
        let nan = DragPointTool::new(f64::NAN, f64::INFINITY);
        assert_eq!(nan.position(), (0.0, 0.0));
    }

    #[test]
    fn line_tools_respect_direction_clamp_and_cancel() {
        let mut horizontal = DragLineTool::new(LineOrientation::Horizontal, 5.0)
            .with_bounds(Interval::new(0.0, 10.0));
        assert_eq!(horizontal.orientation(), LineOrientation::Horizontal);
        assert!(horizontal.hit_test((100.0, 5.2), 0.5), "only y distance matters");
        assert!(horizontal.press((100.0, 5.2), 0.5));
        assert_eq!(horizontal.drag((0.0, 12.0)), Some(DragPosition::HorizontalLine { y: 10.0 }));
        assert_eq!(horizontal.drag((0.0, 12.0)), None);
        assert!(horizontal.cancel());
        assert_eq!(horizontal.coordinate(), 5.0);

        let mut vertical =
            DragLineTool::new(LineOrientation::Vertical, 4.0).with_bounds(Interval::new(0.0, 8.0));
        assert!(vertical.hit_test((4.1, 999.0), 0.5));
        assert!(vertical.press((4.0, 0.0), 0.5));
        assert_eq!(vertical.drag((-3.0, 0.0)), Some(DragPosition::VerticalLine { x: 0.0 }));
        assert_eq!(vertical.release(), Some(DragPosition::VerticalLine { x: 0.0 }));
        assert!(!vertical.press((99.0, 0.0), 0.5));
        assert!(!vertical.hit_test((f64::NAN, 0.0), 1.0));
    }

    #[test]
    fn rect_tool_moves_clamps_and_handles_miss() {
        let mut tool = DragRectTool::new(4.0, 4.0, 2.0, 2.0)
            .with_bounds(Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        assert_eq!(tool.hover(true), DragToolState::Hover);
        assert!(tool.hit_test((5.0, 5.0), 0.0));
        assert!(!tool.press((50.0, 50.0), 0.5), "no hit falls back without change");
        assert_eq!(tool.rect(), (4.0, 4.0, 2.0, 2.0));
        assert!(tool.press((4.5, 4.5), 0.5));
        assert_eq!(
            tool.drag((100.0, 100.0)),
            Some(DragPosition::Rect { x: 8.0, y: 8.0, width: 2.0, height: 2.0 })
        );
        assert_eq!(
            tool.release(),
            Some(DragPosition::Rect { x: 8.0, y: 8.0, width: 2.0, height: 2.0 })
        );
        assert_eq!(tool.state(), DragToolState::Idle);

        assert!(tool.press((8.5, 8.5), 0.5));
        let _ = tool.drag((0.0, 0.0));
        assert!(tool.cancel());
        assert_eq!(tool.rect(), (8.0, 8.0, 2.0, 2.0));
        let normalized = DragRectTool::new(5.0, 5.0, -2.0, -3.0);
        assert_eq!(normalized.rect(), (3.0, 2.0, 2.0, 3.0));
        assert!(!normalized.hit_test((f64::NAN, 0.0), 1.0));
    }
}
