// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Angle-wrap-aware polar fitter.
//!
//! Angles are unwrapped to a continuous sequence before fitting, so a curve passing through
//! the ±180° seam is interpolated smoothly instead of cutting across the plot; the fitted
//! angles are wrapped back to `(-PI, PI]` as [`PolarPoint`] values.

use crate::base::geometry::normalize_angle;
use crate::base::{CurveFitter, PolarPoint, SplineCurveFitter};

/// Fits polar samples after unwrapping their angles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PolarFitter {
    /// Number of output samples per input segment.
    pub steps_per_segment: usize,
}

impl PolarFitter {
    /// Creates a fitter with the given samples per segment (at least one).
    pub fn new(steps_per_segment: usize) -> Self {
        Self { steps_per_segment: steps_per_segment.max(1) }
    }

    /// Builder form for the segment sample count.
    pub fn with_steps(mut self, steps_per_segment: usize) -> Self {
        self.steps_per_segment = steps_per_segment.max(1);
        self
    }

    /// Unwraps the finite samples into continuous `(angle, radius)` pairs.
    ///
    /// Each consecutive angle is moved by the shortest signed delta, so a step from 170° to
    /// -170° becomes 170° to 190°. Non-finite samples are skipped.
    pub fn unwrap_angles(&self, points: &[PolarPoint]) -> Vec<(f64, f64)> {
        let mut result = Vec::with_capacity(points.len());
        let mut previous: Option<f64> = None;
        for point in points {
            if !point.radius.is_finite() || !point.angle.is_finite() {
                continue;
            }
            let angle = match previous {
                None => point.angle,
                Some(previous_angle) => {
                    let delta = normalize_angle(point.angle - previous_angle);
                    previous_angle + delta
                }
            };
            previous = Some(angle);
            result.push((angle, point.radius));
        }
        result
    }

    /// Fits `points` across the ±180° seam and wraps the result back to a normalised angle.
    pub fn fit(&self, points: &[PolarPoint]) -> Vec<PolarPoint> {
        let unwrapped = self.unwrap_angles(points);
        if unwrapped.len() < 2 {
            return unwrapped
                .into_iter()
                .map(|(angle, radius)| PolarPoint::new(radius, angle))
                .collect();
        }
        let fitter = SplineCurveFitter::new(self.steps_per_segment);
        let fitted = fitter.fit(&unwrapped);
        fitted
            .into_iter()
            .filter(|(angle, radius)| angle.is_finite() && radius.is_finite())
            .map(|(angle, radius)| PolarPoint::new(radius, angle))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn degrees(value: f64) -> f64 {
        value.to_radians()
    }

    #[test]
    fn unwrap_angles_is_continuous_across_the_seam() {
        let fitter = PolarFitter::new(4);
        let points = vec![
            PolarPoint::new(1.0, degrees(170.0)),
            PolarPoint::new(1.0, degrees(-170.0)),
            PolarPoint::new(1.0, degrees(-150.0)),
        ];
        let unwrapped = fitter.unwrap_angles(&points);
        assert_eq!(unwrapped.len(), 3);
        let tolerance = 1e-9;
        assert!((unwrapped[0].0 - degrees(170.0)).abs() < tolerance);
        assert!((unwrapped[1].0 - degrees(190.0)).abs() < tolerance);
        assert!((unwrapped[2].0 - degrees(210.0)).abs() < tolerance);
        for pair in unwrapped.windows(2) {
            let delta = pair[1].0 - pair[0].0;
            assert!(delta > 0.0 && delta < degrees(30.0), "delta {delta}");
        }

        // Stepping the other way wraps negatively.
        let backwards =
            vec![PolarPoint::new(1.0, degrees(-170.0)), PolarPoint::new(1.0, degrees(170.0))];
        let unwrapped = fitter.unwrap_angles(&backwards);
        assert!((unwrapped[1].0 - degrees(-190.0)).abs() < tolerance);
    }

    #[test]
    fn fit_across_seam_is_smooth_in_cartesian_space() {
        let fitter = PolarFitter::new(4);
        let points =
            vec![PolarPoint::new(1.0, degrees(170.0)), PolarPoint::new(1.0, degrees(190.0))];
        let fitted = fitter.fit(&points);
        assert_eq!(fitted.len(), 5, "(2 - 1) * 4 + 1 samples");
        assert!(fitted
            .iter()
            .all(|p| p.angle > -std::f64::consts::PI && p.angle <= std::f64::consts::PI));

        let cartesian: Vec<(f64, f64)> = fitted.iter().map(|p| p.to_cartesian()).collect();
        for pair in cartesian.windows(2) {
            let distance =
                ((pair[1].0 - pair[0].0).powi(2) + (pair[1].1 - pair[0].1).powi(2)).sqrt();
            assert!(
                distance < 0.2,
                "consecutive fitted samples must stay close across the seam: {distance}"
            );
        }
        let first = fitted.first().unwrap();
        let last = fitted.last().unwrap();
        assert!((first.angle - degrees(170.0)).abs() < 1e-6);
        assert!((last.angle - degrees(-170.0)).abs() < 1e-6);
    }

    #[test]
    fn degenerate_inputs_are_safe() {
        let fitter = PolarFitter::new(0);
        assert_eq!(fitter.steps_per_segment, 1);
        assert!(fitter.fit(&[]).is_empty());
        let single = vec![PolarPoint::new(2.0, 0.5)];
        assert_eq!(fitter.fit(&single), single);
        let with_bad = vec![
            PolarPoint { radius: f64::NAN, angle: 0.0 },
            PolarPoint::new(1.0, 0.0),
            PolarPoint { radius: 1.0, angle: f64::INFINITY },
        ];
        assert_eq!(fitter.unwrap_angles(&with_bad).len(), 1);
        assert_eq!(fitter.fit(&with_bad).len(), 1);
    }
}
