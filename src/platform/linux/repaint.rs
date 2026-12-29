// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! GTK painter invalidation, independent of the optional mounted-widget contract.
//!
//! Embedded and mini own real window painters even though they cannot mount additional
//! surfaces. Repaint requests must reach those painters without advertising surface mounting.

use super::types::{LinuxNativeState, LinuxPlatform};
use crate::core::{ObjectId, Rect};
use gtk::prelude::*;

/// Resolves mounted surfaces first, then the window that paints the widget tree.
/// Widget IDs are translated to platform IDs only when the profile has a widget registry.
fn paint_area_for(native: &LinuxNativeState, id: ObjectId) -> Option<&gtk::DrawingArea> {
    #[cfg(widgets_unstripped)]
    {
        if let Some(area) = native.canvases.get(&id) {
            return Some(area);
        }
        if let Some(surface) = crate::widget::runtime::surface_root_of(id) {
            return native.canvases.get(&surface);
        }
    }
    #[cfg(not(alloc_frugal))]
    {
        // A child in a window's tree has no GTK widget of its own.
        let window = crate::widget::runtime::top_level_window_of(id).unwrap_or(id);
        let host = crate::widget::runtime::host_window_for(window).unwrap_or(window);
        native.window_painters.get(&host)
    }
    #[cfg(alloc_frugal)]
    {
        native.window_painters.get(&id)
    }
}

/// The caller already accounted for this library-initiated repaint; do not announce it twice.
pub(crate) fn repaint(platform: &LinuxPlatform, id: ObjectId) -> bool {
    if !gtk::is_initialized_main_thread() {
        log::error!("[linux] invalidate_surface: refused off the GTK main thread (id={id})");
        return false;
    }
    let Some(area) = platform.native.with(|native| paint_area_for(native, id).cloned()) else {
        return false;
    };
    area.queue_draw();
    true
}

/// Converts window/container coordinates to painter-local coordinates before clipping.
pub(crate) fn repaint_rect(platform: &LinuxPlatform, id: ObjectId, rect: Rect) -> bool {
    if !gtk::is_initialized_main_thread() {
        log::error!("[linux] invalidate_surface_rect: refused off the GTK main thread (id={id})");
        return false;
    }
    let Some(area) = platform.native.with(|native| paint_area_for(native, id).cloned()) else {
        return false;
    };
    let Some(parent) = area.parent() else {
        log::warn!("[linux] invalidate_surface_rect: painter for id={id} has no parent");
        return false;
    };
    let Some((offset_x, offset_y)) = parent.translate_coordinates(&area, 0, 0) else {
        log::warn!("[linux] invalidate_surface_rect: cannot translate coordinates for id={id}");
        return false;
    };
    let allocation = area.allocation();
    let Some(local) =
        clipped_damage(rect, offset_x, offset_y, allocation.width(), allocation.height())
    else {
        return false;
    };
    area.queue_draw_area(local.x, local.y, local.width as i32, local.height as i32);
    true
}

fn clipped_damage(
    rect: Rect,
    offset_x: i32,
    offset_y: i32,
    width: i32,
    height: i32,
) -> Option<Rect> {
    let x = i64::from(rect.x) + i64::from(offset_x);
    let y = i64::from(rect.y) + i64::from(offset_y);
    let left = x.max(0);
    let top = y.max(0);
    let right = (x + i64::from(rect.width)).min(i64::from(width));
    let bottom = (y + i64::from(rect.height)).min(i64::from(height));
    if right <= left || bottom <= top {
        return None;
    }
    Some(Rect::new(left as i32, top as i32, (right - left) as u32, (bottom - top) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_is_translated_and_clipped_to_the_painter() {
        assert_eq!(
            clipped_damage(Rect::new(100, 70, 10, 10), -100, -70, 80, 40),
            Some(Rect::new(0, 0, 10, 10))
        );
        assert_eq!(
            clipped_damage(Rect::new(95, 65, 10, 10), -100, -70, 80, 40),
            Some(Rect::new(0, 0, 5, 5))
        );
        assert_eq!(clipped_damage(Rect::new(0, 0, 10, 10), -100, -70, 80, 40), None);
        assert_eq!(clipped_damage(Rect::new(100, 70, 0, 10), -100, -70, 80, 40), None);
        assert_eq!(
            clipped_damage(Rect::new(i32::MIN, 0, u32::MAX, 10), 0, 0, 80, 40),
            Some(Rect::new(0, 0, 80, 10))
        );
    }
}
