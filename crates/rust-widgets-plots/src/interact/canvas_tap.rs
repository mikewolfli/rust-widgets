// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Raw canvas event tap for external item editing.
//!
//! # Pipeline audit (B33-M13-03)
//!
//! Before adding this primitive the existing pipelines were audited:
//! `EventPattern` matches keyboard/mouse combinations but carries no pointer
//! coordinates and no canvas bounds; `Plot2D` is a headless render aggregator
//! with no pointer event entry point (`engine/plot2d.rs` exposes draw/export
//! only). Neither forwards raw canvas events to external editors, so this tap is
//! implemented as an independent primitive rather than merged.

use rust_widgets::core::Rect;

use super::event_pattern::{KeyAction, Modifiers, MouseButton};

/// A raw canvas event normalised to surface pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum CanvasEvent {
    /// Pointer button pressed.
    PointerPress {
        /// Pixel x.
        x: f32,
        /// Pixel y.
        y: f32,
        /// Button pressed.
        button: MouseButton,
        /// Modifiers held.
        modifiers: Modifiers,
    },
    /// Pointer moved.
    PointerMove {
        /// Pixel x.
        x: f32,
        /// Pixel y.
        y: f32,
        /// Modifiers held.
        modifiers: Modifiers,
    },
    /// Pointer button released.
    PointerRelease {
        /// Pixel x.
        x: f32,
        /// Pixel y.
        y: f32,
        /// Button released.
        button: MouseButton,
        /// Modifiers held.
        modifiers: Modifiers,
    },
    /// Wheel turned at a pixel position.
    Wheel {
        /// Pixel x.
        x: f32,
        /// Pixel y.
        y: f32,
        /// Signed wheel delta.
        delta: f64,
        /// Modifiers held.
        modifiers: Modifiers,
    },
    /// Key event.
    Key {
        /// Key name.
        key: String,
        /// Key action.
        action: KeyAction,
        /// Modifiers held.
        modifiers: Modifiers,
    },
}

impl CanvasEvent {
    /// The pointer position, or `None` for key events.
    pub fn position(&self) -> Option<(f32, f32)> {
        match self {
            Self::PointerPress { x, y, .. }
            | Self::PointerMove { x, y, .. }
            | Self::PointerRelease { x, y, .. }
            | Self::Wheel { x, y, .. } => Some((*x, *y)),
            Self::Key { .. } => None,
        }
    }
}

type CanvasListener = Box<dyn FnMut(&CanvasEvent)>;

/// Forwards raw canvas events inside a canvas rectangle to subscribers.
pub struct CanvasEventTap {
    canvas: Rect,
    enabled: bool,
    listeners: Vec<CanvasListener>,
    forwarded: usize,
    last: Option<CanvasEvent>,
}

impl CanvasEventTap {
    /// Creates an enabled tap bounded by `canvas`.
    pub fn new(canvas: Rect) -> Self {
        Self { canvas, enabled: true, listeners: Vec::new(), forwarded: 0, last: None }
    }

    /// The bounding canvas.
    pub fn canvas(&self) -> Rect {
        self.canvas
    }

    /// Replaces the bounding canvas.
    pub fn set_canvas(&mut self, canvas: Rect) {
        self.canvas = canvas;
    }

    /// Whether event forwarding is enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables forwarding.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Registers a listener receiving every forwarded event.
    pub fn subscribe<F>(&mut self, listener: F) -> usize
    where
        F: FnMut(&CanvasEvent) + 'static,
    {
        self.listeners.push(Box::new(listener));
        self.listeners.len() - 1
    }

    /// Number of registered listeners.
    pub fn listener_count(&self) -> usize {
        self.listeners.len()
    }

    /// Removes all listeners.
    pub fn clear_listeners(&mut self) {
        self.listeners.clear();
    }

    /// Number of events successfully forwarded.
    pub fn forwarded_count(&self) -> usize {
        self.forwarded
    }

    /// The most recently forwarded event.
    pub fn last_forwarded(&self) -> Option<&CanvasEvent> {
        self.last.as_ref()
    }

    /// Tests whether a pixel position lies inside (or on the edge of) the canvas.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || self.canvas.width == 0 || self.canvas.height == 0 {
            return false;
        }
        let left = self.canvas.x as f32;
        let top = self.canvas.y as f32;
        let right = left + self.canvas.width as f32;
        let bottom = top + self.canvas.height as f32;
        x >= left && x <= right && y >= top && y <= bottom
    }

    /// Forwards `event` to all listeners when enabled and inside the canvas.
    ///
    /// Key events have no position and are always forwarded while enabled.
    /// Returns the forwarded event, or `None` when suppressed or out of bounds.
    pub fn dispatch(&mut self, event: CanvasEvent) -> Option<CanvasEvent> {
        if !self.enabled {
            return None;
        }
        if let Some((x, y)) = event.position() {
            if !self.contains(x, y) {
                return None;
            }
        }
        for listener in &mut self.listeners {
            listener(&event);
        }
        self.forwarded += 1;
        self.last = Some(event.clone());
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn forwarding_table_covers_all_event_kinds() {
        let mut tap = CanvasEventTap::new(Rect::new(10, 10, 100, 80));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&seen);
        tap.subscribe(move |event| sink.borrow_mut().push(event.clone()));
        assert_eq!(tap.listener_count(), 1);

        let press = CanvasEvent::PointerPress {
            x: 20.0,
            y: 20.0,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(tap.dispatch(press.clone()), Some(press.clone()));
        let move_event = CanvasEvent::PointerMove { x: 50.0, y: 50.0, modifiers: Modifiers::SHIFT };
        assert!(tap.dispatch(move_event).is_some());
        let release = CanvasEvent::PointerRelease {
            x: 110.0,
            y: 90.0,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        };
        assert!(tap.dispatch(release).is_some(), "edges are inclusive");
        let wheel = CanvasEvent::Wheel { x: 60.0, y: 60.0, delta: 1.0, modifiers: Modifiers::NONE };
        assert!(tap.dispatch(wheel).is_some());
        let key = CanvasEvent::Key {
            key: "Delete".to_string(),
            action: KeyAction::Press,
            modifiers: Modifiers::NONE,
        };
        assert!(tap.dispatch(key).is_some(), "key events have no position");
        assert_eq!(seen.borrow().len(), 5);
        assert_eq!(tap.forwarded_count(), 5);
        assert_eq!(tap.last_forwarded(), seen.borrow().last());
        assert_eq!(press.position(), Some((20.0, 20.0)));
        assert_eq!(seen.borrow()[0].clone(), press);
    }

    #[test]
    fn outside_disabled_and_degenerate_inputs_are_dropped() {
        let mut tap = CanvasEventTap::new(Rect::new(0, 0, 100, 100));
        let seen = Rc::new(RefCell::new(0usize));
        let sink = Rc::clone(&seen);
        tap.subscribe(move |_| *sink.borrow_mut() += 1);
        let outside = CanvasEvent::PointerMove { x: 150.0, y: 50.0, modifiers: Modifiers::NONE };
        assert!(tap.dispatch(outside).is_none());
        let nan = CanvasEvent::PointerMove { x: f32::NAN, y: 50.0, modifiers: Modifiers::NONE };
        assert!(tap.dispatch(nan).is_none());
        assert_eq!(tap.forwarded_count(), 0);
        assert!(tap.last_forwarded().is_none());

        tap.set_enabled(false);
        assert!(!tap.is_enabled());
        let inside = CanvasEvent::PointerMove { x: 50.0, y: 50.0, modifiers: Modifiers::NONE };
        assert!(tap.dispatch(inside.clone()).is_none());
        tap.set_enabled(true);
        assert!(tap.dispatch(inside.clone()).is_some());
        assert_eq!(*seen.borrow(), 1);

        let empty = CanvasEventTap::new(Rect::new(0, 0, 0, 0));
        assert!(!empty.contains(0.0, 0.0));
        let mut empty_tap = empty;
        assert!(empty_tap
            .dispatch(CanvasEvent::Key {
                key: "A".to_string(),
                action: KeyAction::Press,
                modifiers: Modifiers::NONE,
            })
            .is_some());
        empty_tap.clear_listeners();
        assert_eq!(empty_tap.listener_count(), 0);
    }
}
