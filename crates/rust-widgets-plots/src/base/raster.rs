// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Raster data abstraction for matrix and explicit-grid rasters.

use super::interval::Interval;

/// A two-dimensional scalar grid with data-space bounds.
pub trait RasterData {
    /// Number of columns.
    fn width(&self) -> usize;
    /// Number of rows.
    fn height(&self) -> usize;
    /// Horizontal data interval.
    fn x_interval(&self) -> Interval;
    /// Vertical data interval.
    fn y_interval(&self) -> Interval;
    /// Value at column `x`, row `y`, or `None` when out of bounds.
    fn value(&self, x: usize, y: usize) -> Option<f64>;
    /// Nearest-neighbour sample in data space, or `None` when no sample is available.
    fn sample(&self, x: f64, y: f64) -> Option<f64> {
        if self.width() == 0
            || self.height() == 0
            || !x.is_finite()
            || !y.is_finite()
            || !self.x_interval().is_valid()
            || !self.y_interval().is_valid()
        {
            return None;
        }
        let xi = data_to_index(x, self.x_interval(), self.width())?;
        let yi = data_to_index(y, self.y_interval(), self.height())?;
        self.value(xi, yi).filter(|value| value.is_finite())
    }
}

fn data_to_index(value: f64, interval: Interval, count: usize) -> Option<usize> {
    if count == 0 || !interval.is_valid() {
        return None;
    }
    let span = interval.max - interval.min;
    let fraction = if span > 0.0 { ((value - interval.min) / span).clamp(0.0, 1.0) } else { 0.0 };
    let index = (fraction * (count.saturating_sub(1)) as f64).round() as usize;
    Some(index.min(count - 1))
}

/// A raster backed by a dense row-major matrix over uniform bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixRaster {
    values: Vec<f64>,
    rows: usize,
    columns: usize,
    x_interval: Interval,
    y_interval: Interval,
}

impl MatrixRaster {
    /// Creates a matrix raster. `values` must hold `rows * columns` entries; the row index
    /// runs from the minimum y to the maximum y (row 0 is the bottom row).
    pub fn new(
        rows: usize,
        columns: usize,
        values: Vec<f64>,
        x_interval: Interval,
        y_interval: Interval,
    ) -> Option<Self> {
        if rows == 0 || columns == 0 || values.len() != rows * columns {
            return None;
        }
        Some(Self { values, rows, columns, x_interval, y_interval })
    }
}

impl RasterData for MatrixRaster {
    fn width(&self) -> usize {
        self.columns
    }

    fn height(&self) -> usize {
        self.rows
    }

    fn x_interval(&self) -> Interval {
        self.x_interval
    }

    fn y_interval(&self) -> Interval {
        self.y_interval
    }

    fn value(&self, x: usize, y: usize) -> Option<f64> {
        if x >= self.columns || y >= self.rows {
            return None;
        }
        self.values.get(y * self.columns + x).copied()
    }
}

/// A raster with explicit x/y sample positions (mesh coordinates) and values.
#[derive(Debug, Clone, PartialEq)]
pub struct GridRaster {
    x: Vec<f64>,
    y: Vec<f64>,
    values: Vec<f64>,
}

impl GridRaster {
    /// Creates a grid raster. `values` holds `x.len() * y.len()` entries in row-major order.
    pub fn new(x: Vec<f64>, y: Vec<f64>, values: Vec<f64>) -> Option<Self> {
        if x.is_empty() || y.is_empty() || values.len() != x.len() * y.len() {
            return None;
        }
        Some(Self { x, y, values })
    }

    /// The x coordinates.
    pub fn x_coords(&self) -> &[f64] {
        &self.x
    }

    /// The y coordinates.
    pub fn y_coords(&self) -> &[f64] {
        &self.y
    }
}

impl RasterData for GridRaster {
    fn width(&self) -> usize {
        self.x.len()
    }

    fn height(&self) -> usize {
        self.y.len()
    }

    fn x_interval(&self) -> Interval {
        extent(&self.x)
    }

    fn y_interval(&self) -> Interval {
        extent(&self.y)
    }

    fn value(&self, x: usize, y: usize) -> Option<f64> {
        if x >= self.x.len() || y >= self.y.len() {
            return None;
        }
        self.values.get(y * self.x.len() + x).copied()
    }

    fn sample(&self, x: f64, y: f64) -> Option<f64> {
        if self.x.is_empty() || self.y.is_empty() || !x.is_finite() || !y.is_finite() {
            return None;
        }
        if self.x.len() == 1 || self.y.len() == 1 {
            let xi = nearest_coord(&self.x, x)?;
            let yi = nearest_coord(&self.y, y)?;
            return self.value(xi, yi).filter(|v| v.is_finite());
        }
        let xi = bracket(&self.x, x)?;
        let yi = bracket(&self.y, y)?;
        let (x0, x1) = (self.x[xi], self.x[xi + 1]);
        let (y0, y1) = (self.y[yi], self.y[yi + 1]);
        let tx = if x1 != x0 { ((x - x0) / (x1 - x0)).clamp(0.0, 1.0) } else { 0.0 };
        let ty = if y1 != y0 { ((y - y0) / (y1 - y0)).clamp(0.0, 1.0) } else { 0.0 };
        let v00 = self.value(xi, yi)?;
        let v10 = self.value(xi + 1, yi)?;
        let v01 = self.value(xi, yi + 1)?;
        let v11 = self.value(xi + 1, yi + 1)?;
        let top = v00 * (1.0 - tx) + v10 * tx;
        let bottom = v01 * (1.0 - tx) + v11 * tx;
        Some(top * (1.0 - ty) + bottom * ty)
    }
}

fn extent(values: &[f64]) -> Interval {
    let mut interval = Interval::empty();
    for value in values {
        interval.extend_point(*value);
    }
    interval
}

fn nearest_coord(coords: &[f64], value: f64) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (index, coord) in coords.iter().enumerate() {
        let distance = (*coord - value).abs();
        if best.is_none_or(|(_, d)| distance < d) {
            best = Some((index, distance));
        }
    }
    best.map(|(index, _)| index)
}

fn bracket(coords: &[f64], value: f64) -> Option<usize> {
    if coords.len() < 2 {
        return None;
    }
    if value <= coords[0] {
        return Some(0);
    }
    for index in 0..coords.len() - 1 {
        if value >= coords[index] && value <= coords[index + 1] {
            return Some(index);
        }
    }
    Some(coords.len() - 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix() -> MatrixRaster {
        MatrixRaster::new(
            2,
            3,
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            Interval::new(0.0, 2.0),
            Interval::new(0.0, 1.0),
        )
        .unwrap()
    }

    #[test]
    fn matrix_access_and_out_of_bounds() {
        let raster = matrix();
        assert_eq!(raster.width(), 3);
        assert_eq!(raster.height(), 2);
        assert_eq!(raster.value(0, 0), Some(1.0));
        assert_eq!(raster.value(2, 1), Some(6.0));
        assert_eq!(raster.value(3, 0), None);
        assert_eq!(raster.value(0, 2), None);
        assert_eq!(raster.sample(0.0, 0.0), Some(1.0));
        assert_eq!(raster.sample(f64::NAN, 0.0), None);
        assert!(MatrixRaster::new(0, 3, vec![], Interval::new(0.0, 1.0), Interval::new(0.0, 1.0))
            .is_none());
        assert!(MatrixRaster::new(
            2,
            2,
            vec![1.0],
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0)
        )
        .is_none());
    }

    #[test]
    fn grid_raster_interpolates() {
        let grid =
            GridRaster::new(vec![0.0, 1.0], vec![0.0, 1.0], vec![0.0, 10.0, 20.0, 30.0]).unwrap();
        assert_eq!(grid.value(1, 1), Some(30.0));
        assert_eq!(grid.value(2, 0), None);
        assert!((grid.sample(0.5, 0.5).unwrap() - 15.0).abs() < 1e-9);
        assert_eq!(grid.sample(f64::INFINITY, 0.0), None);
        assert!(GridRaster::new(vec![], vec![1.0], vec![1.0]).is_none());
    }
}
