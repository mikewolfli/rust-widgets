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
