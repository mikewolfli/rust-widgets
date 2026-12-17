// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Wheel, rectangle and canvas zoomers with span/bound clamping and axis toggles.

use rust_widgets::core::Rect;
use rust_widgets::signal::Signal1;

use crate::base::Interval;
use crate::engine::mapper::PointMapper;

const EPSILON: f64 = 1e-12;

fn sanitize_span(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn sanitize_limits(min_span: f64, max_span: f64) -> (f64, f64) {
    let min = sanitize_span(min_span, 1e-12);
    let max = sanitize_span(max_span, f64::MAX);
    if max < min {
        (min, min)
    } else {
        (min, max)
    }
}

/// Scales `range` around `anchor` by `span_factor`, clamped to span limits and optional bounds.
///
/// Returns `None` when the range is invalid or the result is unchanged.
pub(crate) fn scale_interval(
    range: Interval,
    span_factor: f64,
    anchor: Option<f64>,
    min_span: f64,
    max_span: f64,
    bounds: Option<Interval>,
) -> Option<Interval> {
    if !range.is_valid() || range.width() <= 0.0 || !span_factor.is_finite() || span_factor <= 0.0 {
        return None;
    }
    let current_span = range.width();
    let new_span = (current_span * span_factor).clamp(min_span, max_span);
    if !new_span.is_finite() || new_span <= 0.0 {
        return None;
    }
    let anchor_value = match anchor {
        Some(value) if value.is_finite() => value,
        _ => range.min + current_span * 0.5,
    };
    let fraction = ((anchor_value - range.min) / current_span).clamp(0.0, 1.0);
    let mut new_min = anchor_value - fraction * new_span;
    let mut new_max = new_min + new_span;
    if let Some(bounds) = bounds.filter(|b| b.is_valid() && b.width() > 0.0) {
        let bounds_width = bounds.width();
        if new_span > bounds_width {
            new_min = bounds.min;
            new_max = bounds.max;
        } else {
            if new_min < bounds.min {
                new_min = bounds.min;
                new_max = new_min + new_span;
            }
            if new_max > bounds.max {
                new_max = bounds.max;
                new_min = new_max - new_span;
            }
        }
    }
    if (new_min - range.min).abs() <= EPSILON && (new_max - range.max).abs() <= EPSILON {
        return None;
    }
    Some(Interval::new(new_min, new_max))
}

/// Wheel zoomer acting on data-space axis intervals.
#[derive(Debug, Clone, PartialEq)]
pub struct WheelZoomer {
    /// Whether the x axis zooms.
    pub x_enabled: bool,
    /// Whether the y axis zooms.
    pub y_enabled: bool,
    /// Zoom factor per wheel notch; values greater than one zoom in for positive `delta`.
    pub zoom_factor: f64,
    /// Smallest allowed axis span.
    pub min_span: f64,
    /// Largest allowed axis span.
    pub max_span: f64,
    /// Optional data bounds the x range is clamped into.
    pub x_bounds: Option<Interval>,
    /// Optional data bounds the y range is clamped into.
    pub y_bounds: Option<Interval>,
}

impl WheelZoomer {
    /// Creates an enabled wheel zoomer with default limits.
    pub fn new() -> Self {
        Self {
            x_enabled: true,
            y_enabled: true,
            zoom_factor: 1.1,
            min_span: 1e-12,
            max_span: 1e12,
            x_bounds: None,
            y_bounds: None,
        }
    }

    /// Enables or disables each axis.
    pub fn with_axes(mut self, x_enabled: bool, y_enabled: bool) -> Self {
        self.x_enabled = x_enabled;
        self.y_enabled = y_enabled;
        self
    }

    /// Sets the zoom factor per notch. Values at or below one disable zooming.
    pub fn with_factor(mut self, factor: f64) -> Self {
        self.zoom_factor = factor;
        self
    }

    /// Sets the minimum and maximum axis span.
    pub fn with_limits(mut self, min_span: f64, max_span: f64) -> Self {
        let (min, max) = sanitize_limits(min_span, max_span);
        self.min_span = min;
        self.max_span = max;
        self
    }

    /// Sets optional data-space bounds for each axis.
    pub fn with_bounds(mut self, x_bounds: Option<Interval>, y_bounds: Option<Interval>) -> Self {
        self.x_bounds = x_bounds;
        self.y_bounds = y_bounds;
        self
    }

    /// Applies a wheel delta to both axis ranges.
    ///
    /// Positive `delta` zooms in. The data point under `anchor` stays at the same relative
    /// position; when no anchor is given the interval midpoint is used. Returns whether either
    /// enabled axis changed.
    pub fn apply(
        &self,
        x_range: &mut Interval,
        y_range: &mut Interval,
        delta: f64,
        anchor: Option<(f64, f64)>,
    ) -> bool {
        if !delta.is_finite() || delta == 0.0 {
            return false;
        }
        if !self.zoom_factor.is_finite() || self.zoom_factor <= 1.0 {
            return false;
        }
        let factor = self.zoom_factor.powf(-delta);
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let (min_span, max_span) = sanitize_limits(self.min_span, self.max_span);
        let mut changed = false;
        if self.x_enabled {
            if let Some(next) = scale_interval(
                *x_range,
                factor,
                anchor.map(|a| a.0),
                min_span,
                max_span,
                self.x_bounds,
            ) {
                *x_range = next;
                changed = true;
            }
        }
        if self.y_enabled {
            if let Some(next) = scale_interval(
                *y_range,
                factor,
                anchor.map(|a| a.1),
                min_span,
                max_span,
                self.y_bounds,
            ) {
                *y_range = next;
                changed = true;
            }
        }
        changed
    }
}

impl Default for WheelZoomer {
    fn default() -> Self {
        Self::new()
    }
}

/// Rectangle zoomer that turns a pixel selection into new axis ranges.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisZoomer {
    /// Whether the x axis zooms.
    pub x_enabled: bool,
    /// Whether the y axis zooms.
    pub y_enabled: bool,
    /// Minimum accepted span; smaller selections expand around their centre.
    pub min_span: f64,
}

impl AxisZoomer {
    /// Creates an axis zoomer enabling both axes.
    pub fn new() -> Self {
        Self { x_enabled: true, y_enabled: true, min_span: 0.0 }
    }

    /// Enables or disables each axis.
    pub fn with_axes(mut self, x_enabled: bool, y_enabled: bool) -> Self {
        self.x_enabled = x_enabled;
        self.y_enabled = y_enabled;
        self
    }

    /// Sets the minimum span for a zoom window.
    pub fn with_min_span(mut self, min_span: f64) -> Self {
        self.min_span = if min_span.is_finite() && min_span > 0.0 { min_span } else { 0.0 };
        self
    }

    /// Zooms to the pixel rectangle `rect` interpreted through `mapper`.
    pub fn apply(
        &self,
        mapper: &PointMapper,
        rect: Rect,
        x_range: &mut Interval,
        y_range: &mut Interval,
    ) -> bool {
        if rect.width == 0 || rect.height == 0 {
            return false;
        }
        let left = rect.x as f32;
        let top = rect.y as f32;
        let right = left + rect.width as f32;
        let bottom = top + rect.height as f32;
        let Some((x0, y0)) = mapper.inv_map(left, top) else {
            return false;
        };
        let Some((x1, y1)) = mapper.inv_map(right, bottom) else {
            return false;
        };
        let min_span = self.min_span;
        let mut changed = false;
        if self.x_enabled {
            if let Some(next) = selected_interval(x0, x1, min_span) {
                if next != *x_range {
                    *x_range = next;
                    changed = true;
                }
            }
        }
        if self.y_enabled {
            if let Some(next) = selected_interval(y0, y1, min_span) {
                if next != *y_range {
                    *y_range = next;
                    changed = true;
                }
            }
        }
        changed
    }
}

impl Default for AxisZoomer {
    fn default() -> Self {
        Self::new()
    }
}

fn selected_interval(a: f64, b: f64, min_span: f64) -> Option<Interval> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let mut min = a.min(b);
    let mut max = a.max(b);
    let span = max - min;
    if span <= 0.0 || !span.is_finite() {
        return None;
    }
    if min_span > 0.0 && span < min_span {
        let center = min + span * 0.5;
        min = center - min_span * 0.5;
        max = center + min_span * 0.5;
    }
    Some(Interval::new(min, max))
}

/// Uniform canvas zoomer with a persistent, clamped scale factor.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasZoomer {
    scale: f64,
    pub x_enabled: bool,
    pub y_enabled: bool,
    /// Step factor per unit of zoom delta.
    pub zoom_factor: f64,
    /// Minimum allowed scale.
    pub min_scale: f64,
    /// Maximum allowed scale.
    pub max_scale: f64,
}

impl CanvasZoomer {
    /// Creates a canvas zoomer at scale `1.0` with limits `0.1..=10.0`.
    pub fn new() -> Self {
        Self {
            scale: 1.0,
            x_enabled: true,
            y_enabled: true,
            zoom_factor: 1.1,
            min_scale: 0.1,
            max_scale: 10.0,
        }
    }

    /// Enables or disables each axis.
    pub fn with_axes(mut self, x_enabled: bool, y_enabled: bool) -> Self {
        self.x_enabled = x_enabled;
        self.y_enabled = y_enabled;
        self
    }

    /// Sets the scale limits. Both bounds are clamped positive and ordered.
    pub fn with_limits(mut self, min_scale: f64, max_scale: f64) -> Self {
        let min = sanitize_span(min_scale, 0.1);
        let max = sanitize_span(max_scale, 10.0).max(min);
        self.min_scale = min;
        self.max_scale = max;
        self.scale = self.scale.clamp(min, max);
        self
    }

    /// Sets the per-delta zoom factor.
    pub fn with_factor(mut self, factor: f64) -> Self {
        self.zoom_factor = factor;
        self
    }

    /// The current clamped canvas scale.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// Sets the current scale, clamped to the configured limits.
    pub fn set_scale(&mut self, scale: f64) -> f64 {
        let min = sanitize_span(self.min_scale, 0.1);
        let max = sanitize_span(self.max_scale, 10.0).max(min);
        if scale.is_finite() {
            self.scale = scale.clamp(min, max);
        }
        self.scale
    }

    /// Advances the scale by `delta` notches and returns the clamped scale.
    pub fn zoom_by(&mut self, delta: f64) -> f64 {
        if !delta.is_finite() || delta == 0.0 {
            return self.scale;
        }
        if !self.zoom_factor.is_finite() || self.zoom_factor <= 1.0 {
            return self.scale;
        }
        let factor = self.zoom_factor.powf(delta);
        if !factor.is_finite() || factor <= 0.0 {
            return self.scale;
        }
        self.set_scale(self.scale * factor)
    }

    /// Zooms both enabled ranges by `delta` notches around `anchor`.
    ///
    /// A scale clamped at its limit produces no further range change and returns `false`.
    pub fn apply(
        &mut self,
        x_range: &mut Interval,
        y_range: &mut Interval,
        delta: f64,
        anchor: Option<(f64, f64)>,
    ) -> bool {
        let previous = self.scale;
        let next = self.zoom_by(delta);
        if (next - previous).abs() <= EPSILON {
            return false;
        }
        let span_factor = previous / next;
        let mut changed = false;
        if self.x_enabled {
            if let Some(range) =
                scale_interval(*x_range, span_factor, anchor.map(|a| a.0), 1e-12, f64::MAX, None)
            {
                *x_range = range;
                changed = true;
            }
        }
        if self.y_enabled {
            if let Some(range) =
                scale_interval(*y_range, span_factor, anchor.map(|a| a.1), 1e-12, f64::MAX, None)
            {
                *y_range = range;
                changed = true;
            }
        }
        changed
    }

    /// Resets the scale to `1.0`.
    pub fn reset(&mut self) {
        self.scale = 1.0;
    }
}

impl Default for CanvasZoomer {
    fn default() -> Self {
        Self::new()
    }
}

/// Bounded stack of previous `(x_range, y_range)` views for zoom rollback.
///
/// The bottom entry is the zoom base and is retained when the stack is full;
/// further pushes drop the oldest intermediate view so `pop()` can always roll
/// back to the original view. An empty stack ignores pushes and returns `None`
/// from `pop()` and `base()`.
#[derive(Clone)]
pub struct ZoomStackTool {
    stack: Vec<(Interval, Interval)>,
    max_depth: usize,
    /// Emitted after a successful rollback (`pop`).
    pub view_rolled: Signal1<()>,
}

impl ZoomStackTool {
    /// Creates an empty stack with a default depth of 32 views.
    pub fn new() -> Self {
        Self { stack: Vec::new(), max_depth: 32, view_rolled: Signal1::new() }
    }

    /// Builder helper setting the maximum number of remembered views.
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.set_max_depth(max_depth);
        self
    }

    /// The maximum number of remembered views.
    pub fn max_depth(&self) -> usize {
        self.max_depth
    }

    /// Sets the maximum depth, truncating the stack while keeping the base view.
    pub fn set_max_depth(&mut self, max_depth: usize) {
        self.max_depth = max_depth;
        if self.max_depth == 0 {
            self.stack.clear();
            return;
        }
        while self.stack.len() > self.max_depth {
            if self.stack.len() > 1 {
                self.stack.remove(1);
            } else {
                self.stack.clear();
            }
        }
    }

    /// Remembers `view`, truncating the oldest intermediate entry at full depth.
    ///
    /// Invalid intervals and a depth of zero are ignored.
    pub fn push(&mut self, view: (Interval, Interval)) {
        if self.max_depth == 0 || !view.0.is_valid() || !view.1.is_valid() {
            return;
        }
        if self.stack.len() >= self.max_depth {
            if self.max_depth == 1 {
                return;
            }
            self.stack.remove(1);
        }
        self.stack.push(view);
    }

    /// Removes and returns the most recently remembered view.
    pub fn pop(&mut self) -> Option<(Interval, Interval)> {
        let view = self.stack.pop()?;
        self.view_rolled.emit(());
        Some(view)
    }

    /// The base view at the bottom of the stack, when one is remembered.
    pub fn base(&self) -> Option<(Interval, Interval)> {
        self.stack.first().copied()
    }

    /// Number of remembered views.
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Whether no view is remembered.
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// Removes all remembered views.
    pub fn clear(&mut self) {
        self.stack.clear();
    }
}

impl Default for ZoomStackTool {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6
    }

    #[test]
    fn wheel_zoom_clamps_span_limits_and_keeps_anchor() {
        let zoomer = WheelZoomer::new().with_limits(12.0, 1000.0);
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);

        // A huge zoom-in request clamps to the minimum span, keeping the midpoint.
        assert!(zoomer.apply(&mut x, &mut y, 1000.0, None));
        assert!(approx(x.width(), 12.0));
        assert!(approx(x.min, 44.0));
        assert!(approx(x.max, 56.0));
        assert!(approx(y.width(), 12.0));

        // A huge zoom-out request clamps to the maximum span around the midpoint.
        assert!(zoomer.apply(&mut x, &mut y, -1000.0, None));
        assert!(approx(x.width(), 1000.0));
        assert!(approx(x.min, -450.0));
        assert!(approx(x.max, 550.0));

        // Zooming in about the lower-left corner keeps that anchor fixed.
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(zoomer.apply(&mut x, &mut y, 1.0, Some((0.0, 100.0))));
        assert!(approx(x.min, 0.0));
        assert!(approx(y.max, 100.0));
        assert!(x.width() < 100.0);
        assert!(y.width() < 100.0);
    }

    #[test]
    fn wheel_zoom_respects_bounds_and_disabled_axes() {
        let bounded = WheelZoomer::new()
            .with_limits(1.0, 1e6)
            .with_bounds(Some(Interval::new(0.0, 30.0)), None);
        let mut x = Interval::new(10.0, 20.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(bounded.apply(&mut x, &mut y, -100.0, None));
        assert!(approx(x.min, 0.0));
        assert!(approx(x.max, 30.0));
        assert!(approx(y.min, -50_000.0) || y.width() > 100.0);

        let x_only = WheelZoomer::new().with_axes(true, false);
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(x_only.apply(&mut x, &mut y, 1.0, None));
        assert!(x.width() < 100.0);
        assert_eq!(y, Interval::new(0.0, 100.0));

        let none = WheelZoomer::new().with_axes(false, false);
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(!none.apply(&mut x, &mut y, 1.0, None));
        assert_eq!(x, Interval::new(0.0, 100.0));
        assert_eq!(y, Interval::new(0.0, 100.0));
    }

    #[test]
    fn wheel_zoom_ignores_degenerate_requests() {
        let zoomer = WheelZoomer::new();
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(!zoomer.apply(&mut x, &mut y, 0.0, None));
        assert!(!zoomer.apply(&mut x, &mut y, f64::NAN, None));
        assert_eq!(x, Interval::new(0.0, 100.0));
        let mut invalid = Interval::empty();
        let x_only = WheelZoomer::new().with_axes(true, false);
        assert!(!x_only.apply(&mut invalid, &mut y, 1.0, None));
        assert!(invalid.is_empty());
        assert_eq!(y, Interval::new(0.0, 100.0));
    }

    #[test]
    fn axis_zoomer_maps_pixel_rectangle_to_data_and_skips_disabled_axis() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 100.0),
            Interval::new(0.0, 100.0),
        );
        let zoomer = AxisZoomer::new();
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(zoomer.apply(&mapper, Rect::new(10, 20, 30, 40), &mut x, &mut y));
        assert!(approx(x.min, 10.0));
        assert!(approx(x.max, 40.0));
        // Pixel y is inverted: top 20 maps to data 80, bottom 60 maps to data 40.
        assert!(approx(y.min, 40.0));
        assert!(approx(y.max, 80.0));

        let y_disabled = AxisZoomer::new().with_axes(true, false);
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(y_disabled.apply(&mapper, Rect::new(10, 20, 30, 40), &mut x, &mut y));
        assert!(approx(x.min, 10.0));
        assert_eq!(y, Interval::new(0.0, 100.0));

        // Degenerate rectangles and a zero-sized mapper do nothing.
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(!zoomer.apply(&mapper, Rect::new(10, 20, 0, 40), &mut x, &mut y));
        let empty_mapper = PointMapper::new(
            Rect::new(0, 0, 0, 0),
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
        );
        assert!(!zoomer.apply(&empty_mapper, Rect::new(10, 20, 30, 40), &mut x, &mut y));
        assert_eq!(x, Interval::new(0.0, 100.0));
    }

    #[test]
    fn axis_zoomer_expands_below_min_span() {
        let mapper = PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 100.0),
            Interval::new(0.0, 100.0),
        );
        let zoomer = AxisZoomer::new().with_min_span(20.0);
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(zoomer.apply(&mapper, Rect::new(50, 50, 1, 1), &mut x, &mut y));
        assert!(approx(x.width(), 20.0));
        assert!(approx(x.min, 40.5));
        assert!(approx(x.max, 60.5));
        assert!(approx(y.width(), 20.0));
        assert!(approx(y.min, 39.5));
        assert!(approx(y.max, 59.5));
    }

    #[test]
    fn canvas_zoomer_clamps_scale_and_honors_axis_toggles() {
        let mut zoomer = CanvasZoomer::new().with_limits(0.5, 2.0);
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(zoomer.apply(&mut x, &mut y, 1000.0, None));
        assert!(approx(zoomer.scale(), 2.0));
        assert!(approx(x.width(), 50.0));
        assert!(approx(y.width(), 50.0));
        // Already at the upper limit: no further change.
        assert!(!zoomer.apply(&mut x, &mut y, 1000.0, None));
        assert!(approx(x.width(), 50.0));

        assert!(zoomer.apply(&mut x, &mut y, -1000.0, None));
        assert!(approx(zoomer.scale(), 0.5));
        assert!(approx(x.width(), 200.0));
        assert!(approx(y.width(), 200.0));
        assert!(!zoomer.apply(&mut x, &mut y, -1000.0, None));
        assert!(approx(x.width(), 200.0));

        let mut zoomer = CanvasZoomer::new().with_axes(true, false).with_limits(0.5, 2.0);
        let mut x = Interval::new(0.0, 100.0);
        let mut y = Interval::new(0.0, 100.0);
        assert!(zoomer.apply(&mut x, &mut y, 1.0, None));
        assert!(x.width() < 100.0);
        assert_eq!(y, Interval::new(0.0, 100.0));
        zoomer.reset();
        assert!(approx(zoomer.scale(), 1.0));
    }

    #[test]
    fn zoom_stack_push_pop_base_and_max_depth() {
        let view_a = (Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        let view_b = (Interval::new(1.0, 9.0), Interval::new(1.0, 9.0));
        let view_c = (Interval::new(2.0, 8.0), Interval::new(2.0, 8.0));

        let mut stack = ZoomStackTool::new().with_max_depth(2);
        assert!(stack.is_empty());
        assert_eq!(stack.base(), None);
        assert_eq!(stack.pop(), None);

        stack.push(view_a);
        stack.push(view_b);
        stack.push(view_c);
        assert_eq!(stack.depth(), 2, "max depth truncates the oldest intermediate view");
        assert_eq!(stack.base(), Some(view_a), "base is preserved at full depth");

        let rolled = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sink = std::sync::Arc::clone(&rolled);
        stack.view_rolled.connect(move |_| {
            sink.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });

        assert_eq!(stack.pop(), Some(view_c));
        assert_eq!(stack.pop(), Some(view_a));
        assert_eq!(stack.pop(), None, "empty stack returns None");
        assert_eq!(rolled.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(stack.base(), None);

        // Depth zero disables storing; depth one keeps only the base.
        let mut disabled = ZoomStackTool::new().with_max_depth(0);
        disabled.push(view_a);
        assert!(disabled.is_empty());
        let mut single = ZoomStackTool::new().with_max_depth(1);
        single.push(view_a);
        single.push(view_b);
        assert_eq!(single.depth(), 1);
        assert_eq!(single.base(), Some(view_a));
    }
}
