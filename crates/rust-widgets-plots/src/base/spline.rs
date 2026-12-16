// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Spline basis families, parametrization and polynomial evaluation.

/// Spline basis families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplineBasis {
    /// B-spline basis.
    Basis,
    /// Cubic interpolating spline.
    Cubic,
    /// Local cubic spline (Catmull-Rom style).
    Local,
    /// Heuristic visually pleasing spline with automatic tangents.
    Heuristic,
}

/// How curve parameter values are derived from points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplineParametrization {
    /// Uniform parameter spacing.
    Uniform,
    /// Chord-length parameter spacing.
    Chordal,
    /// Centripetal (square root of chord length) spacing.
    Centripetal,
}

/// Polynomial piece `a + b*t + c*t^2 + d*t^3`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SplinePolynomial {
    /// Constant coefficient.
    pub a: f64,
    /// Linear coefficient.
    pub b: f64,
    /// Quadratic coefficient.
    pub c: f64,
    /// Cubic coefficient.
    pub d: f64,
}

impl SplinePolynomial {
    /// Evaluates the polynomial at `t`.
    pub fn value(&self, t: f64) -> f64 {
        self.a + t * (self.b + t * (self.c + t * self.d))
    }

    /// Derivative at `t`.
    pub fn derivative(&self, t: f64) -> f64 {
        self.b + t * (2.0 * self.c + t * 3.0 * self.d)
    }
}

/// Marker wrapper for the basis spline family.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SplineBasisFamily;
/// Cubic spline helper type.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SplineCubic;
/// Local spline helper type.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SplineLocal;

/// A spline configuration and curve evaluator over 2D points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spline {
    /// Basis family.
    pub basis: SplineBasis,
    /// Parametrization used to space knots.
    pub parametrization: SplineParametrization,
}

impl Default for Spline {
    fn default() -> Self {
        Self { basis: SplineBasis::Cubic, parametrization: SplineParametrization::Chordal }
    }
}

impl Spline {
    /// Creates a spline.
    pub fn new(basis: SplineBasis, parametrization: SplineParametrization) -> Self {
        Self { basis, parametrization }
    }

    /// Parameter values for a point list according to the configured parametrization.
    pub fn parameters(&self, points: &[(f64, f64)]) -> Vec<f64> {
        if points.len() < 2 {
            return vec![0.0; points.len()];
        }
        let mut params = Vec::with_capacity(points.len());
        params.push(0.0);
        for pair in points.windows(2) {
            let dx = pair[1].0 - pair[0].0;
            let dy = pair[1].1 - pair[0].1;
            let chord = (dx * dx + dy * dy).sqrt();
            let step = match self.parametrization {
                SplineParametrization::Uniform => 1.0,
                SplineParametrization::Chordal => chord.max(1e-9),
                SplineParametrization::Centripetal => chord.sqrt().max(1e-9),
            };
            let last = *params.last().unwrap_or(&0.0);
            params.push(last + step);
        }
        params
    }

    /// Evaluates the spline at a position inside segment `index` with local parameter `t` in
    /// `0..=1`.
    ///
    /// `SplineBasis::Cubic` uses Catmull-Rom Hermite interpolation; `Local` uses linear
    /// interpolation; `Basis` uses quadratic B-spline blending; `Heuristic` uses the
    /// auto-tangent Hermite curve of [`SplineHeuristic`]. Endpoints are always interpolated
    /// for `Cubic`, `Local` and `Heuristic`.
    pub fn eval_segment(&self, points: &[(f64, f64)], index: usize, t: f64) -> (f64, f64) {
        if points.is_empty() {
            return (0.0, 0.0);
        }
        if points.len() == 1 || index + 1 >= points.len() {
            return *points.last().unwrap_or(&(0.0, 0.0));
        }
        let t = t.clamp(0.0, 1.0);
        let p1 = points[index];
        let p2 = points[index + 1];
        match self.basis {
            SplineBasis::Local => (p1.0 + (p2.0 - p1.0) * t, p1.1 + (p2.1 - p1.1) * t),
            SplineBasis::Basis => {
                let p0 = if index > 0 { points[index - 1] } else { p1 };
                let b0 = (1.0 - t) * (1.0 - t) * 0.5;
                let b1 = 0.5 + t - t * t;
                let b2 = t * t * 0.5;
                (p0.0 * b0 + p1.0 * b1 + p2.0 * b2, p0.1 * b0 + p1.1 * b1 + p2.1 * b2)
            }
            SplineBasis::Heuristic => SplineHeuristic::default().eval_segment(points, index, t),
            SplineBasis::Cubic => {
                let p0 = if index > 0 { points[index - 1] } else { p1 };
                let p3 = if index + 2 < points.len() { points[index + 2] } else { p2 };
                let t2 = t * t;
                let t3 = t2 * t;
                let x = 0.5
                    * ((2.0 * p1.0)
                        + (-p0.0 + p2.0) * t
                        + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
                        + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3);
                let y = 0.5
                    * ((2.0 * p1.1)
                        + (-p0.1 + p2.1) * t
                        + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                        + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3);
                (x, y)
            }
        }
    }

    /// Samples the spline at `steps_per_segment` points per segment.
    pub fn sample(&self, points: &[(f64, f64)], steps_per_segment: usize) -> Vec<(f64, f64)> {
        if points.len() < 2 || steps_per_segment == 0 {
            return points.to_vec();
        }
        let mut result = Vec::with_capacity((points.len() - 1) * steps_per_segment + 1);
        for index in 0..points.len() - 1 {
            for step in 0..steps_per_segment {
                let t = step as f64 / steps_per_segment as f64;
                result.push(self.eval_segment(points, index, t));
            }
        }
        result.push(*points.last().unwrap());
        result
    }

    /// Piecewise polynomial for a segment evaluated coordinate-wise (approximate cubic fit).
    pub fn polynomial(
        &self,
        points: &[(f64, f64)],
        index: usize,
    ) -> (SplinePolynomial, SplinePolynomial) {
        if points.len() < 2 || index + 1 >= points.len() {
            let constant = points.first().copied().unwrap_or((0.0, 0.0));
            return (
                SplinePolynomial { a: constant.0, b: 0.0, c: 0.0, d: 0.0 },
                SplinePolynomial { a: constant.1, b: 0.0, c: 0.0, d: 0.0 },
            );
        }
        let start = self.eval_segment(points, index, 0.0);
        let mid = self.eval_segment(points, index, 0.5);
        let end = self.eval_segment(points, index, 1.0);
        // Fit a quadratic through t = 0, 0.5, 1 expressed as a cubic with d = 0.
        let (ax, bx, cx) = fit_quadratic(start.0, end.0, mid.0);
        let (ay, by, cy) = fit_quadratic(start.1, end.1, mid.1);
        (
            SplinePolynomial { a: ax, b: bx, c: cx, d: 0.0 },
            SplinePolynomial { a: ay, b: by, c: cy, d: 0.0 },
        )
    }
}

fn fit_quadratic(start: f64, end: f64, mid: f64) -> (f64, f64, f64) {
    // f(t) = a + b t + c t^2 with a = start, b + c = end - start, 0.5b + 0.25c = mid - start.
    let a = start;
    let delta = end - start;
    let half = mid - start;
    // b = delta - c; 0.5(delta - c) + 0.25c = half => 0.5 delta - 0.25 c = half
    let c = (0.5 * delta - half) * 4.0;
    let b = delta - c;
    (a, b, c)
}

/// Heuristic visually pleasing spline through 2D points.
///
/// Each segment is a cubic Hermite curve whose tangents are taken from the
/// neighbouring points, so the curve passes through every input point and stays
/// first-order continuous across joins without requiring monotonic or local
/// parametrization. `tension` scales the tangent magnitude (`0.5` is the classic
/// Catmull-Rom weighting); zero produces straight segments.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplineHeuristic {
    /// Tangent weighting in `0.0..=1.0`.
    pub tension: f64,
}

impl Default for SplineHeuristic {
    fn default() -> Self {
        Self { tension: 0.5 }
    }
}

impl SplineHeuristic {
    /// Creates a heuristic spline with the default tension.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the tangent tension, clamped to `0.0..=1.0`.
    pub fn with_tension(mut self, tension: f64) -> Self {
        self.tension = if tension.is_finite() { tension.clamp(0.0, 1.0) } else { 0.5 };
        self
    }

    /// The equivalent [`Spline`] configuration.
    pub fn spline(&self) -> Spline {
        Spline::new(SplineBasis::Heuristic, SplineParametrization::Chordal)
    }

    /// Evaluates segment `index` at local parameter `t` in `0..=1`.
    pub fn eval_segment(&self, points: &[(f64, f64)], index: usize, t: f64) -> (f64, f64) {
        if points.is_empty() {
            return (0.0, 0.0);
        }
        if points.len() == 1 || index + 1 >= points.len() {
            return *points.last().unwrap_or(&(0.0, 0.0));
        }
        let t = t.clamp(0.0, 1.0);
        let p1 = points[index];
        let p2 = points[index + 1];
        let tension = if self.tension.is_finite() { self.tension.clamp(0.0, 1.0) } else { 0.5 };
        let m1 = heuristic_tangent(points, index, tension);
        let m2 = heuristic_tangent(points, index + 1, tension);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        (
            h00 * p1.0 + h10 * m1.0 + h01 * p2.0 + h11 * m2.0,
            h00 * p1.1 + h10 * m1.1 + h01 * p2.1 + h11 * m2.1,
        )
    }

    /// Samples `steps_per_segment` points per segment.
    pub fn sample(&self, points: &[(f64, f64)], steps_per_segment: usize) -> Vec<(f64, f64)> {
        if points.len() < 2 || steps_per_segment == 0 {
            return points.to_vec();
        }
        let mut result = Vec::with_capacity((points.len() - 1) * steps_per_segment + 1);
        for index in 0..points.len() - 1 {
            for step in 0..steps_per_segment {
                let t = step as f64 / steps_per_segment as f64;
                result.push(self.eval_segment(points, index, t));
            }
        }
        result.push(*points.last().unwrap_or(&(0.0, 0.0)));
        result
    }
}

/// Automatic tangent at point `index` scaled by `tension`.
fn heuristic_tangent(points: &[(f64, f64)], index: usize, tension: f64) -> (f64, f64) {
    let last = points.len() - 1;
    if index == 0 {
        let d = (points[1].0 - points[0].0, points[1].1 - points[0].1);
        (d.0 * tension * 2.0, d.1 * tension * 2.0)
    } else if index == last {
        let d = (points[last].0 - points[last - 1].0, points[last].1 - points[last - 1].1);
        (d.0 * tension * 2.0, d.1 * tension * 2.0)
    } else {
        let d =
            (points[index + 1].0 - points[index - 1].0, points[index + 1].1 - points[index - 1].1);
        (d.0 * tension, d.1 * tension)
    }
}

// Convenience aliases matching the documented family names.
#[allow(non_snake_case)]
pub mod family {
    pub use super::SplineBasis as SplineBasisKind;
}

/// Alias exposing the basis family under the documented type name.
pub type SplineBasisType = SplineBasis;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_passes_through_endpoints() {
        let points = [(0.0, 0.0), (1.0, 2.0), (2.0, 1.0), (3.0, 3.0)];
        let spline = Spline::new(SplineBasis::Cubic, SplineParametrization::Chordal);
        for (index, point) in points.iter().enumerate().take(points.len() - 1) {
            let start = spline.eval_segment(&points, index, 0.0);
            assert!((start.0 - point.0).abs() < 1e-12);
            assert!((start.1 - point.1).abs() < 1e-12);
        }
        let end = spline.eval_segment(&points, 2, 1.0);
        assert!((end.0 - points[3].0).abs() < 1e-12);
        assert!((end.1 - points[3].1).abs() < 1e-12);
    }

    #[test]
    fn local_and_basis_sample_and_degenerate() {
        let points = [(0.0, 0.0), (2.0, 0.0)];
        let local = Spline::new(SplineBasis::Local, SplineParametrization::Uniform);
        assert_eq!(local.eval_segment(&points, 0, 0.5), (1.0, 0.0));
        assert_eq!(local.eval_segment(&[], 0, 0.5), (0.0, 0.0));
        assert_eq!(local.eval_segment(&points, 9, 0.5), points[1]);
        let basis = Spline::new(SplineBasis::Basis, SplineParametrization::Uniform);
        let sampled = basis.sample(&points, 4);
        assert_eq!(sampled.len(), 5);
        assert_eq!(basis.parameters(&points), vec![0.0, 1.0]);
    }

    #[test]
    fn heuristic_spline_interpolates_points_and_is_first_order_continuous() {
        let points = [(0.0, 0.0), (1.0, 2.0), (2.0, 1.0), (3.0, 3.0)];
        let spline = SplineHeuristic::new();
        for index in 0..points.len() - 1 {
            let start = spline.eval_segment(&points, index, 0.0);
            let end = spline.eval_segment(&points, index, 1.0);
            assert!((start.0 - points[index].0).abs() < 1e-12);
            assert!((start.1 - points[index].1).abs() < 1e-12);
            assert!((end.0 - points[index + 1].0).abs() < 1e-12);
            assert!((end.1 - points[index + 1].1).abs() < 1e-12);
        }
        // Compare the incoming and outgoing derivative at each interior joint.
        let eps = 1e-5;
        for joint in 1..points.len() - 1 {
            let before_a = spline.eval_segment(&points, joint - 1, 1.0 - eps);
            let before_b = spline.eval_segment(&points, joint - 1, 1.0);
            let after_a = spline.eval_segment(&points, joint, 0.0);
            let after_b = spline.eval_segment(&points, joint, eps);
            let incoming = ((before_b.0 - before_a.0) / eps, (before_b.1 - before_a.1) / eps);
            let outgoing = ((after_b.0 - after_a.0) / eps, (after_b.1 - after_a.1) / eps);
            assert!((incoming.0 - outgoing.0).abs() < 1e-2, "joint {joint} x slope mismatch");
            assert!((incoming.1 - outgoing.1).abs() < 1e-2, "joint {joint} y slope mismatch");
        }
        // The heuristic basis is reachable through the Spline family as well.
        let via_spline = spline.spline();
        let a = via_spline.eval_segment(&points, 1, 0.4);
        let b = spline.eval_segment(&points, 1, 0.4);
        assert!((a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12);
        assert_eq!(spline.sample(&points, 4).len(), 13);
    }

    #[test]
    fn heuristic_spline_degenerate_inputs() {
        let spline = SplineHeuristic::new().with_tension(0.75);
        assert_eq!(spline.eval_segment(&[], 0, 0.5), (0.0, 0.0));
        assert_eq!(spline.eval_segment(&[(1.0, 2.0)], 0, 0.5), (1.0, 2.0));
        assert_eq!(spline.eval_segment(&[(1.0, 2.0)], 9, 0.5), (1.0, 2.0));
        let two = [(0.0, 0.0), (4.0, 2.0)];
        let mid = spline.eval_segment(&two, 0, 0.5);
        assert!((mid.0 - 2.0).abs() < 1e-12 && (mid.1 - 1.0).abs() < 1e-12);
        assert_eq!(spline.sample(&two, 0), two.to_vec());
        assert_eq!(SplineHeuristic::new().with_tension(f64::NAN).tension, 0.5);
    }

    #[test]
    fn parametrizations_and_polynomial() {
        let points = [(0.0, 0.0), (3.0, 4.0), (6.0, 0.0)];
        let chordal = Spline::new(SplineBasis::Cubic, SplineParametrization::Chordal);
        let p = chordal.parameters(&points);
        assert!((p[1] - 5.0).abs() < 1e-12);
        assert!((p[2] - 10.0).abs() < 1e-12);
        let centripetal = Spline::new(SplineBasis::Cubic, SplineParametrization::Centripetal);
        assert!((centripetal.parameters(&points)[1] - 5.0_f64.sqrt()).abs() < 1e-12);
        let (px, _py) = chordal.polynomial(&points, 0);
        assert!((px.value(0.0) - 0.0).abs() < 1e-9);
        let _ = px.derivative(0.5);
    }
}
