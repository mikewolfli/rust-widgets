// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Sample containers and box-plot statistics.

use super::interval::Interval;

/// A named set of scalar samples.
#[derive(Debug, Clone, PartialEq)]
pub struct SetSample {
    /// Numeric value attached to the set.
    pub value: f64,
    /// The samples in the set.
    pub samples: Vec<f64>,
}

impl SetSample {
    /// Creates a set sample.
    pub fn new(value: f64, samples: Vec<f64>) -> Self {
        Self { value, samples }
    }

    /// Number of samples.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether the set has no samples.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Minimum and maximum sample, or `None` for an empty or non-finite set.
    pub fn extent(&self) -> Option<(f64, f64)> {
        let mut iter = self.samples.iter().copied().filter(|v| v.is_finite());
        let first = iter.next()?;
        let mut min = first;
        let mut max = first;
        for value in iter {
            min = min.min(value);
            max = max.max(value);
        }
        Some((min, max))
    }
}

/// One interval sample: an `x` interval carrying a scalar `y` value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntervalSample {
    /// Horizontal interval.
    pub interval: Interval,
    /// Vertical value.
    pub value: f64,
}

impl IntervalSample {
    /// Creates an interval sample.
    pub fn new(interval: Interval, value: f64) -> Self {
        Self { interval, value }
    }
}

/// Box-plot input: a set of samples plus optional whisker bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxSample {
    /// Samples summarised by the box.
    pub samples: Vec<f64>,
    /// Optional explicit whisker endpoints; `None` derives them from the samples.
    pub whiskers: Option<(f64, f64)>,
    /// Category position or label value associated with the box.
    pub position: f64,
}

impl BoxSample {
    /// Creates a box sample with derived whiskers.
    pub fn new(position: f64, samples: Vec<f64>) -> Self {
        Self { samples, whiskers: None, position }
    }

    /// Creates a box sample with explicit whiskers.
    pub fn with_whiskers(position: f64, samples: Vec<f64>, low: f64, high: f64) -> Self {
        Self { samples, whiskers: Some((low, high)), position }
    }

    /// Computes the descriptive statistics for this sample.
    pub fn stats(&self) -> BoxStats {
        let mut stats = BoxStats::from_samples(&self.samples);
        if let Some((low, high)) = self.whiskers {
            if low.is_finite() && high.is_finite() {
                stats.lower_whisker = low;
                stats.upper_whisker = high;
            }
        }
        stats
    }
}

/// Vector field sample: a position plus a vector and an optional magnitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorSample {
    /// Sample position x.
    pub x: f64,
    /// Sample position y.
    pub y: f64,
    /// Vector component x.
    pub vector_x: f64,
    /// Vector component y.
    pub vector_y: f64,
    /// Optional magnitude used for colour mapping.
    pub magnitude: Option<f64>,
}

impl VectorSample {
    /// Creates a vector sample.
    pub fn new(x: f64, y: f64, vector_x: f64, vector_y: f64) -> Self {
        Self { x, y, vector_x, vector_y, magnitude: None }
    }

    /// Sets an explicit magnitude.
    pub fn with_magnitude(mut self, magnitude: f64) -> Self {
        self.magnitude = Some(magnitude);
        self
    }

    /// The vector length, or the explicit magnitude when set.
    pub fn length(&self) -> f64 {
        self.magnitude.filter(|value| value.is_finite()).unwrap_or_else(|| {
            (self.vector_x * self.vector_x + self.vector_y * self.vector_y).sqrt()
        })
    }
}

/// Descriptive statistics for a box plot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxStats {
    /// Smallest finite sample.
    pub minimum: f64,
    /// Lower whisker.
    pub lower_whisker: f64,
    /// First quartile.
    pub lower_quartile: f64,
    /// Median (second quartile).
    pub median: f64,
    /// Third quartile.
    pub upper_quartile: f64,
    /// Upper whisker.
    pub upper_whisker: f64,
    /// Largest finite sample.
    pub maximum: f64,
    /// Number of finite samples used.
    pub count: usize,
}

impl BoxStats {
    /// Computes box statistics from a sample slice. Non-finite samples are ignored.
    ///
    /// Empty input yields all-zero statistics with `count = 0`.
    pub fn from_samples(samples: &[f64]) -> Self {
        let mut values: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
        if values.is_empty() {
            return Self {
                minimum: 0.0,
                lower_whisker: 0.0,
                lower_quartile: 0.0,
                median: 0.0,
                upper_quartile: 0.0,
                upper_whisker: 0.0,
                maximum: 0.0,
                count: 0,
            };
        }
        values.sort_by(|a, b| a.total_cmp(b));
        let min = values[0];
        let max = values[values.len() - 1];
        let q1 = quantile_sorted(&values, 0.25);
        let median = quantile_sorted(&values, 0.5);
        let q3 = quantile_sorted(&values, 0.75);
        // Whiskers extend to the most extreme samples inside 1.5 * IQR.
        let iqr = q3 - q1;
        let lower_fence = q1 - 1.5 * iqr;
        let upper_fence = q3 + 1.5 * iqr;
        let lower_whisker = values
            .iter()
            .copied()
            .take_while(|v| *v < lower_fence)
            .last()
            .map(|_| lower_fence)
            .unwrap_or(min)
            .max(min)
            .min(q1);
        let upper_whisker = values
            .iter()
            .rev()
            .copied()
            .take_while(|v| *v > upper_fence)
            .last()
            .map(|_| upper_fence)
            .unwrap_or(max)
            .min(max)
            .max(q3);
        Self {
            minimum: min,
            lower_whisker,
            lower_quartile: q1,
            median,
            upper_quartile: q3,
            upper_whisker,
            maximum: max,
            count: values.len(),
        }
    }
}

/// Linear-interpolated quantile of an ascending sorted slice.
fn quantile_sorted(values: &[f64], q: f64) -> f64 {
    if values.len() == 1 {
        return values[0];
    }
    let pos = q.clamp(0.0, 1.0) * (values.len() - 1) as f64;
    let low = pos.floor() as usize;
    let high = pos.ceil() as usize;
    if low == high {
        values[low]
    } else {
        let frac = pos - low as f64;
        values[low] * (1.0 - frac) + values[high] * frac
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_stats_odd_and_even_lengths() {
        let odd = BoxStats::from_samples(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(odd.count, 5);
        assert_eq!(odd.median, 3.0);
        assert_eq!(odd.minimum, 1.0);
        assert_eq!(odd.maximum, 5.0);
        assert!(odd.lower_quartile <= odd.median && odd.median <= odd.upper_quartile);

        let even = BoxStats::from_samples(&[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(even.median, 2.5);
        assert_eq!(even.lower_quartile, 1.75);
        assert_eq!(even.upper_quartile, 3.25);
    }

    #[test]
    fn box_stats_duplicates_and_non_finite() {
        let s = BoxStats::from_samples(&[2.0, 2.0, 2.0, f64::NAN, f64::INFINITY]);
        assert_eq!(s.count, 3);
        assert_eq!(s.median, 2.0);
        assert_eq!(s.minimum, 2.0);
        assert_eq!(s.maximum, 2.0);
        let empty = BoxStats::from_samples(&[]);
        assert_eq!(empty.count, 0);
        assert_eq!(empty.median, 0.0);
    }

    #[test]
    fn samples_helpers() {
        let set = SetSample::new(7.0, vec![3.0, 1.0, 2.0]);
        assert_eq!(set.len(), 3);
        assert_eq!(set.extent(), Some((1.0, 3.0)));
        assert!(SetSample::new(0.0, vec![]).is_empty());
        let vector = VectorSample::new(0.0, 0.0, 3.0, 4.0);
        assert_eq!(vector.length(), 5.0);
        assert_eq!(vector.with_magnitude(9.0).length(), 9.0);
    }
}
