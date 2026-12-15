// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Partial-repaint helper backed by the parent widget runtime's damage pipeline.
//!
//! # B33-M4-08 audit evidence
//!
//! The parent render pipeline does support dirty-region partial repaint, so this type
//! forwards chart damage to the real runtime instead of simulating it:
//!
//! * `src/widget/runtime/repaint.rs` defines [`RepaintMode::Dirty`] /
//!   [`RepaintMode::Adaptive`], `request_repaint_rect`, `mark_dirty_rect`,
//!   `set_repaint_mode`, `dirty_rects` and `painted_box_with_damage_margin`; the setter
//!   feeds a per-widget `DirtyRegionTracker`.
//! * `src/widget/runtime/render.rs` consumes those rectangles in
//!   `render_frame_incremental` / `render_frame_cached_shared`, repainting only damaged
//!   regions into the retained frame buffer.
//! * `src/performance/region.rs` provides the `DirtyRegionTracker` and
//!   `src/performance/mod.rs` exposes `render_dirty_regions`.
//! * `src/render/backend/surface/back_buffer.rs` carries `BackBuffer::mark_damage` for the
//!   surface layer.
//!
//! This type is therefore an honest adapter over the parent APIs; see the tests below for
//! the live damage, clamping and incremental-frame assertions.

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::widget::runtime::{
    dirty_rects, enable_damage_tracking_if_useful, geometry_of, mark_dirty_rect,
    painted_box_with_damage_margin, repaint_mode, request_repaint_rect,
    request_repaint_rect_deferred, set_repaint_mode, set_repaint_mode_adaptive, RepaintMode,
    RepaintReason,
};

/// Submits chart repaint regions through the parent widget runtime's damage pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectPainter {
    widget_id: ObjectId,
}

impl DirectPainter {
    /// Binds a painter to a mounted widget registry id.
    pub fn new(widget_id: ObjectId) -> Self {
        Self { widget_id }
    }

    /// The registry id this painter targets.
    pub fn widget_id(&self) -> ObjectId {
        self.widget_id
    }

    /// Switches the widget to [`RepaintMode::Dirty`].
    pub fn enable_dirty(&self) -> bool {
        set_repaint_mode(self.widget_id, RepaintMode::Dirty)
    }

    /// Switches the widget to [`RepaintMode::Adaptive`].
    pub fn enable_adaptive(&self) -> bool {
        set_repaint_mode_adaptive(self.widget_id)
    }

    /// Enables adaptive damage tracking when the runtime judges it worthwhile.
    pub fn enable_if_useful(&self) -> bool {
        enable_damage_tracking_if_useful(self.widget_id)
    }

    /// The repaint policy currently in force.
    pub fn mode(&self) -> RepaintMode {
        repaint_mode(self.widget_id)
    }

    /// Whether the widget is currently recording dirty rectangles.
    pub fn is_tracking(&self) -> bool {
        self.mode() != RepaintMode::Full
    }

    /// The widget's layout geometry, or `None` when it is not mounted.
    pub fn geometry(&self) -> Option<Rect> {
        geometry_of(self.widget_id)
    }

    /// The widget's painted box grown by the runtime damage margin.
    pub fn painted_bounds(&self) -> Option<Rect> {
        painted_box_with_damage_margin(self.widget_id)
    }

    /// Clamps `region` to the widget's geometry, returning `None` for an empty overlap.
    pub fn clamp_region(&self, region: Rect) -> Option<Rect> {
        let geometry = self.geometry()?;
        intersect_rects(region, geometry)
    }

    /// Submits a partial repaint region to the runtime.
    ///
    /// Returns whether a non-empty clamped region was submitted. An unmounted widget or a
    /// region outside its geometry submits nothing.
    pub fn invalidate_region(&self, region: Rect) -> bool {
        let Some(clamped) = self.clamp_region(region) else {
            return false;
        };
        request_repaint_rect(self.widget_id, clamped);
        true
    }

    /// Submits a partial repaint through the deferred damage queue.
    ///
    /// Intended for callers inside an animation tick; a host flushes the queue after the
    /// sweep. Returns whether a non-empty clamped region was submitted.
    pub fn invalidate_region_deferred(&self, region: Rect, reason: RepaintReason) -> bool {
        let Some(clamped) = self.clamp_region(region) else {
            return false;
        };
        request_repaint_rect_deferred(self.widget_id, clamped, reason);
        true
    }

    /// Records a clamped region directly in the widget's damage tracker.
    ///
    /// Returns `true` only when the runtime accepted the damage (dirty/adaptive mode on a
    /// mounted widget with a tracker); in `Full` mode this is `false`.
    pub fn mark_region(&self, region: Rect) -> bool {
        let Some(clamped) = self.clamp_region(region) else {
            return false;
        };
        mark_dirty_rect(self.widget_id, clamped)
    }

    /// The runtime's pending damage rectangles for this widget.
    pub fn dirty_regions(&self) -> Vec<Rect> {
        dirty_rects(self.widget_id)
    }

    /// Whether any damage is pending for this widget.
    pub fn has_damage(&self) -> bool {
        !self.dirty_regions().is_empty()
    }
}

fn intersect_rects(a: Rect, b: Rect) -> Option<Rect> {
    let ax0 = a.x as i64;
    let ay0 = a.y as i64;
    let ax1 = ax0 + a.width as i64;
    let ay1 = ay0 + a.height as i64;
    let bx0 = b.x as i64;
    let by0 = b.y as i64;
    let bx1 = bx0 + b.width as i64;
    let by1 = by0 + b.height as i64;
    let x0 = ax0.max(bx0);
    let y0 = ay0.max(by0);
    let x1 = ax1.min(bx1);
    let y1 = ay1.min(by1);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Rect::new(x0 as i32, y0 as i32, (x1 - x0) as u32, (y1 - y0) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::{Color, Size};
    use rust_widgets::widget::runtime::{
        register, render_frame_incremental, set_repaint_mode, unregister,
    };
    use rust_widgets::widget::{Button, Widget};

    struct MountGuard(ObjectId);

    impl Drop for MountGuard {
        fn drop(&mut self) {
            unregister(self.0);
        }
    }

    fn mount_button(rect: Rect) -> (ObjectId, MountGuard) {
        let id = register(Box::new(Button::new("plot".to_string(), rect))).expect("mount");
        let guard = MountGuard(id);
        // Start every test from a clean Full-mode tracker.
        assert!(set_repaint_mode(id, RepaintMode::Full));
        (id, guard)
    }

    #[test]
    fn unmounted_widget_submits_nothing() {
        let button = Button::new("unmounted".to_string(), Rect::new(0, 0, 40, 20));
        let own_id = button.base().id();
        let painter = DirectPainter::new(own_id);
        assert_eq!(painter.geometry(), None);
        assert_eq!(painter.painted_bounds(), None);
        assert!(!painter.invalidate_region(Rect::new(0, 0, 10, 10)));
        assert!(!painter.mark_region(Rect::new(0, 0, 10, 10)));
        assert!(painter.dirty_regions().is_empty());
        assert!(!painter.enable_dirty());
    }

    #[test]
    fn dirty_mode_records_clamped_damage() {
        let geometry = Rect::new(10, 10, 100, 80);
        let (id, _guard) = mount_button(geometry);
        let painter = DirectPainter::new(id);
        assert!(painter.enable_dirty());
        assert_eq!(painter.mode(), RepaintMode::Dirty);
        assert!(painter.is_tracking());

        assert!(painter.invalidate_region(Rect::new(0, 0, 1000, 1000)));
        assert_eq!(painter.dirty_regions(), vec![geometry]);

        // A region completely outside the widget is rejected and records nothing new.
        assert!(!painter.invalidate_region(Rect::new(200, 200, 10, 10)));
        assert_eq!(painter.dirty_regions(), vec![geometry]);

        // Registering again in Full mode clears the tracker and mark_region refuses.
        assert!(set_repaint_mode(id, RepaintMode::Full));
        assert!(!painter.mark_region(Rect::new(20, 20, 30, 30)));
        assert!(painter.dirty_regions().is_empty());

        // Deferred submission is accepted in dirty mode as well.
        assert!(painter.enable_dirty());
        assert!(
            painter.invalidate_region_deferred(Rect::new(20, 20, 30, 30), RepaintReason::Overlay)
        );
    }

    #[test]
    fn incremental_render_consumes_submitted_damage() {
        let geometry = Rect::new(0, 0, 64, 48);
        let (id, _guard) = mount_button(geometry);
        let size = Size::new(64, 48);
        let first = render_frame_incremental(id, size, Color::WHITE, None).expect("first frame");
        assert!(DirectPainter::new(id).dirty_regions().is_empty());

        let painter = DirectPainter::new(id);
        assert!(painter.enable_dirty());
        assert!(painter.invalidate_region(Rect::new(4, 4, 12, 12)));
        assert!(!painter.dirty_regions().is_empty());

        let second = render_frame_incremental(id, size, Color::WHITE, Some(&first))
            .expect("incremental frame");
        assert_eq!(second.len(), first.len());
        assert!(
            painter.dirty_regions().is_empty(),
            "the incremental frame consumes the submitted damage"
        );
    }
}
