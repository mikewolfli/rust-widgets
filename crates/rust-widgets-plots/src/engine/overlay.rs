// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Overlay rendering protocol shared by the interaction layer.
//!
//! An [`OverlayPainter`] paints transient decorations (selection rectangles,
//! crosshairs, pickers) on top of a plot through a [`ChartContext`]. An
//! [`OverlayStack`] owns several painters, orders them by z-order and skips
//! inactive painters.

use core::cell::RefCell;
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
    /// Storage indices sorted by ascending `z_order`, maintained on add and remove.
    order: RefCell<Vec<usize>>,
}

impl OverlayStack {
    /// Creates an empty overlay stack.
    pub fn new() -> Self {
        Self { painters: Vec::new(), order: RefCell::new(Vec::new()) }
    }

    /// Adds a painter and returns its storage index.
    pub fn add(&mut self, painter: Box<dyn OverlayPainter>) -> usize {
        let index = self.painters.len();
        let z_order = painter.z_order();
        let position = self
            .order
            .borrow()
            .partition_point(|&existing| self.painters[existing].z_order() <= z_order);
        self.painters.push(painter);
        self.order.borrow_mut().insert(position, index);
        index
    }

    /// Removes the painter at `index`, returning it when present.
    pub fn remove(&mut self, index: usize) -> Option<Box<dyn OverlayPainter>> {
        if index < self.painters.len() {
            let removed = self.painters.remove(index);
            let mut order = self.order.borrow_mut();
            order.retain(|&stored| stored != index);
            for stored in order.iter_mut() {
                if *stored > index {
                    *stored -= 1;
                }
            }
            Some(removed)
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
        self.order.borrow_mut().clear();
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
    ///
    /// The order is maintained by [`Self::add`] and [`Self::remove`], so a frame only checks
    /// that no painter changed its dynamic `z_order`; if one did, the order is rebuilt in place
    /// (stable by insertion order) without allocating a fresh vector.
    pub fn paint_all(&self, ctx: &mut dyn ChartContext, bounds: Rect) {
        if self.painters.is_empty() {
            return;
        }
        let mut order = self.order.borrow_mut();
        let sorted = order.len() == self.painters.len()
            && (order.len() < 2
                || order.windows(2).all(|pair| {
                    self.painters[pair[0]].z_order() <= self.painters[pair[1]].z_order()
                }));
        if !sorted {
            order.clear();
            order.extend(0..self.painters.len());
            order.sort_by_key(|&index| self.painters[index].z_order());
        }
        for &index in order.iter() {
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

    #[test]
    fn overlay_stack_tracks_insertion_indices_and_dynamic_z_order() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut stack = OverlayStack::new();
        let top = stack.add(Box::new(RecordingOverlay {
            name: "top",
            active: true,
            dirty: false,
            z_order: 10,
            log: Rc::clone(&log),
        }));
        let middle = stack.add(Box::new(RecordingOverlay {
            name: "middle",
            active: true,
            dirty: false,
            z_order: 5,
            log: Rc::clone(&log),
        }));
        let bottom = stack.add(Box::new(RecordingOverlay {
            name: "bottom",
            active: true,
            dirty: false,
            z_order: 0,
            log: Rc::clone(&log),
        }));
        assert_eq!((top, middle, bottom), (0, 1, 2));
        let bounds = Rect::new(0, 0, 10, 10);
        let mut ctx = MemoryChartContext::default();
        stack.paint_all(&mut ctx, bounds);
        assert_eq!(*log.borrow(), vec!["bottom:0,0,10,10", "middle:0,0,10,10", "top:0,0,10,10"]);

        // Removing the top index keeps the remaining storage indices valid.
        assert_eq!(stack.remove(top).map(|painter| painter.z_order()), Some(10));
        log.borrow_mut().clear();
        stack.paint_all(&mut ctx, bounds);
        assert_eq!(*log.borrow(), vec!["bottom:0,0,10,10", "middle:0,0,10,10"]);
        assert!(
            stack.remove(bottom - 1).is_some(),
            "removing index 0 shifts later storage indices"
        );
        log.borrow_mut().clear();
        stack.paint_all(&mut ctx, bounds);
        assert_eq!(*log.borrow(), vec!["middle:0,0,10,10"]);
    }

    #[test]
    fn overlay_stack_reorders_when_a_painter_changes_its_z_order() {
        struct DynamicOverlay {
            name: &'static str,
            z_order: Rc<core::cell::Cell<i32>>,
            log: Rc<RefCell<Vec<String>>>,
        }
        impl OverlayPainter for DynamicOverlay {
            fn paint_overlay(&self, _ctx: &mut dyn ChartContext, _bounds: Rect) {
                self.log.borrow_mut().push(self.name.to_string());
            }
            fn z_order(&self) -> i32 {
                self.z_order.get()
            }
        }

        let log = Rc::new(RefCell::new(Vec::new()));
        let a_z = Rc::new(core::cell::Cell::new(1));
        let b_z = Rc::new(core::cell::Cell::new(2));
        let mut stack = OverlayStack::new();
        stack.add(Box::new(DynamicOverlay {
            name: "a",
            z_order: Rc::clone(&a_z),
            log: Rc::clone(&log),
        }));
        stack.add(Box::new(DynamicOverlay {
            name: "b",
            z_order: Rc::clone(&b_z),
            log: Rc::clone(&log),
        }));
        let bounds = Rect::new(0, 0, 4, 4);
        let mut ctx = MemoryChartContext::default();
        stack.paint_all(&mut ctx, bounds);
        assert_eq!(*log.borrow(), vec!["a", "b"]);

        a_z.set(9);
        log.borrow_mut().clear();
        stack.paint_all(&mut ctx, bounds);
        assert_eq!(*log.borrow(), vec!["b", "a"]);
    }
}
