// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Single-pass argmin/argmax reduction used by min-max downsampling.
//!
//! Non-finite values (NaN or ±inf) are ignored so a stray sample cannot make
//! the bucket's extremes meaningless. Ties keep the first occurrence, matching
//! the strict comparison semantics of the scalar reference loop.

/// Extremes of a finite-valued slice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArgMinMax {
    /// Index of the first minimum.
    pub min_index: usize,
    /// Minimum finite value.
    pub min: f64,
    /// Index of the first maximum.
    pub max_index: usize,
    /// Maximum finite value.
    pub max: f64,
}

/// Finds the finite minimum and maximum in `values` in one pass.
///
/// Returns `None` for an empty slice or when every value is non-finite.
pub fn arg_min_max(values: &[f64]) -> Option<ArgMinMax> {
    let mut result: Option<ArgMinMax> = None;
    for (index, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            continue;
        }
        match &mut result {
            None => {
                result =
                    Some(ArgMinMax { min_index: index, min: value, max_index: index, max: value });
            }
            Some(extremes) => {
                if value < extremes.min {
                    extremes.min = value;
                    extremes.min_index = index;
                }
                if value > extremes.max {
                    extremes.max = value;
                    extremes.max_index = index;
                }
            }
        }
    }
    result
}

/// Finds the finite minimum and maximum `y` values of `points` in one pass.
///
/// Only `y` participates; non-finite `y` values (including a point whose `x`
/// is non-finite) are skipped. Returns local indices into `points`.
pub fn arg_min_max_y(points: &[(f64, f64)]) -> Option<ArgMinMax> {
    let mut result: Option<ArgMinMax> = None;
    for (index, &(_, y)) in points.iter().enumerate() {
        if !y.is_finite() {
            continue;
        }
        match &mut result {
            None => {
                result = Some(ArgMinMax { min_index: index, min: y, max_index: index, max: y });
            }
            Some(extremes) => {
                if y < extremes.min {
                    extremes.min = y;
                    extremes.min_index = index;
                }
                if y > extremes.max {
                    extremes.max = y;
                    extremes.max_index = index;
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extremes_skip_non_finite_values_and_keep_first_ties() {
        let values = [f64::NAN, 3.0, -1.0, f64::INFINITY, 3.0, -1.0, 2.0];
        let result = arg_min_max(&values).expect("finite values exist");
        assert_eq!(result.min, -1.0);
        assert_eq!(result.min_index, 2);
        assert_eq!(result.max, 3.0);
        assert_eq!(result.max_index, 1);

        assert_eq!(arg_min_max(&[]), None);
        assert_eq!(arg_min_max(&[f64::NAN, f64::INFINITY, f64::NEG_INFINITY]), None);
        let single = arg_min_max(&[5.0]).unwrap();
        assert_eq!(single.min_index, 0);
        assert_eq!(single.max_index, 0);
    }

    #[test]
    fn point_reduction_only_reads_y() {
        let points =
            [(0.0, 2.0), (1.0, f64::NAN), (2.0, -5.0), (3.0, 8.0), (4.0, -5.0), (5.0, 8.0)];
        let result = arg_min_max_y(&points).unwrap();
        assert_eq!(result.min_index, 2);
        assert_eq!(result.max_index, 3);
        assert_eq!(arg_min_max_y(&[]), None);
        assert_eq!(arg_min_max_y(&[(0.0, f64::NAN)]), None);
    }
}
