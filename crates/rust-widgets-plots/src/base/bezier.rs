// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! de Casteljau Bézier evaluation.

/// Evaluates a Bézier curve of arbitrary degree at parameter `t` using de Casteljau's
/// algorithm.
///
/// `t` is clamped to `0.0..=1.0`. An empty control polygon returns `(0.0, 0.0)`; a single
/// control point returns that point for every `t`. Non-finite inputs yield `(f64::NAN, f64::NAN)`.
pub fn bezier_eval(control: &[(f64, f64)], t: f64) -> (f64, f64) {
    if control.is_empty() {
        return (0.0, 0.0);
    }
    if !t.is_finite() || control.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return (f64::NAN, f64::NAN);
    }
    if control.len() == 1 {
        return control[0];
    }
    let t = t.clamp(0.0, 1.0);
    let mut points: Vec<(f64, f64)> = control.to_vec();
    while points.len() > 1 {
        let mut next = Vec::with_capacity(points.len() - 1);
        for pair in points.windows(2) {
            next.push((
                pair[0].0 * (1.0 - t) + pair[1].0 * t,
                pair[0].1 * (1.0 - t) + pair[1].1 * t,
            ));
        }
        points = next;
    }
    points[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_are_interpolated() {
        let control = [(0.0, 1.0), (10.0, 20.0), (30.0, -5.0), (40.0, 2.0)];
        assert_eq!(bezier_eval(&control, 0.0), control[0]);
        assert_eq!(bezier_eval(&control, 1.0), control[control.len() - 1]);
        assert_eq!(bezier_eval(&control, -1.0), control[0]);
        assert_eq!(bezier_eval(&control, 2.0), control[control.len() - 1]);
    }

    #[test]
    fn quadratic_midpoint_matches_formula() {
        let control = [(0.0, 0.0), (2.0, 4.0), (4.0, 0.0)];
        let mid = bezier_eval(&control, 0.5);
        // B(0.5) = 0.25 P0 + 0.5 P1 + 0.25 P2 = (2.0, 2.0)
        assert!((mid.0 - 2.0).abs() < 1e-12);
        assert!((mid.1 - 2.0).abs() < 1e-12);
    }

    #[test]
    fn degenerate_inputs() {
        assert_eq!(bezier_eval(&[], 0.5), (0.0, 0.0));
        assert_eq!(bezier_eval(&[(3.0, 4.0)], 0.25), (3.0, 4.0));
        assert!(bezier_eval(&[(0.0, 0.0), (f64::NAN, 1.0)], 0.5).0.is_nan());
        assert!(bezier_eval(&[(0.0, 0.0)], f64::NAN).0.is_nan());
    }
}
