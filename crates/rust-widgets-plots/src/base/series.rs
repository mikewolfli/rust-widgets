// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Series data abstraction and point/interval/set/sample adapters.

use super::interval::Interval;
use super::samples::{IntervalSample, SetSample};

/// A random-access series of `(x, y)` samples with extents.
pub trait SeriesData {
    /// Number of samples.
    fn len(&self) -> usize;

    /// Whether the series has no samples.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sample at `index`, or `None` when out of bounds.
    fn point(&self, index: usize) -> Option<(f64, f64)>;

    /// Horizontal extent of all samples.
    fn x_interval(&self) -> Interval;

    /// Vertical extent of all samples.
    fn y_interval(&self) -> Interval;

    /// Index of the sample nearest to `x`, or `None` when empty.
    fn nearest_index(&self, x: f64) -> Option<usize> {
        if self.is_empty() || !x.is_finite() {
            return None;
        }
        let mut best: Option<(usize, f64)> = None;
        for index in 0..self.len() {
            if let Some((px, _)) = self.point(index) {
                let distance = (px - x).abs();
                if best.is_none_or(|(_, d)| distance < d) {
                    best = Some((index, distance));
                }
            }
        }
        best.map(|(index, _)| index)
    }

    /// All samples as a vector.
    fn to_points(&self) -> Vec<(f64, f64)> {
        (0..self.len()).filter_map(|i| self.point(i)).collect()
    }
}

/// A series backed by owned `(x, y)` points.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PointSeries {
    points: Vec<(f64, f64)>,
}

impl PointSeries {
    /// Creates a point series.
    pub fn new(points: Vec<(f64, f64)>) -> Self {
        Self { points }
    }

    /// Appends a point and returns its index.
    pub fn push(&mut self, x: f64, y: f64) -> usize {
        self.points.push((x, y));
        self.points.len() - 1
    }

    /// Mutable access to the backing points.
    pub fn points_mut(&mut self) -> &mut Vec<(f64, f64)> {
        &mut self.points
    }

    /// The backing points.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }
}

impl SeriesData for PointSeries {
    fn len(&self) -> usize {
        self.points.len()
    }

    fn point(&self, index: usize) -> Option<(f64, f64)> {
        self.points.get(index).copied()
    }

    fn x_interval(&self) -> Interval {
        extent(self.points.iter().map(|p| p.0))
    }

    fn y_interval(&self) -> Interval {
        extent(self.points.iter().map(|p| p.1))
    }
}

/// A series of intervals with one value each, exposed as `(x_mid, value)` points.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IntervalSeries {
    samples: Vec<IntervalSample>,
}

impl IntervalSeries {
    /// Creates an interval series.
    pub fn new(samples: Vec<IntervalSample>) -> Self {
        Self { samples }
    }

    /// The interval samples.
    pub fn samples(&self) -> &[IntervalSample] {
        &self.samples
    }

    /// Appends an interval sample.
    pub fn push(&mut self, sample: IntervalSample) {
        self.samples.push(sample);
    }
}

impl SeriesData for IntervalSeries {
    fn len(&self) -> usize {
        self.samples.len()
    }

    fn point(&self, index: usize) -> Option<(f64, f64)> {
        let sample = self.samples.get(index)?;
        Some((sample.interval.min * 0.5 + sample.interval.max * 0.5, sample.value))
    }

    fn x_interval(&self) -> Interval {
        let mut result = Interval::empty();
        for sample in &self.samples {
            result.extend_interval(&sample.interval);
        }
        result
    }

    fn y_interval(&self) -> Interval {
        extent(self.samples.iter().map(|s| s.value))
    }
}

/// A series backed by set samples; each set is represented by its mean value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetSeries {
    samples: Vec<SetSample>,
}

impl SetSeries {
    /// Creates a set series.
    pub fn new(samples: Vec<SetSample>) -> Self {
        Self { samples }
    }

    /// The underlying set samples.
    pub fn samples(&self) -> &[SetSample] {
        &self.samples
    }
}

impl SeriesData for SetSeries {
    fn len(&self) -> usize {
        self.samples.len()
    }

    fn point(&self, index: usize) -> Option<(f64, f64)> {
        let sample = self.samples.get(index)?;
        let (min, max) = sample.extent()?;
        Some((sample.value, min * 0.5 + max * 0.5))
    }

    fn x_interval(&self) -> Interval {
        extent(self.samples.iter().map(|s| s.value))
    }

    fn y_interval(&self) -> Interval {
        let mut result = Interval::empty();
        for sample in &self.samples {
            if let Some((min, max)) = sample.extent() {
                result.extend_point(min);
                result.extend_point(max);
            }
        }
        result
    }
}

/// A series backed by one scalar per sample index (`x = index`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SampleSeries {
    values: Vec<f64>,
}

impl SampleSeries {
    /// Creates a sample series.
    pub fn new(values: Vec<f64>) -> Self {
        Self { values }
    }

    /// The scalar values.
    pub fn values(&self) -> &[f64] {
        &self.values
    }
}

impl SeriesData for SampleSeries {
    fn len(&self) -> usize {
        self.values.len()
    }

    fn point(&self, index: usize) -> Option<(f64, f64)> {
        self.values.get(index).map(|value| (index as f64, *value))
    }

    fn x_interval(&self) -> Interval {
        if self.values.is_empty() {
            Interval::empty()
        } else {
            Interval::new(0.0, self.values.len() as f64 - 1.0)
        }
    }

    fn y_interval(&self) -> Interval {
        extent(self.values.iter().copied())
    }
}

fn extent<I: Iterator<Item = f64>>(values: I) -> Interval {
    let mut interval = Interval::empty();
    for value in values {
        interval.extend_point(value);
    }
    interval
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_range_is_none_and_empty_is_safe() {
        let empty = PointSeries::new(Vec::new());
        assert_eq!(empty.point(0), None);
        assert_eq!(empty.nearest_index(1.0), None);
        assert!(empty.is_empty());
        let series = PointSeries::new(vec![(0.0, 1.0), (2.0, 3.0)]);
        assert_eq!(series.point(5), None);
        assert_eq!(series.x_interval(), Interval::new(0.0, 2.0));
        assert_eq!(series.y_interval(), Interval::new(1.0, 3.0));
        assert_eq!(series.nearest_index(1.9), Some(1));
    }

    #[test]
    fn adapters_map_samples() {
        let interval_series =
            IntervalSeries::new(vec![IntervalSample::new(Interval::new(0.0, 4.0), 7.0)]);
        assert_eq!(interval_series.point(0), Some((2.0, 7.0)));
        assert_eq!(interval_series.point(1), None);

        let set_series = SetSeries::new(vec![SetSample::new(1.0, vec![2.0, 4.0])]);
        assert_eq!(set_series.point(0), Some((1.0, 3.0)));
        assert_eq!(set_series.y_interval(), Interval::new(2.0, 4.0));

        let sample_series = SampleSeries::new(vec![10.0, 20.0]);
        assert_eq!(sample_series.point(1), Some((1.0, 20.0)));
        assert_eq!(sample_series.x_interval(), Interval::new(0.0, 1.0));
    }

    #[test]
    fn all_nan_samples_give_empty_extent() {
        let series = PointSeries::new(vec![(f64::NAN, f64::NAN)]);
        assert!(series.x_interval().is_empty());
        assert!(series.y_interval().is_empty());
    }
}
