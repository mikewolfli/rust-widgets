// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Overlay rendering protocol shared by the interaction layer.
//!
//! An [`OverlayPainter`] paints transient decorations (selection rectangles,
//! crosshairs, pickers) on top of a plot through a [`ChartContext`]. An
//! [`OverlayStack`] owns several painters, orders them by z-order and skips
//! inactive painters.

use rust_widgets::core::Rect;

use crate::engine::types::ChartContext;

/// A painter that draws an overlay over a plot rectangle.
pub trait OverlayPainter {
    /// Paints this overlay into `bounds`.
    fn paint_overlay(&self, ctx: &mut dyn ChartContext, bounds: Rect);

    /// Whether the overlay should currently be painted. Inactive overlays are skipped.
    fn is_active(&self) -> bool {
        true
    }

    /// Whether the overlay has pending changes that require a repaint.
    fn dirty(&self) -> bool {
        false
    }

    /// Stacking order: larger values paint on top of smaller values.
    fn z_order(&self) -> i32 {
        0
    }

    /// Optional hit test in pixel space; defaults to no hit.
    fn hit_test(&self, _point: (f32, f32)) -> bool {
        false
    }
}

/// Ordered collection of [`OverlayPainter`]s painted bottom to top.
#[derive(Default)]
pub struct OverlayStack {
    painters: Vec<Box<dyn OverlayPainter>>,
}

impl OverlayStack {
    /// Creates an empty overlay stack.
    pub fn new() -> Self {
        Self { painters: Vec::new() }
    }

    /// Adds a painter and returns its storage index.
    pub fn add(&mut self, painter: Box<dyn OverlayPainter>) -> usize {
        let index = self.painters.len();
        self.painters.push(painter);
        index
    }

    /// Removes the painter at `index`, returning it when present.
    pub fn remove(&mut self, index: usize) -> Option<Box<dyn OverlayPainter>> {
        if index < self.painters.len() {
            Some(self.painters.remove(index))
        } else {
            None
        }
    }

    /// All registered painters in insertion order.
    pub fn painters(&self) -> &[Box<dyn OverlayPainter>] {
        &self.painters
    }

    /// Number of registered painters.
    pub fn len(&self) -> usize {
        self.painters.len()
    }

    /// Whether the stack has no painters.
    pub fn is_empty(&self) -> bool {
        self.painters.is_empty()
    }

    /// Removes every painter.
    pub fn clear(&mut self) {
        self.painters.clear();
    }

    /// Whether any registered painter is active.
    pub fn has_active(&self) -> bool {
        self.painters.iter().any(|painter| painter.is_active())
    }

    /// Whether any active painter reports pending changes.
    pub fn needs_repaint(&self) -> bool {
        self.painters.iter().any(|painter| painter.is_active() && painter.dirty())
    }

    /// Paints all active overlays sorted by ascending `z_order`.
    pub fn paint_all(&self, ctx: &mut dyn ChartContext, bounds: Rect) {
        let mut order: Vec<usize> = (0..self.painters.len()).collect();
        order.sort_by_key(|&index| self.painters[index].z_order());
        for index in order {
            let painter = &self.painters[index];
            if painter.is_active() {
                painter.paint_overlay(ctx, bounds);
            }
        }
    }

    /// Returns whether any painter's `hit_test` accepts `point`.
    pub fn hit_test(&self, point: (f32, f32)) -> bool {
        self.painters.iter().rev().any(|painter| painter.is_active() && painter.hit_test(point))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::{Color, Point};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct RecordingOverlay {
        name: &'static str,
        active: bool,
        dirty: bool,
        z_order: i32,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl OverlayPainter for RecordingOverlay {
        fn paint_overlay(&self, ctx: &mut dyn ChartContext, bounds: Rect) {
            self.log.borrow_mut().push(format!(
                "{}:{},{},{},{}",
                self.name, bounds.x, bounds.y, bounds.width, bounds.height
            ));
            ctx.draw_rect(bounds, Color::rgb(200, 200, 200));
            ctx.draw_line(
                Point::new(bounds.x, bounds.y),
                Point::new(bounds.x, bounds.y + 2),
                1.0,
                Color::BLACK,
            );
        }

        fn is_active(&self) -> bool {
            self.active
        }

        fn dirty(&self) -> bool {
            self.dirty
        }

        fn z_order(&self) -> i32 {
            self.z_order
        }

        fn hit_test(&self, point: (f32, f32)) -> bool {
            self.name == "top" && point.0 >= 0.0 && point.1 >= 0.0
        }
    }

    #[test]
    fn overlay_stack_paints_active_painters_in_z_order() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut stack = OverlayStack::new();
        stack.add(Box::new(RecordingOverlay {
            name: "top",
            active: true,
            dirty: true,
            z_order: 10,
            log: Rc::clone(&log),
        }));
        stack.add(Box::new(RecordingOverlay {
            name: "hidden",
            active: false,
            dirty: false,
            z_order: 5,
            log: Rc::clone(&log),
        }));
        stack.add(Box::new(RecordingOverlay {
            name: "bottom",
            active: true,
            dirty: false,
            z_order: 0,
            log: Rc::clone(&log),
        }));
        assert_eq!(stack.len(), 3);
        assert!(!stack.is_empty());
        assert!(stack.has_active());
        assert!(stack.needs_repaint());
        assert!(stack.hit_test((1.0, 1.0)));

        let bounds = Rect::new(10, 20, 100, 80);
        let mut ctx = MemoryChartContext::default();
        stack.paint_all(&mut ctx, bounds);
        let entries = log.borrow().clone();
        assert_eq!(entries, vec!["bottom:10,20,100,80", "top:10,20,100,80"]);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("rect:")).count(), 2);

        assert!(stack.remove(0).is_some());
        assert!(stack.remove(99).is_none());
        stack.clear();
        assert!(stack.is_empty());
        assert!(!stack.has_active());
    }

    #[test]
    fn default_overlay_trait_methods_are_conservative() {
        struct Bare;
        impl OverlayPainter for Bare {
            fn paint_overlay(&self, _ctx: &mut dyn ChartContext, _bounds: Rect) {}
        }
        let bare = Bare;
        assert!(bare.is_active());
        assert!(!bare.dirty());
        assert_eq!(bare.z_order(), 0);
        assert!(!bare.hit_test((0.0, 0.0)));
        let stack = OverlayStack::new();
        assert!(stack.is_empty());
        assert!(!stack.has_active());
        assert!(!stack.needs_repaint());
    }
}
