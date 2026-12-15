// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Drag panner and pixel-cache panner for plot ranges.

use crate::base::Interval;
use crate::engine::mapper::PointMapper;

const EPSILON: f64 = 1e-12;

/// Shifts `range` by `-delta` (content follows a positive data delta) and clamps it into
/// `bounds` when given. Returns `None` when the range is invalid or unchanged.
fn shifted_interval(range: Interval, delta: f64, bounds: Option<Interval>) -> Option<Interval> {
    if !range.is_valid() || range.width() <= 0.0 || !delta.is_finite() {
        return None;
    }
    let width = range.width();
    let mut min = range.min - delta;
    let mut max = min + width;
    if let Some(bounds) = bounds.filter(|b| b.is_valid() && b.width() > 0.0) {
        if width >= bounds.width() {
            min = bounds.min;
            max = bounds.max;
        } else {
            if min < bounds.min {
                min = bounds.min;
                max = min + width;
            }
            if max > bounds.max {
                max = bounds.max;
                min = max - width;
            }
        }
    }
    if (min - range.min).abs() <= EPSILON && (max - range.max).abs() <= EPSILON {
        return None;
    }
    Some(Interval::new(min, max))
}

/// Pans data-space axis ranges by dragging in pixel space.
#[derive(Debug, Clone, PartialEq)]
pub struct DragPanner {
    /// Whether the x axis pans.
    pub x_enabled: bool,
    /// Whether the y axis pans.
    pub y_enabled: bool,
    /// Optional x bounds the range is clamped into.
    pub x_bounds: Option<Interval>,
    /// Optional y bounds the range is clamped into.
    pub y_bounds: Option<Interval>,
}

impl DragPanner {
    /// Creates a panner enabling both axes with no bounds.
    pub fn new() -> Self {
        Self { x_enabled: true, y_enabled: true, x_bounds: None, y_bounds: None }
    }

    /// Enables or disables each axis.
    pub fn with_axes(mut self, x_enabled: bool, y_enabled: bool) -> Self {
        self.x_enabled = x_enabled;
        self.y_enabled = y_enabled;
        self
    }

    /// Sets optional data-space bounds for each axis.
    pub fn with_bounds(mut self, x_bounds: Option<Interval>, y_bounds: Option<Interval>) -> Self {
        self.x_bounds = x_bounds;
        self.y_bounds = y_bounds;
        self
    }

    /// Pans by a data-space delta; content follows the delta, so ranges shift by `-delta`.
    pub fn apply_delta(
        &self,
        dx: f64,
        dy: f64,
        x_range: &mut Interval,
        y_range: &mut Interval,
    ) -> bool {
        if !dx.is_finite() && !dy.is_finite() {
            return false;
        }
        let mut changed = false;
        if self.x_enabled && dx.is_finite() {
            if let Some(next) = shifted_interval(*x_range, dx, self.x_bounds) {
                *x_range = next;
                changed = true;
            }
        }
        if self.y_enabled && dy.is_finite() {
            if let Some(next) = shifted_interval(*y_range, dy, self.y_bounds) {
                *y_range = next;
                changed = true;
            }
        }
        changed
    }

    /// Pans both ranges from a pixel-space drag between `from_pixel` and `to_pixel`.
    pub fn apply(
        &self,
        mapper: &PointMapper,
        from_pixel: (f32, f32),
        to_pixel: (f32, f32),
        x_range: &mut Interval,
        y_range: &mut Interval,
    ) -> bool {
        if !from_pixel.0.is_finite()
            || !from_pixel.1.is_finite()
            || !to_pixel.0.is_finite()
            || !to_pixel.1.is_finite()
        {
            return false;
        }
        let Some(from_data) = mapper.inv_map(from_pixel.0, from_pixel.1) else {
            return false;
        };
        let Some(to_data) = mapper.inv_map(to_pixel.0, to_pixel.1) else {
            return false;
        };
        let dx = to_data.0 - from_data.0;
        let dy = to_data.1 - from_data.1;
        self.apply_delta(dx, dy, x_range, y_range)
    }
}

impl Default for DragPanner {
    fn default() -> Self {
        Self::new()
    }
}

/// Cached pixel frame kept by [`CachedPanner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanCache {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    offset: (i32, i32),
}

impl PanCache {
    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Cached RGBA bytes.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Accumulated pixel offset of the cached content.
    pub fn offset(&self) -> (i32, i32) {
        self.offset
    }
}

/// Panner that keeps a shifted pixel cache while the offset stays inside the cache bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedPanner {
    panner: DragPanner,
    cache: Option<PanCache>,
    needs_redraw: bool,
}

impl CachedPanner {
    /// Creates a cached panner with no cache installed.
    pub fn new() -> Self {
        Self { panner: DragPanner::new(), cache: None, needs_redraw: false }
    }

    /// Enables or disables each axis.
    pub fn with_axes(mut self, x_enabled: bool, y_enabled: bool) -> Self {
        self.panner = self.panner.with_axes(x_enabled, y_enabled);
        self
    }

    /// Sets optional data-space bounds for each axis.
    pub fn with_bounds(mut self, x_bounds: Option<Interval>, y_bounds: Option<Interval>) -> Self {
        self.panner = self.panner.with_bounds(x_bounds, y_bounds);
        self
    }

    /// The underlying drag panner.
    pub fn panner(&self) -> &DragPanner {
        &self.panner
    }

    /// Installs a full-frame pixel cache (`width * height * 4` RGBA bytes).
    ///
    /// Returns `false` for invalid dimensions or a mismatched byte length, leaving the existing
    /// cache untouched.
    pub fn install_cache(&mut self, width: u32, height: u32, pixels: Vec<u8>) -> bool {
        if width == 0 || height == 0 {
            return false;
        }
        let Some(expected) =
            (width as usize).checked_mul(height as usize).and_then(|pixels| pixels.checked_mul(4))
        else {
            return false;
        };
        if pixels.len() != expected {
            return false;
        }
        self.cache = Some(PanCache { width, height, pixels, offset: (0, 0) });
        self.needs_redraw = false;
        true
    }

    /// The installed pixel cache, if any.
    pub fn cache(&self) -> Option<&PanCache> {
        self.cache.as_ref()
    }

    /// Whether a reusable pixel cache is present.
    pub fn cache_valid(&self) -> bool {
        self.cache.is_some()
    }

    /// Whether the host must fully redraw the frame before it can be reused.
    pub fn needs_redraw(&self) -> bool {
        self.needs_redraw
    }

    /// Drops the cache and requests a full redraw.
    pub fn invalidate(&mut self) {
        self.cache = None;
        self.needs_redraw = true;
    }

    /// Clears the redraw request after the host has painted a fresh frame.
    pub fn clear_redraw_request(&mut self) {
        self.needs_redraw = false;
    }

    /// Pans by a pixel drag and updates or invalidates the cached frame.
    pub fn pan(
        &mut self,
        mapper: &PointMapper,
        from_pixel: (f32, f32),
        to_pixel: (f32, f32),
        x_range: &mut Interval,
        y_range: &mut Interval,
    ) -> bool {
        if !from_pixel.0.is_finite()
            || !from_pixel.1.is_finite()
            || !to_pixel.0.is_finite()
            || !to_pixel.1.is_finite()
        {
            return false;
        }
        let changed = self.panner.apply(mapper, from_pixel, to_pixel, x_range, y_range);
        if !changed {
            return false;
        }
        let dx = to_pixel.0 - from_pixel.0;
        let dy = to_pixel.1 - from_pixel.1;
        if !dx.is_finite() || !dy.is_finite() {
            self.invalidate();
            return true;
        }
        let dx_px = dx.round() as i32;
        let dy_px = dy.round() as i32;
        // A pan clamped by a bound means the requested content shift did not fully happen;
        // the cached offset would no longer describe the pixels, so drop it.
        let touches_bounds = self.touches_bounds(*x_range, *y_range);
        if touches_bounds {
            self.invalidate();
            return true;
        }
        match &mut self.cache {
            Some(cache) => {
                let next =
                    (cache.offset.0.saturating_add(dx_px), cache.offset.1.saturating_add(dy_px));
                let max_x = (cache.width / 2) as i32;
                let max_y = (cache.height / 2) as i32;
                if next.0.abs() > max_x || next.1.abs() > max_y {
                    self.invalidate();
                } else {
                    cache.offset = next;
                    self.needs_redraw = false;
                }
            }
            None => self.needs_redraw = true,
        }
        true
    }

    fn touches_bounds(&self, x: Interval, y: Interval) -> bool {
        let hits = |range: Interval, bounds: Option<Interval>| match bounds {
            Some(bounds) if bounds.is_valid() => {
                (range.min - bounds.min).abs() <= EPSILON
                    || (range.max - bounds.max).abs() <= EPSILON
            }
            _ => false,
        };
        (self.panner.x_enabled && hits(x, self.panner.x_bounds))
            || (self.panner.y_enabled && hits(y, self.panner.y_bounds))
    }
}

impl Default for CachedPanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 100.0),
            Interval::new(0.0, 100.0),
        )
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6
    }

    #[test]
    fn drag_panner_pans_and_clamps_at_bounds() {
        let panner = DragPanner::new().with_bounds(Some(Interval::new(0.0, 100.0)), None);
        let mut x = Interval::new(10.0, 40.0);
        let mut y = Interval::new(0.0, 100.0);

        // Dragging right by 10 data units shifts the window left by 10.
        assert!(panner.apply(&mapper(), (50.0, 50.0), (60.0, 50.0), &mut x, &mut y));
        assert!(approx(x.min, 0.0));
        assert!(approx(x.max, 30.0));
        assert_eq!(y, Interval::new(0.0, 100.0));

        // Panning further left stops at the bound and reports no change.
        assert!(!panner.apply_delta(100.0, 0.0, &mut x, &mut y));
        assert!(approx(x.min, 0.0));
        assert!(approx(x.max, 30.0));

        // Panning the other way clamps the upper edge.
        assert!(panner.apply_delta(-500.0, 0.0, &mut x, &mut y));
        assert!(approx(x.min, 70.0));
        assert!(approx(x.max, 100.0));

        // Disabled y axis never moves.
        let y_disabled = DragPanner::new().with_axes(false, false);
        let mut x = Interval::new(10.0, 40.0);
        let mut y = Interval::new(10.0, 40.0);
        assert!(!y_disabled.apply(&mapper(), (50.0, 50.0), (60.0, 60.0), &mut x, &mut y));
        assert_eq!(x, Interval::new(10.0, 40.0));
        assert_eq!(y, Interval::new(10.0, 40.0));
    }

    #[test]
    fn drag_panner_vertical_drag_moves_y_range_in_data_direction() {
        let panner = DragPanner::new();
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        // Drag up 10 pixels -> data under cursor rises by 10 -> range shifts down by 10.
        assert!(panner.apply(&mapper(), (50.0, 50.0), (50.0, 40.0), &mut x, &mut y));
        assert!(approx(y.min, -10.0));
        assert!(approx(y.max, 90.0));
        assert_eq!(x, Interval::new(0.0, 100.0));
    }

    #[test]
    fn cached_panner_reuses_and_invalidates_pixel_cache() {
        let mut panner = CachedPanner::new();
        assert!(!panner.install_cache(0, 10, vec![]));
        assert!(!panner.install_cache(4, 4, vec![0; 10]));
        assert!(panner.install_cache(20, 20, vec![0; 20 * 20 * 4]));
        assert!(panner.cache_valid());
        assert!(!panner.needs_redraw());

        let mut x = Interval::new(20.0, 80.0);
        let mut y = Interval::new(20.0, 80.0);
        // A small pan keeps the cache and advances its offset.
        assert!(panner.pan(&mapper(), (50.0, 50.0), (54.0, 50.0), &mut x, &mut y));
        assert!(panner.cache_valid());
        assert_eq!(panner.cache().map(|c| c.offset()), Some((4, 0)));
        assert!(!panner.needs_redraw());

        // A shift beyond half the cache invalidates it and asks for a redraw.
        assert!(panner.pan(&mapper(), (50.0, 50.0), (70.0, 50.0), &mut x, &mut y));
        assert!(!panner.cache_valid());
        assert!(panner.needs_redraw());

        // Explicit invalidation and reinstall recover the cached state.
        assert!(panner.install_cache(20, 20, vec![0; 20 * 20 * 4]));
        panner.invalidate();
        assert!(!panner.cache_valid());
        assert!(panner.needs_redraw());
        panner.clear_redraw_request();
        assert!(!panner.needs_redraw());
    }

    #[test]
    fn cached_panner_invalidates_when_pan_hits_bounds() {
        let mut panner = CachedPanner::new()
            .with_bounds(Some(Interval::new(0.0, 100.0)), Some(Interval::new(0.0, 100.0)));
        assert!(panner.install_cache(20, 20, vec![0; 20 * 20 * 4]));
        let mut x = Interval::new(5.0, 45.0);
        let mut y = Interval::new(0.0, 100.0);
        // Dragging right tries to shift x below its lower bound and clamps at 0.
        assert!(panner.pan(&mapper(), (50.0, 50.0), (60.0, 50.0), &mut x, &mut y));
        assert!(approx(x.min, 0.0));
        assert!(!panner.cache_valid(), "a clamped pan invalidates the cached offset");
        assert!(panner.needs_redraw());
    }
}
