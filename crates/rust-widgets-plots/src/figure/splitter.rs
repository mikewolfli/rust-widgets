// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Figure splitter — a draggable split ratio clamped to configured bounds.

use rust_widgets::core::{Point, Rect};
use rust_widgets::event::{mouse_button, Event};

/// The axis along which a [`FigureSplitter`] divides its area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitOrientation {
    /// Splits width into a left and a right pane (vertical divider).
    #[default]
    Horizontal,
    /// Splits height into a top and a bottom pane (horizontal divider).
    Vertical,
}

/// A draggable split ratio between two panes.
///
/// The ratio is always kept within `minimum_ratio ..= maximum_ratio`. Pointer drags update it
/// relative to the configured area, while [`Self::drag_by_pixels`] supports callers that already
/// know the pixel delta and span.
#[derive(Debug, Clone, PartialEq)]
pub struct FigureSplitter {
    orientation: SplitOrientation,
    ratio: f64,
    minimum_ratio: f64,
    maximum_ratio: f64,
    area: Rect,
    dragging: bool,
}

/// Half-width of the painted divider band.
pub const SPLITTER_HANDLE_RADIUS: i32 = 3;

impl FigureSplitter {
    /// Creates a splitter at ratio `0.5` with bounds `0.1 ..= 0.9` and no area yet.
    pub fn new(orientation: SplitOrientation) -> Self {
        Self {
            orientation,
            ratio: 0.5,
            minimum_ratio: 0.1,
            maximum_ratio: 0.9,
            area: Rect::new(0, 0, 0, 0),
            dragging: false,
        }
    }

    /// Creates a splitter with an explicit area for pointer interaction.
    pub fn with_area(orientation: SplitOrientation, area: Rect) -> Self {
        let mut splitter = Self::new(orientation);
        splitter.area = area;
        splitter
    }

    /// The split axis.
    pub fn orientation(&self) -> SplitOrientation {
        self.orientation
    }

    /// The current split ratio in `0.0 ..= 1.0`.
    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    /// The lower clamp bound for the ratio.
    pub fn minimum_ratio(&self) -> f64 {
        self.minimum_ratio
    }

    /// The upper clamp bound for the ratio.
    pub fn maximum_ratio(&self) -> f64 {
        self.maximum_ratio
    }

    /// The area the splitter divides.
    pub fn area(&self) -> Rect {
        self.area
    }

    /// Whether a pointer drag is active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Sets the split area.
    pub fn set_area(&mut self, area: Rect) {
        self.area = area;
    }

    /// Sets the ratio, clamped into the configured bounds.
    pub fn set_ratio(&mut self, ratio: f64) {
        let ratio = if ratio.is_nan() {
            self.minimum_ratio
        } else {
            ratio.clamp(self.minimum_ratio, self.maximum_ratio)
        };
        self.ratio = ratio;
    }

    /// Sets the lower clamp bound. A bound above the maximum is clamped to the maximum.
    pub fn set_minimum_ratio(&mut self, minimum: f64) {
        if !minimum.is_finite() {
            return;
        }
        self.minimum_ratio = minimum.clamp(0.0, self.maximum_ratio);
        self.ratio = self.ratio.clamp(self.minimum_ratio, self.maximum_ratio);
    }

    /// Sets the upper clamp bound. A bound below the minimum is clamped to the minimum.
    pub fn set_maximum_ratio(&mut self, maximum: f64) {
        if !maximum.is_finite() {
            return;
        }
        self.maximum_ratio = maximum.clamp(self.minimum_ratio, 1.0);
        self.ratio = self.ratio.clamp(self.minimum_ratio, self.maximum_ratio);
    }

    /// Sets both clamp bounds in one call, preserving `minimum <= maximum`.
    pub fn set_ratio_bounds(&mut self, minimum: f64, maximum: f64) {
        if !minimum.is_finite() || !maximum.is_finite() {
            return;
        }
        let minimum = minimum.clamp(0.0, 1.0);
        let maximum = maximum.clamp(minimum, 1.0);
        self.minimum_ratio = minimum;
        self.maximum_ratio = maximum;
        self.ratio = self.ratio.clamp(self.minimum_ratio, self.maximum_ratio);
    }

    /// The divider's pixel position along the split axis.
    pub fn split_position(&self) -> i32 {
        if self.orientation == SplitOrientation::Horizontal {
            self.area.x + (self.area.width as f64 * self.ratio).round() as i32
        } else {
            self.area.y + (self.area.height as f64 * self.ratio).round() as i32
        }
    }

    /// The divider hit rectangle, centred on the split position.
    pub fn divider_rect(&self) -> Rect {
        match self.orientation {
            SplitOrientation::Horizontal => Rect::new(
                self.split_position() - SPLITTER_HANDLE_RADIUS,
                self.area.y,
                (SPLITTER_HANDLE_RADIUS * 2 + 1) as u32,
                self.area.height,
            ),
            SplitOrientation::Vertical => Rect::new(
                self.area.x,
                self.split_position() - SPLITTER_HANDLE_RADIUS,
                self.area.width,
                (SPLITTER_HANDLE_RADIUS * 2 + 1) as u32,
            ),
        }
    }

    /// Divides `area` into the first and second pane according to the split orientation.
    pub fn panes(&self, area: Rect) -> (Rect, Rect) {
        match self.orientation {
            SplitOrientation::Horizontal => {
                let first = (area.width as f64 * self.ratio).round().max(0.0) as u32;
                let first = first.min(area.width);
                (
                    Rect::new(area.x, area.y, first, area.height),
                    Rect::new(area.x + first as i32, area.y, area.width - first, area.height),
                )
            }
            SplitOrientation::Vertical => {
                let first = (area.height as f64 * self.ratio).round().max(0.0) as u32;
                let first = first.min(area.height);
                (
                    Rect::new(area.x, area.y, area.width, first),
                    Rect::new(area.x, area.y + first as i32, area.width, area.height - first),
                )
            }
        }
    }

    /// Starts a drag when `pos` is inside the splitter's area.
    pub fn begin_drag(&mut self, pos: Point) -> bool {
        if self.area.width == 0 || self.area.height == 0 || !self.area.contains_point(pos) {
            return false;
        }
        self.dragging = true;
        self.drag_to(pos);
        true
    }

    /// Updates the ratio from a pointer position. A zero-size area is ignored.
    pub fn drag_to(&mut self, pos: Point) {
        if !self.dragging {
            return;
        }
        match self.orientation {
            SplitOrientation::Horizontal if self.area.width > 0 => {
                let ratio = (pos.x - self.area.x) as f64 / self.area.width as f64;
                self.set_ratio(ratio);
            }
            SplitOrientation::Vertical if self.area.height > 0 => {
                let ratio = (pos.y - self.area.y) as f64 / self.area.height as f64;
                self.set_ratio(ratio);
            }
            _ => {}
        }
    }

    /// Ends an active drag.
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// Moves the ratio by a pixel delta over a total span in pixels, clamped to the bounds.
    pub fn drag_by_pixels(&mut self, delta_pixels: i32, span_pixels: u32) {
        if span_pixels == 0 {
            return;
        }
        let next = self.ratio + delta_pixels as f64 / span_pixels as f64;
        self.set_ratio(next);
    }

    /// Handles the primary mouse press/move/release sequence for a headless splitter.
    pub fn handle_event(&mut self, event: &Event) {
        match event {
            Event::MousePress { pos, button, .. } if *button == mouse_button::PRIMARY => {
                self.begin_drag(*pos);
            }
            Event::MouseMove { pos } => self.drag_to(*pos),
            Event::MouseRelease { button, .. } if *button == mouse_button::PRIMARY => {
                self.end_drag();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_clamps_to_minimum_and_maximum() {
        let mut splitter =
            FigureSplitter::with_area(SplitOrientation::Horizontal, Rect::new(0, 0, 200, 100));
        splitter.set_ratio_bounds(0.2, 0.8);
        splitter.set_ratio(0.8);
        assert_eq!(splitter.ratio(), 0.8);
        splitter.set_ratio(1.5);
        assert_eq!(splitter.ratio(), 0.8);
        splitter.set_ratio(-0.5);
        assert_eq!(splitter.ratio(), 0.2);
        splitter.set_ratio(f64::NAN);
        assert_eq!(splitter.ratio(), 0.2);
    }

    #[test]
    fn pointer_drag_updates_the_ratio_and_ends() {
        let mut splitter =
            FigureSplitter::with_area(SplitOrientation::Horizontal, Rect::new(0, 0, 200, 100));
        assert!(splitter.begin_drag(Point::new(100, 50)));
        assert!(splitter.is_dragging());
        assert!((splitter.ratio() - 0.5).abs() < 1e-9);
        splitter.drag_to(Point::new(160, 50));
        assert!((splitter.ratio() - 0.8).abs() < 1e-9);
        splitter.drag_to(Point::new(250, 50));
        assert!((splitter.ratio() - 0.9).abs() < 1e-9, "clamped at max bound");
        splitter.end_drag();
        assert!(!splitter.is_dragging());
        splitter.drag_to(Point::new(20, 50));
        assert!((splitter.ratio() - 0.9).abs() < 1e-9, "a released splitter ignores moves");
    }

    #[test]
    fn event_driving_and_pixel_delta_respect_orientation_and_bounds() {
        let mut splitter =
            FigureSplitter::with_area(SplitOrientation::Vertical, Rect::new(0, 0, 100, 200));
        splitter.handle_event(&Event::mouse_press(50, 100, 1));
        assert!(splitter.is_dragging());
        splitter.handle_event(&Event::mouse_move(50, 160));
        assert!((splitter.ratio() - 0.8).abs() < 1e-9);
        splitter.handle_event(&Event::mouse_release(50, 160, 1, 0));
        assert!(!splitter.is_dragging());

        splitter.drag_by_pixels(100, 200);
        assert!((splitter.ratio() - 0.9).abs() < 1e-9);
        splitter.drag_by_pixels(-200, 200);
        assert!((splitter.ratio() - 0.1).abs() < 1e-9);
        splitter.drag_by_pixels(20, 0);
        assert!((splitter.ratio() - 0.1).abs() < 1e-9, "zero span is ignored");
    }

    #[test]
    fn press_outside_the_area_does_not_begin_a_drag() {
        let mut splitter =
            FigureSplitter::with_area(SplitOrientation::Horizontal, Rect::new(10, 10, 100, 100));
        assert!(!splitter.begin_drag(Point::new(0, 0)));
        assert!(!splitter.is_dragging());
    }

    #[test]
    fn panes_partition_the_area_without_gaps() {
        let mut splitter = FigureSplitter::new(SplitOrientation::Horizontal);
        splitter.set_ratio(0.25);
        let area = Rect::new(10, 20, 200, 80);
        let (left, right) = splitter.panes(area);
        assert_eq!(left, Rect::new(10, 20, 50, 80));
        assert_eq!(right, Rect::new(60, 20, 150, 80));
        assert_eq!(left.width + right.width, area.width);

        let mut vertical = FigureSplitter::new(SplitOrientation::Vertical);
        vertical.set_ratio(0.5);
        let (top, bottom) = vertical.panes(area);
        assert_eq!(top.height, 40);
        assert_eq!(bottom.height, 40);
        assert_eq!(bottom.y, top.y + top.height as i32);
    }
}
