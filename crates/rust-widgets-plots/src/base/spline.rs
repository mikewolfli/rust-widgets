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
    /// interpolation; `Basis` uses quadratic B-spline blending. Endpoints are always
    /// interpolated for `Cubic` and `Local`.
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
