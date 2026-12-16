// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Two-dimensional binning operator (scatter points to a count grid).

use super::interval::Interval;
use super::raster::MatrixRaster;

/// A rectangular 2D histogram accumulating point counts per cell.
///
/// Points outside `x_range`/`y_range` (or with non-finite coordinates) are
/// counted as outliers and do not enter the grid. Row 0 is the lowest y bin.
#[derive(Debug, Clone, PartialEq)]
pub struct Bin2D {
    x_bins: usize,
    y_bins: usize,
    x_range: Interval,
    y_range: Interval,
    counts: Vec<usize>,
    outliers: usize,
}

impl Bin2D {
    /// Creates an empty bin grid. Returns `None` when either bin count is zero
    /// or either range is invalid.
    pub fn new(x_bins: usize, y_bins: usize, x_range: Interval, y_range: Interval) -> Option<Self> {
        if x_bins == 0 || y_bins == 0 || !x_range.is_valid() || !y_range.is_valid() {
            return None;
        }
        Some(Self {
            x_bins,
            y_bins,
            x_range,
            y_range,
            counts: vec![0; x_bins * y_bins],
            outliers: 0,
        })
    }

    /// Builds a bin grid from `(x, y)` points.
    pub fn from_points(
        x_bins: usize,
        y_bins: usize,
        x_range: Interval,
        y_range: Interval,
        points: &[(f64, f64)],
    ) -> Option<Self> {
        let mut bins = Self::new(x_bins, y_bins, x_range, y_range)?;
        bins.extend(points.iter().copied());
        Some(bins)
    }

    /// Number of x bins.
    pub fn x_bins(&self) -> usize {
        self.x_bins
    }

    /// Number of y bins.
    pub fn y_bins(&self) -> usize {
        self.y_bins
    }

    /// The x range covered by the bins.
    pub fn x_range(&self) -> Interval {
        self.x_range
    }

    /// The y range covered by the bins.
    pub fn y_range(&self) -> Interval {
        self.y_range
    }

    /// Counts in row-major order (row 0 = lowest y bin).
    pub fn counts(&self) -> &[usize] {
        &self.counts
    }

    /// Number of points rejected as out of range or non-finite.
    pub fn outlier_count(&self) -> usize {
        self.outliers
    }

    /// Total number of points stored inside the grid.
    pub fn total_count(&self) -> usize {
        self.counts.iter().sum()
    }

    /// Count at `(x_index, y_index)`, or `None` when out of bounds.
    pub fn count_at(&self, x_index: usize, y_index: usize) -> Option<usize> {
        if x_index >= self.x_bins || y_index >= self.y_bins {
            return None;
        }
        self.counts.get(y_index * self.x_bins + x_index).copied()
    }

    /// Adds one point, returning whether it fell inside the grid. Outliers are
    /// counted but not stored.
    pub fn add(&mut self, x: f64, y: f64) -> bool {
        if !x.is_finite() || !y.is_finite() {
            self.outliers += 1;
            return false;
        }
        let Some(x_index) = self.index_for(x, self.x_range, self.x_bins) else {
            self.outliers += 1;
            return false;
        };
        let Some(y_index) = self.index_for(y, self.y_range, self.y_bins) else {
            self.outliers += 1;
            return false;
        };
        self.counts[y_index * self.x_bins + x_index] += 1;
        true
    }

    /// Adds all points in `points`.
    pub fn extend<I: IntoIterator<Item = (f64, f64)>>(&mut self, points: I) -> usize {
        let mut accepted = 0;
        for (x, y) in points {
            if self.add(x, y) {
                accepted += 1;
            }
        }
        accepted
    }

    /// Clears every count and the outlier tally.
    pub fn reset(&mut self) {
        self.counts.fill(0);
        self.outliers = 0;
    }

    /// Normalised frequencies (sum is `1.0`, or all zero when empty).
    pub fn normalized_counts(&self) -> Vec<f64> {
        let total = self.total_count();
        let scale = if total > 0 { 1.0 / total as f64 } else { 0.0 };
        self.counts.iter().map(|count| *count as f64 * scale).collect()
    }

    /// Probability density per unit area: integrating over the bin area yields
    /// `1.0` when there is at least one stored point.
    pub fn density(&self) -> Vec<f64> {
        let cell_area = (self.x_range.width() / self.x_bins as f64)
            * (self.y_range.width() / self.y_bins as f64);
        let normalized = self.normalized_counts();
        if !cell_area.is_finite() || cell_area <= 0.0 {
            return normalized;
        }
        normalized.into_iter().map(|value| value / cell_area).collect()
    }

    /// Converts to a [`MatrixRaster`] over the bin ranges. When `normalize` is
    /// true the density values are stored; otherwise raw counts.
    pub fn to_matrix_raster(&self, normalize: bool) -> Option<MatrixRaster> {
        let values: Vec<f64> = if normalize {
            self.density()
        } else {
            self.counts.iter().map(|count| *count as f64).collect()
        };
        MatrixRaster::new(self.y_bins, self.x_bins, values, self.x_range, self.y_range)
    }

    fn index_for(&self, value: f64, range: Interval, bins: usize) -> Option<usize> {
        if !range.is_valid() || bins == 0 || value < range.min || value > range.max {
            return None;
        }
        let width = range.width();
        let fraction = if width > 0.0 { (value - range.min) / width } else { 0.0 };
        let index = (fraction * bins as f64).floor() as isize;
        Some(index.clamp(0, bins as isize - 1) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::super::raster::RasterData;
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-9
    }

    #[test]
    fn bins_assign_points_and_drop_outliers() {
        let mut bins = Bin2D::new(2, 2, Interval::new(0.0, 10.0), Interval::new(0.0, 10.0))
            .expect("valid bins");
        assert!(bins.add(1.0, 1.0));
        assert!(bins.add(9.0, 1.0));
        assert!(bins.add(5.0, 9.0));
        assert!(bins.add(10.0, 10.0));
        assert!(!bins.add(-0.1, 5.0));
        assert!(!bins.add(5.0, 10.1));
        assert!(!bins.add(f64::NAN, 5.0));
        assert_eq!(bins.outlier_count(), 3);
        assert_eq!(bins.total_count(), 4);
        assert_eq!(bins.count_at(0, 0), Some(1));
        assert_eq!(bins.count_at(1, 0), Some(1));
        assert_eq!(bins.count_at(0, 1), Some(0));
        assert_eq!(bins.count_at(1, 1), Some(2));
        assert_eq!(bins.count_at(2, 0), None);
        assert_eq!(bins.count_at(0, 2), None);

        assert!(Bin2D::new(0, 1, Interval::new(0.0, 1.0), Interval::new(0.0, 1.0)).is_none());
        assert!(Bin2D::new(1, 1, Interval::empty(), Interval::new(0.0, 1.0)).is_none());
    }

    #[test]
    fn normalization_and_density_sum_to_one() {
        let points = [(1.0, 1.0), (2.0, 2.0), (3.0, 3.0), (8.0, 8.0)];
        let bins =
            Bin2D::from_points(2, 2, Interval::new(0.0, 10.0), Interval::new(0.0, 10.0), &points)
                .expect("bins");
        let normalized = bins.normalized_counts();
        assert!(approx(normalized.iter().sum::<f64>(), 1.0));
        let density = bins.density();
        let cell_area = 5.0 * 5.0;
        let integral: f64 = density.iter().sum::<f64>() * cell_area;
        assert!(approx(integral, 1.0), "integral {integral}");
        let raster = bins.to_matrix_raster(false).expect("raster");
        assert_eq!(raster.width(), 2);
        assert_eq!(raster.height(), 2);
        assert_eq!(raster.value(0, 0), Some(3.0));
        let normalized_raster = bins.to_matrix_raster(true).expect("raster");
        assert!((normalized_raster.value(0, 0).unwrap_or(0.0) - 0.75 / cell_area).abs() < 1e-9);
        let mut empty = bins.clone();
        empty.reset();
        assert_eq!(empty.total_count(), 0);
        assert_eq!(empty.normalized_counts(), vec![0.0; 4]);
    }

    #[test]
    fn degenerate_points_do_not_panic() {
        let bins = Bin2D::from_points(2, 2, Interval::new(0.0, 1.0), Interval::new(0.0, 1.0), &[])
            .expect("bins");
        assert_eq!(bins.total_count(), 0);
        assert_eq!(bins.outlier_count(), 0);
        let far = Bin2D::from_points(
            2,
            2,
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
            &[(100.0, 100.0), (-1.0, 0.5)],
        )
        .expect("bins");
        assert_eq!(far.total_count(), 0);
        assert_eq!(far.outlier_count(), 2);
        let degenerate = Bin2D::from_points(
            1,
            1,
            Interval::new(2.0, 2.0),
            Interval::new(3.0, 3.0),
            &[(2.0, 3.0)],
        )
        .expect("bins");
        assert_eq!(degenerate.total_count(), 1);
    }
}
