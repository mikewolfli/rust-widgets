// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Fixed-size axis rescaler with rebound whenever a zoom clamps at its limits.

use crate::base::Interval;

const EPSILON: f64 = 1e-12;

/// Outcome of one rescale request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RescaleOutcome {
    /// The request did not produce a usable range.
    Unchanged,
    /// The requested span was applied directly.
    Applied,
    /// The span was below the fixed size and rebounded up to it.
    ReboundedMin,
    /// The span was above the maximum size and rebounded down to it.
    ReboundedMax,
}

/// Rescales an axis to a fixed minimum size, rebounding requests below it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisRescaler {
    fixed_span: f64,
    max_span: f64,
}

impl AxisRescaler {
    /// Creates a rescaler whose span never drops below `fixed_span`.
    pub fn new(fixed_span: f64) -> Self {
        let fixed = if fixed_span.is_finite() && fixed_span > 0.0 { fixed_span } else { 1.0 };
        Self { fixed_span: fixed, max_span: f64::MAX }
    }

    /// Sets the maximum span; values below the fixed span clamp up to it.
    pub fn with_max_span(mut self, max_span: f64) -> Self {
        let max = if max_span.is_finite() && max_span > 0.0 {
            max_span.max(self.fixed_span)
        } else {
            self.max_span
        };
        self.max_span = max;
        self
    }

    /// The fixed minimum span.
    pub fn fixed_span(&self) -> f64 {
        self.fixed_span
    }

    /// The maximum span.
    pub fn max_span(&self) -> f64 {
        self.max_span
    }

    /// Rescales `range` to `requested_span` around `anchor`.
    ///
    /// A request below [`Self::fixed_span`] is clamped and reported as
    /// [`RescaleOutcome::ReboundedMin`]; a request above the maximum is reported as
    /// [`RescaleOutcome::ReboundedMax`]. The anchor keeps its relative position in the range.
    pub fn rescale(
        &self,
        range: &mut Interval,
        requested_span: f64,
        anchor: f64,
    ) -> RescaleOutcome {
        if !range.is_valid() || range.width() <= 0.0 {
            return RescaleOutcome::Unchanged;
        }
        if !requested_span.is_finite() || requested_span <= 0.0 {
            return RescaleOutcome::Unchanged;
        }
        let fixed = if self.fixed_span.is_finite() && self.fixed_span > 0.0 {
            self.fixed_span
        } else {
            1.0
        };
        let max =
            if self.max_span.is_finite() && self.max_span >= fixed { self.max_span } else { fixed };
        let anchored = if anchor.is_finite() { anchor } else { range.min + range.width() * 0.5 };
        let fraction = ((anchored - range.min) / range.width()).clamp(0.0, 1.0);
        let clamped = requested_span.clamp(fixed, max);
        let outcome = if requested_span < fixed {
            RescaleOutcome::ReboundedMin
        } else if requested_span > max {
            RescaleOutcome::ReboundedMax
        } else {
            RescaleOutcome::Applied
        };
        let new_min = anchored - fraction * clamped;
        let new_max = new_min + clamped;
        if (new_min - range.min).abs() <= EPSILON && (new_max - range.max).abs() <= EPSILON {
            return if outcome == RescaleOutcome::Applied {
                RescaleOutcome::Unchanged
            } else {
                outcome
            };
        }
        *range = Interval::new(new_min, new_max);
        outcome
    }

    /// Zooms `range` by `factor` (less than one zooms in) and applies fixed-size rebound.
    pub fn zoom(&self, range: &mut Interval, factor: f64, anchor: f64) -> RescaleOutcome {
        if !range.is_valid() || range.width() <= 0.0 {
            return RescaleOutcome::Unchanged;
        }
        if !factor.is_finite() || factor <= 0.0 {
            return RescaleOutcome::Unchanged;
        }
        let requested = range.width() * factor;
        self.rescale(range, requested, anchor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6
    }

    #[test]
    fn zoom_rebound_path_clamps_to_fixed_size_and_max() {
        let rescaler = AxisRescaler::new(20.0).with_max_span(200.0);
        let mut range = Interval::new(0.0, 100.0);
        // Zooming in below the fixed size rebounds to 20 around the midpoint.
        assert_eq!(rescaler.zoom(&mut range, 0.1, 50.0), RescaleOutcome::ReboundedMin);
        assert!(approx(range.width(), 20.0));
        assert!(approx(range.min, 40.0));
        assert!(approx(range.max, 60.0));

        // Another zoom-in stays at the fixed size and still reports the rebound.
        assert_eq!(rescaler.zoom(&mut range, 0.5, 50.0), RescaleOutcome::ReboundedMin);
        assert!(approx(range.width(), 20.0));

        // Zooming out within bounds applies directly.
        assert_eq!(rescaler.zoom(&mut range, 5.0, 50.0), RescaleOutcome::Applied);
        assert!(approx(range.width(), 100.0));

        // Beyond the maximum span rebounds down to the maximum.
        assert_eq!(rescaler.zoom(&mut range, 5.0, 50.0), RescaleOutcome::ReboundedMax);
        assert!(approx(range.width(), 200.0));
    }

    #[test]
    fn rescale_preserves_anchor_fraction() {
        let rescaler = AxisRescaler::new(10.0).with_max_span(1000.0);
        let mut range = Interval::new(0.0, 100.0);
        let anchor = 25.0;
        assert_eq!(rescaler.rescale(&mut range, 50.0, anchor), RescaleOutcome::Applied);
        assert!(approx(range.min, 12.5));
        assert!(approx(range.max, 62.5));
        let fraction = (anchor - range.min) / range.width();
        assert!(approx(fraction, 0.25));
    }

    #[test]
    fn invalid_requests_and_degenerate_inputs_are_unchanged() {
        let rescaler = AxisRescaler::new(f64::NAN);
        assert!(approx(rescaler.fixed_span(), 1.0));
        let mut range = Interval::new(0.0, 100.0);
        assert_eq!(rescaler.zoom(&mut range, f64::NAN, 50.0), RescaleOutcome::Unchanged);
        assert_eq!(rescaler.zoom(&mut range, 0.0, 50.0), RescaleOutcome::Unchanged);
        assert_eq!(range, Interval::new(0.0, 100.0));
        let mut empty = Interval::empty();
        assert_eq!(rescaler.rescale(&mut empty, 5.0, 0.0), RescaleOutcome::Unchanged);
        assert!(empty.is_empty());
        // A non-finite anchor falls back to the range midpoint.
        assert_eq!(rescaler.zoom(&mut range, 1.0, f64::NAN), RescaleOutcome::Unchanged);
        let mut range = Interval::new(0.0, 100.0);
        let rescaler = AxisRescaler::new(10.0);
        assert_eq!(rescaler.zoom(&mut range, 0.5, f64::NAN), RescaleOutcome::Applied);
        assert!(approx(range.width(), 50.0));
        assert!(approx(range.min + range.max, 100.0));
    }
}
