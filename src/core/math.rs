// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared numeric helpers used by core widgets and the plotting crate.

#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;

#[cfg(any(test, all(alloc_frugal, bare_metal)))]
pub(crate) trait FloatRemEuclid {
    fn rem_euclid(self, rhs: Self) -> Self;
}

#[cfg(any(test, all(alloc_frugal, bare_metal)))]
impl FloatRemEuclid for f32 {
    fn rem_euclid(self, rhs: Self) -> Self {
        let remainder = self % rhs;
        if remainder < 0.0 {
            remainder + rhs.abs()
        } else {
            remainder
        }
    }
}

/// Chooses a tick step from the 1-2-5 sequence for a range of `span`.
///
/// The result is the smallest value of the form `{1,2,5} * 10^n` that keeps the
/// number of intervals at or below `target`. A non-positive or non-finite span
/// answers `1.0`, which is a valid step for an empty axis.
///
/// This is the single definition shared by the timeline widget and the plotting
/// suite (principle #54).
pub fn nice_tick_step(span: f64, target: usize) -> f64 {
    if !span.is_finite() || span <= 0.0 || target == 0 {
        return 1.0;
    }
    let raw = span / target as f64;
    if !raw.is_finite() || raw <= 0.0 {
        return 1.0;
    }
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let multiplier = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    multiplier * magnitude
}

#[cfg(test)]
mod tests {
    use super::{nice_tick_step, FloatRemEuclid};

    #[cfg(feature = "mini")]
    #[test]
    fn float_trait_methods_cover_f32_and_f64() {
        use num_traits::Float;

        assert_eq!(Float::round(-1.5_f32), -2.0);
        assert_eq!(Float::floor(-1.5_f64), -2.0);
        assert_eq!(Float::ceil(-1.5_f32), -1.0);
        assert_eq!(Float::sqrt(9.0_f64), 3.0);
        assert!(Float::sqrt(-1.0_f32).is_nan());
        assert_eq!(Float::powi(2.0_f32, -3), 0.125);
        assert_eq!(Float::powf(4.0_f64, 0.5), 2.0);
        let (sin, cos) = Float::sin_cos(core::f32::consts::FRAC_PI_2);
        assert!((sin - 1.0).abs() < 1e-6 && cos.abs() < 1e-6);
    }

    #[test]
    fn float_rem_euclid_matches_standard_edge_cases() {
        for value in [-f32::INFINITY, -7.0, -0.0, 0.0, 7.0, f32::INFINITY, f32::NAN] {
            for divisor in [-f32::INFINITY, -3.0, -0.0, 0.0, 3.0, f32::INFINITY, f32::NAN] {
                let expected = value.rem_euclid(divisor);
                let actual = FloatRemEuclid::rem_euclid(value, divisor);
                assert!(
                    expected.is_nan() && actual.is_nan() || expected.to_bits() == actual.to_bits()
                );
            }
        }
    }

    #[test]
    fn nice_tick_step_follows_one_two_five() {
        assert_eq!(nice_tick_step(10.0, 5), 2.0);
        assert_eq!(nice_tick_step(1.0, 10), 0.1);
        assert_eq!(nice_tick_step(0.0, 5), 1.0);
        assert_eq!(nice_tick_step(f64::NAN, 5), 1.0);
    }
}
