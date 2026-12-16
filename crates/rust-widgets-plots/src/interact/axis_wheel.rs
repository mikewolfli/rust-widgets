// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Single-axis wheel interaction scroller/zoomer with bounds clamping.

use crate::base::Interval;

use super::zoom::scale_interval;

/// The data axis driven by an [`AxisWheelScroller`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollAxis {
    /// Horizontal axis.
    X,
    /// Vertical axis.
    Y,
}

/// How a wheel delta transforms the axis range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisWheelMode {
    /// Positive delta zooms in around the anchor (default).
    #[default]
    Zoom,
    /// Positive delta scrolls the range forward along the axis.
    Scroll,
}

/// A wheel interaction bound to one axis range.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisWheelScroller {
    /// Axis handled by this interaction.
    pub axis: ScrollAxis,
    /// Whether the interaction responds to wheel input.
    pub enabled: bool,
    /// Interaction mode (zoom or scroll).
    pub mode: AxisWheelMode,
    /// Zoom factor per wheel notch (values `> 1` zoom in for positive delta).
    pub zoom_factor: f64,
    /// Scroll sensitivity in axis spans per wheel unit.
    pub scroll_sensitivity: f64,
    /// Reverses the wheel direction when true.
    pub reverse: bool,
    /// Smallest allowed axis span.
    pub min_span: f64,
    /// Largest allowed axis span.
    pub max_span: f64,
    /// Optional data bounds the range is clamped into.
    pub bounds: Option<Interval>,
}

impl Default for AxisWheelScroller {
    fn default() -> Self {
        Self::new(ScrollAxis::Y)
    }
}

impl AxisWheelScroller {
    /// Creates an enabled zoombox scroller for `axis`.
    pub fn new(axis: ScrollAxis) -> Self {
        Self {
            axis,
            enabled: true,
            mode: AxisWheelMode::Zoom,
            zoom_factor: 1.1,
            scroll_sensitivity: 0.1,
            reverse: false,
            min_span: 1e-12,
            max_span: 1e12,
            bounds: None,
        }
    }

    /// Builder helper enabling or disabling the interaction.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Builder helper setting the zoom factor.
    pub fn with_zoom_factor(mut self, factor: f64) -> Self {
        self.zoom_factor = factor;
        self
    }

    /// Builder helper setting scroll sensitivity.
    pub fn with_scroll_sensitivity(mut self, sensitivity: f64) -> Self {
        self.scroll_sensitivity = sensitivity;
        self
    }

    /// Builder helper reversing the wheel direction.
    pub fn with_reverse(mut self, reverse: bool) -> Self {
        self.reverse = reverse;
        self
    }

    /// Builder helper selecting the interaction mode.
    pub fn with_mode(mut self, mode: AxisWheelMode) -> Self {
        self.mode = mode;
        self
    }

    /// Builder helper setting span limits and optional bounds.
    pub fn with_limits(mut self, min_span: f64, max_span: f64) -> Self {
        let min = if min_span.is_finite() && min_span > 0.0 { min_span } else { 1e-12 };
        let max = if max_span.is_finite() && max_span > 0.0 { max_span } else { 1e12 };
        self.min_span = min;
        self.max_span = max.max(min);
        self
    }

    /// Builder helper setting the data bounds.
    pub fn with_bounds(mut self, bounds: Option<Interval>) -> Self {
        self.bounds = bounds;
        self
    }

    /// Applies a wheel delta to `range`.
    ///
    /// Positive delta zooms in (or scrolls forward); `reverse` flips the sign.
    /// Disabled interactions, non-finite/zero deltas and invalid factors leave
    /// `range` untouched and return `false`. The result is clamped to the span
    /// limits and bounds.
    pub fn apply(&self, range: &mut Interval, delta: f64, anchor: Option<f64>) -> bool {
        if !self.enabled || !delta.is_finite() || delta == 0.0 || !range.is_valid() {
            return false;
        }
        let delta = if self.reverse { -delta } else { delta };
        match self.mode {
            AxisWheelMode::Zoom => {
                if !self.zoom_factor.is_finite() || self.zoom_factor <= 1.0 {
                    return false;
                }
                let factor = self.zoom_factor.powf(-delta);
                let Some(next) = scale_interval(
                    *range,
                    factor,
                    anchor,
                    self.min_span,
                    self.max_span,
                    self.bounds,
                ) else {
                    return false;
                };
                *range = next;
                true
            }
            AxisWheelMode::Scroll => {
                if !self.scroll_sensitivity.is_finite() || self.scroll_sensitivity <= 0.0 {
                    return false;
                }
                let span = range.width();
                if span <= 0.0 {
                    return false;
                }
                let shift = delta * self.scroll_sensitivity * span;
                if !shift.is_finite() || shift == 0.0 {
                    return false;
                }
                let mut min = range.min + shift;
                let mut max = range.max + shift;
                if let Some(bounds) = self.bounds.filter(|b| b.is_valid() && b.width() > 0.0) {
                    if span >= bounds.width() {
                        min = bounds.min;
                        max = bounds.max;
                    } else if min < bounds.min {
                        min = bounds.min;
                        max = min + span;
                    } else if max > bounds.max {
                        max = bounds.max;
                        min = max - span;
                    }
                }
                if (min - range.min).abs() <= 1e-12 && (max - range.max).abs() <= 1e-12 {
                    return false;
                }
                *range = Interval::new(min, max);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_clamps_span_and_ignores_disabled_axis() {
        let scroller =
            AxisWheelScroller::new(ScrollAxis::X).with_limits(1.0, 20.0).with_zoom_factor(2.0);
        let mut range = Interval::new(0.0, 10.0);
        assert!(scroller.apply(&mut range, 1.0, Some(5.0)));
        assert!((range.width() - 5.0).abs() < 1e-9);
        assert!((range.min + range.max - 10.0).abs() < 1e-9);
        // Clamp at min span.
        assert!(scroller.apply(&mut range, 10.0, None));
        assert!((range.width() - 1.0).abs() < 1e-9);
        // Clamp at max span.
        let mut wide = Interval::new(0.0, 50.0);
        let bounded = scroller.clone().with_limits(1.0, 20.0);
        assert!(bounded.apply(&mut wide, -2.0, None));
        assert!((wide.width() - 20.0).abs() < 1e-9);

        let disabled = scroller.with_enabled(false);
        let mut unchanged = Interval::new(0.0, 10.0);
        assert!(!disabled.apply(&mut unchanged, 1.0, None));
        assert_eq!(unchanged, Interval::new(0.0, 10.0));
    }

    #[test]
    fn wheel_direction_semantics_and_sensitivity() {
        let scroller = AxisWheelScroller::new(ScrollAxis::Y).with_zoom_factor(2.0);
        let mut shrinking = Interval::new(0.0, 10.0);
        assert!(scroller.apply(&mut shrinking, 1.0, None));
        assert!(shrinking.width() < 10.0, "positive delta zooms in");

        let reversed = scroller.clone().with_reverse(true);
        let mut growing = Interval::new(0.0, 10.0);
        assert!(reversed.apply(&mut growing, 1.0, None));
        assert!(growing.width() > 10.0, "reversed positive delta zooms out");

        let fast = AxisWheelScroller::new(ScrollAxis::X).with_zoom_factor(4.0);
        let mut a = Interval::new(0.0, 10.0);
        let mut b = Interval::new(0.0, 10.0);
        assert!(scroller.apply(&mut a, 1.0, None));
        assert!(fast.apply(&mut b, 1.0, None));
        assert!(b.width() < a.width(), "larger factor changes more");
        assert!(!scroller.apply(&mut a, 0.0, None));
        assert!(!scroller.apply(&mut a, f64::NAN, None));
    }

    #[test]
    fn scroll_mode_moves_range_and_clamps_to_bounds() {
        let scroller = AxisWheelScroller::new(ScrollAxis::X)
            .with_mode(AxisWheelMode::Scroll)
            .with_scroll_sensitivity(0.5)
            .with_bounds(Some(Interval::new(0.0, 100.0)));
        let mut range = Interval::new(10.0, 20.0);
        assert!(scroller.apply(&mut range, 1.0, None));
        assert!((range.min - 15.0).abs() < 1e-9 && (range.max - 25.0).abs() < 1e-9);
        let mut at_edge = Interval::new(0.0, 10.0);
        assert!(!scroller.apply(&mut at_edge, -1.0, None), "clamped at lower bound");
        assert_eq!(at_edge, Interval::new(0.0, 10.0));
        let mut at_upper = Interval::new(90.0, 100.0);
        assert!(!scroller.apply(&mut at_upper, 1.0, None));
        assert_eq!(at_upper, Interval::new(90.0, 100.0));
        let mut invalid = Interval::empty();
        assert!(!scroller.apply(&mut invalid, 1.0, None));
    }
}
