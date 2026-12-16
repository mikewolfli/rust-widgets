// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Curve fitters: spline interpolation and Douglas–Peucker weeding.

use super::spline::{Spline, SplineBasis, SplineParametrization};

/// A strategy that reduces or smooths a polyline.
pub trait CurveFitter {
    /// Fits `points`, returning the resulting polyline.
    fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)>;
}

/// Spline curve fitter producing a smooth interpolating curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplineCurveFitter {
    /// Number of output samples per input segment.
    pub steps_per_segment: usize,
    /// Spline configuration.
    pub spline: Spline,
}

impl Default for SplineCurveFitter {
    fn default() -> Self {
        Self {
            steps_per_segment: 8,
            spline: Spline::new(SplineBasis::Cubic, SplineParametrization::Chordal),
        }
    }
}

impl SplineCurveFitter {
    /// Creates a spline fitter with the given samples per segment.
    pub fn new(steps_per_segment: usize) -> Self {
        Self { steps_per_segment: steps_per_segment.max(1), ..Self::default() }
    }
}

impl CurveFitter for SplineCurveFitter {
    fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        if points.len() < 2 {
            return points.to_vec();
        }
        self.spline.sample(points, self.steps_per_segment.max(1))
    }
}

/// Tolerance-driven shape smoothing fitter.
///
/// Unlike [`WeedingFitter`], which removes points that are already close to the
/// polyline, this fitter first smooths interior samples with a neighbour blend and
/// then simplifies the smoothed shape within the tolerance. Endpoints are kept
/// exactly. A larger tolerance never produces more output points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveSmoothingFitter {
    /// Maximum allowed deviation of the smoothed shape from the smoothed polyline.
    pub tolerance: f64,
}

impl CurveSmoothingFitter {
    /// Creates a smoothing fitter. Negative or non-finite tolerances are treated as zero.
    pub fn new(tolerance: f64) -> Self {
        Self { tolerance: if tolerance.is_finite() && tolerance > 0.0 { tolerance } else { 0.0 } }
    }
}

impl CurveFitter for CurveSmoothingFitter {
    fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        if points.len() <= 2 {
            return points.to_vec();
        }
        if points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            // Non-finite inputs cannot be blended meaningfully; hand them back untouched
            // so the caller keeps its break semantics.
            return points.to_vec();
        }
        if self.tolerance <= 0.0 {
            return points.to_vec();
        }
        let smoothed = smooth_interior(points);
        WeedingFitter::new(self.tolerance).fit(&smoothed)
    }
}

/// Replaces each interior point with a `0.25/0.5/0.25` blend of itself and its neighbours.
fn smooth_interior(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut result = points.to_vec();
    for index in 1..points.len() - 1 {
        let previous = points[index - 1];
        let current = points[index];
        let next = points[index + 1];
        result[index] = (
            previous.0 * 0.25 + current.0 * 0.5 + next.0 * 0.25,
            previous.1 * 0.25 + current.1 * 0.5 + next.1 * 0.25,
        );
    }
    result
}

/// Douglas–Peucker polyline simplification with a tolerance measured in data units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeedingFitter {
    /// Maximum allowed perpendicular distance from the simplified line.
    pub tolerance: f64,
}

impl WeedingFitter {
    /// Creates a weeding fitter. Negative or non-finite tolerances are treated as zero.
    pub fn new(tolerance: f64) -> Self {
        Self { tolerance: if tolerance.is_finite() && tolerance > 0.0 { tolerance } else { 0.0 } }
    }
}

impl CurveFitter for WeedingFitter {
    fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        if points.len() <= 2 {
            return points.to_vec();
        }
        let keep = weed(points, self.tolerance.max(0.0));
        points
            .iter()
            .enumerate()
            .filter(|(index, _)| keep[*index])
            .map(|(_, point)| *point)
            .collect()
    }
}

fn weed(points: &[(f64, f64)], tolerance: f64) -> Vec<bool> {
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    let last = points.len() - 1;
    keep[last] = true;
    let mut stack = vec![(0usize, last)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let mut max_distance = 0.0;
        let mut max_index = start;
        for (offset, point) in points.iter().enumerate().take(end).skip(start + 1) {
            let distance = point_line_distance(*point, points[start], points[end]);
            if distance > max_distance {
                max_distance = distance;
                max_index = offset;
            }
        }
        if max_distance > tolerance {
            keep[max_index] = true;
            stack.push((start, max_index));
            stack.push((max_index, end));
        }
    }
    // Preserve the endpoints; interior points are kept only above tolerance.
    let _ = &mut keep;
    keep
}

fn point_line_distance(point: (f64, f64), start: (f64, f64), end: (f64, f64)) -> f64 {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let length_sq = dx * dx + dy * dy;
    if length_sq <= f64::EPSILON {
        return ((point.0 - start.0).powi(2) + (point.1 - start.1).powi(2)).sqrt();
    }
    let cross = (point.0 - start.0) * dy - (point.1 - start.1) * dx;
    cross.abs() / length_sq.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeding_removes_collinear_points() {
        let points: Vec<(f64, f64)> = (0..=10).map(|i| (i as f64, 2.0 * i as f64)).collect();
        let fitter = WeedingFitter::new(0.01);
        let result = fitter.fit(&points);
        assert_eq!(result, vec![(0.0, 0.0), (10.0, 20.0)]);
        assert_eq!(fitter.fit(&[]), Vec::<(f64, f64)>::new());
        assert_eq!(fitter.fit(&[(1.0, 1.0)]), vec![(1.0, 1.0)]);
    }

    #[test]
    fn weeding_error_is_bounded() {
        let mut points: Vec<(f64, f64)> =
            (0..=100).map(|i| (i as f64, (i as f64 * 0.2).sin())).collect();
        points.push((101.0, 0.5));
        let tolerance = 0.05;
        let result = WeedingFitter::new(tolerance).fit(&points);
        assert!(result.len() < points.len());
        // Every discarded input point lies within tolerance of the retained polyline.
        for original in &points {
            let mut min_distance = f64::INFINITY;
            for pair in result.windows(2) {
                min_distance =
                    min_distance.min(point_segment_distance(*original, pair[0], pair[1]));
            }
            assert!(
                min_distance <= tolerance + 1e-9,
                "dropped point {original:?} exceeds tolerance: {min_distance}"
            );
        }
    }

    fn point_segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let length_sq = dx * dx + dy * dy;
        if length_sq <= f64::EPSILON {
            return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
        }
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length_sq).clamp(0.0, 1.0);
        let proj = (a.0 + t * dx, a.1 + t * dy);
        ((p.0 - proj.0).powi(2) + (p.1 - proj.1).powi(2)).sqrt()
    }

    #[test]
    fn smoothing_fitter_keeps_endpoints_and_respects_monotonic_tolerance() {
        let wave: Vec<(f64, f64)> = (0..=40)
            .map(|index| {
                let x = index as f64 * 0.1;
                (x, (x * 3.0).sin() + (x * 7.0).cos() * 0.3)
            })
            .collect();
        let smoothed = CurveSmoothingFitter::new(0.05).fit(&wave);
        assert_eq!(smoothed.first(), wave.first());
        assert_eq!(smoothed.last(), wave.last());
        let mut previous_len = wave.len() + 1;
        for tolerance in [0.0, 0.01, 0.05, 0.1, 0.25, 0.5] {
            let fitted = CurveSmoothingFitter::new(tolerance).fit(&wave);
            assert!(
                fitted.len() <= previous_len,
                "tolerance {tolerance} produced {} points after {previous_len}",
                fitted.len()
            );
            assert_eq!(fitted.first(), wave.first());
            assert_eq!(fitted.last(), wave.last());
            previous_len = fitted.len();
        }
        // Interior samples actually move when smoothing is enabled.
        let original = CurveSmoothingFitter::new(0.0).fit(&wave);
        let changed = CurveSmoothingFitter::new(0.01).fit(&wave);
        assert_eq!(original, wave);
        assert_ne!(changed, wave, "positive tolerance must smooth the shape");
    }

    #[test]
    fn smoothing_fitter_degenerate_inputs() {
        let fitter = CurveSmoothingFitter::new(0.1);
        assert_eq!(fitter.fit(&[]), Vec::<(f64, f64)>::new());
        assert_eq!(fitter.fit(&[(1.0, 2.0)]), vec![(1.0, 2.0)]);
        assert_eq!(fitter.fit(&[(0.0, 0.0), (2.0, 4.0)]), vec![(0.0, 0.0), (2.0, 4.0)]);
        let nan = [(0.0, 0.0), (f64::NAN, 1.0), (2.0, 2.0)];
        let passthrough = fitter.fit(&nan);
        assert_eq!(passthrough.len(), nan.len());
        assert_eq!(passthrough[0], nan[0]);
        assert!(passthrough[1].0.is_nan() && passthrough[1].1 == 1.0);
        assert_eq!(passthrough[2], nan[2]);
        let negative = CurveSmoothingFitter::new(-5.0);
        assert_eq!(negative.tolerance, 0.0);
    }

    #[test]
    fn spline_fitter_hits_endpoints() {
        let points = [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)];
        let fitter = SplineCurveFitter::new(4);
        let result = fitter.fit(&points);
        assert_eq!(result.first(), Some(&points[0]));
        assert_eq!(result.last(), Some(&points[2]));
        assert_eq!(result.len(), 9);
        assert_eq!(fitter.fit(&[(2.0, 3.0)]), vec![(2.0, 3.0)]);
    }
}
