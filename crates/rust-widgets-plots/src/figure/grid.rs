// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Figure grid layout and shared figure error type.

use rust_widgets::core::Rect;

/// Errors reported by figure containers and layouts.
#[derive(Debug, Clone, PartialEq)]
pub enum FigureError {
    /// A grid was requested with zero rows or zero columns.
    ZeroDimensions {
        /// Requested row count.
        rows: usize,
        /// Requested column count.
        columns: usize,
    },
    /// A ratio list had the wrong length or contained a non-positive / non-finite entry.
    InvalidRatios {
        /// Which axis the ratios belonged to.
        axis: &'static str,
        /// Required number of ratios.
        expected: usize,
        /// Supplied number of ratios.
        actual: usize,
    },
    /// A cell coordinate was outside the grid.
    CellOutOfBounds {
        /// Requested row.
        row: usize,
        /// Requested column.
        column: usize,
        /// Grid row count.
        rows: usize,
        /// Grid column count.
        columns: usize,
    },
    /// No empty cell remained for another subfigure.
    GridFull {
        /// Number of cells available.
        capacity: usize,
    },
    /// A normalized fraction rectangle was outside `0..=1` or had zero size.
    InvalidFraction {
        /// Requested x fraction.
        x: f64,
        /// Requested y fraction.
        y: f64,
        /// Requested width fraction.
        width: f64,
        /// Requested height fraction.
        height: f64,
    },
}

impl core::fmt::Display for FigureError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroDimensions { rows, columns } => {
                write!(f, "figure grid requires positive rows and columns, got {rows}x{columns}")
            }
            Self::InvalidRatios { axis, expected, actual } => {
                write!(
                    f,
                    "figure grid {axis} ratios must contain {expected} positive finite values, got {actual}"
                )
            }
            Self::CellOutOfBounds { row, column, rows, columns } => {
                write!(f, "cell ({row}, {column}) is outside the {rows}x{columns} figure grid")
            }
            Self::GridFull { capacity } => {
                write!(f, "figure grid is full ({capacity} cells)")
            }
            Self::InvalidFraction { x, y, width, height } => {
                write!(
                    f,
                    "fraction rectangle ({x}, {y}, {width}, {height}) must be finite, positive and inside 0..=1"
                )
            }
        }
    }
}

impl std::error::Error for FigureError {}

/// A rows-by-columns grid with per-row and per-column proportion weights.
///
/// Both dimensions must be positive; zero rows or columns are rejected by
/// [`FigureGrid::new`]. Ratios are stored as supplied and only their relative sizes matter when
/// allocating rectangles, so `[1.0, 2.0]` and `[10.0, 20.0]` allocate identically.
#[derive(Debug, Clone, PartialEq)]
pub struct FigureGrid {
    rows: usize,
    columns: usize,
    row_ratios: Vec<f64>,
    column_ratios: Vec<f64>,
}

impl FigureGrid {
    /// Creates an evenly divided grid. Zero rows or columns are rejected.
    pub fn new(rows: usize, columns: usize) -> Result<Self, FigureError> {
        if rows == 0 || columns == 0 {
            return Err(FigureError::ZeroDimensions { rows, columns });
        }
        Ok(Self { rows, columns, row_ratios: vec![1.0; rows], column_ratios: vec![1.0; columns] })
    }

    /// Creates a grid with explicit row and column ratios.
    pub fn with_ratios(
        rows: usize,
        columns: usize,
        row_ratios: Vec<f64>,
        column_ratios: Vec<f64>,
    ) -> Result<Self, FigureError> {
        let mut grid = Self::new(rows, columns)?;
        grid.set_row_ratios(row_ratios)?;
        grid.set_column_ratios(column_ratios)?;
        Ok(grid)
    }

    /// Number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Number of columns.
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Total number of cells.
    pub fn cell_count(&self) -> usize {
        self.rows * self.columns
    }

    /// Row proportion weights.
    pub fn row_ratios(&self) -> &[f64] {
        &self.row_ratios
    }

    /// Column proportion weights.
    pub fn column_ratios(&self) -> &[f64] {
        &self.column_ratios
    }

    /// Replaces the row weights. The list must match [`Self::rows`] and every entry must be
    /// positive and finite.
    pub fn set_row_ratios(&mut self, ratios: Vec<f64>) -> Result<(), FigureError> {
        validate_ratios("row", &ratios, self.rows)?;
        self.row_ratios = ratios;
        Ok(())
    }

    /// Replaces the column weights. The list must match [`Self::columns`] and every entry must be
    /// positive and finite.
    pub fn set_column_ratios(&mut self, ratios: Vec<f64>) -> Result<(), FigureError> {
        validate_ratios("column", &ratios, self.columns)?;
        self.column_ratios = ratios;
        Ok(())
    }

    /// Allocates every cell rectangle inside `area`, row-major.
    pub fn allocate(&self, area: Rect) -> Vec<Vec<Rect>> {
        let row_spans = proportional_spans(area.y, area.height, &self.row_ratios);
        let column_spans = proportional_spans(area.x, area.width, &self.column_ratios);
        let mut cells = Vec::with_capacity(self.rows);
        for &(y, height) in &row_spans {
            let mut row = Vec::with_capacity(self.columns);
            for &(x, width) in &column_spans {
                row.push(Rect::new(x, y, width, height));
            }
            cells.push(row);
        }
        cells
    }

    /// Allocates one cell rectangle, or `None` when the coordinate is outside the grid.
    pub fn cell_rect(&self, area: Rect, row: usize, column: usize) -> Option<Rect> {
        if row >= self.rows || column >= self.columns {
            return None;
        }
        let row_spans = proportional_spans(area.y, area.height, &self.row_ratios);
        let column_spans = proportional_spans(area.x, area.width, &self.column_ratios);
        let (y, height) = row_spans[row];
        let (x, width) = column_spans[column];
        Some(Rect::new(x, y, width, height))
    }
}

fn validate_ratios(axis: &'static str, ratios: &[f64], expected: usize) -> Result<(), FigureError> {
    if ratios.len() != expected || ratios.iter().any(|ratio| !ratio.is_finite() || *ratio <= 0.0) {
        return Err(FigureError::InvalidRatios { axis, expected, actual: ratios.len() });
    }
    Ok(())
}

/// Splits `start .. start + extent` into spans proportional to `ratios`.
///
/// The final span ends exactly at `start + extent`, so rounding never leaves a one-pixel gap or
/// causes an overlap. A zero extent allocates zero-sized spans.
fn proportional_spans(start: i32, extent: u32, ratios: &[f64]) -> Vec<(i32, u32)> {
    let total: f64 = ratios.iter().filter(|ratio| ratio.is_finite() && **ratio > 0.0).sum();
    if total <= 0.0 || ratios.is_empty() {
        return vec![(start, extent); ratios.len().max(1)];
    }
    let mut spans = Vec::with_capacity(ratios.len());
    let mut accumulated = 0.0;
    let mut previous_edge = start;
    for (index, ratio) in ratios.iter().enumerate() {
        accumulated += *ratio;
        let edge = if index + 1 == ratios.len() {
            start.saturating_add(extent as i32)
        } else {
            let offset = ((accumulated / total) * extent as f64).round() as i32;
            start.saturating_add(offset)
        };
        let edge = edge.max(previous_edge);
        spans.push((previous_edge, (edge - previous_edge) as u32));
        previous_edge = edge;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_rows_or_columns_are_rejected() {
        assert_eq!(FigureGrid::new(0, 2), Err(FigureError::ZeroDimensions { rows: 0, columns: 2 }));
        assert_eq!(FigureGrid::new(2, 0), Err(FigureError::ZeroDimensions { rows: 2, columns: 0 }));
        assert!(FigureGrid::new(1, 1).is_ok());
    }

    #[test]
    fn equal_grid_covers_the_area_exactly() {
        let grid = FigureGrid::new(2, 2).expect("valid grid");
        let area = Rect::new(10, 20, 200, 100);
        let cells = grid.allocate(area);
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].len(), 2);
        assert_eq!(cells[0][0], Rect::new(10, 20, 100, 50));
        assert_eq!(cells[1][1], Rect::new(110, 70, 100, 50));
        // Right and bottom edges meet the area exactly.
        assert_eq!(cells[1][1].x + cells[1][1].width as i32, area.x + area.width as i32);
        assert_eq!(cells[1][1].y + cells[1][1].height as i32, area.y + area.height as i32);
    }

    #[test]
    fn ratio_weights_allocate_proportionally() {
        let grid = FigureGrid::with_ratios(1, 2, vec![1.0], vec![1.0, 3.0]).expect("valid grid");
        let cells = grid.allocate(Rect::new(0, 0, 400, 100));
        assert_eq!(cells[0][0].width, 100);
        assert_eq!(cells[0][1].width, 300);
        assert_eq!(cells[0][0].x, 0);
        assert_eq!(cells[0][1].x, 100);

        let rows = FigureGrid::with_ratios(2, 1, vec![2.0, 1.0], vec![1.0]).expect("valid grid");
        let cells = rows.allocate(Rect::new(0, 0, 100, 300));
        assert_eq!(cells[0][0].height, 200);
        assert_eq!(cells[1][0].height, 100);
    }

    #[test]
    fn invalid_ratio_lists_are_rejected_without_mutating_the_grid() {
        let mut grid = FigureGrid::new(2, 2).expect("valid grid");
        assert!(grid.set_row_ratios(vec![1.0]).is_err());
        assert!(grid.set_column_ratios(vec![1.0, 0.0]).is_err());
        assert!(grid.set_column_ratios(vec![1.0, f64::NAN]).is_err());
        assert_eq!(grid.row_ratios(), &[1.0, 1.0]);
        assert_eq!(grid.column_ratios(), &[1.0, 1.0]);
    }

    #[test]
    fn out_of_bounds_cells_return_none() {
        let grid = FigureGrid::new(2, 3).expect("valid grid");
        let area = Rect::new(0, 0, 300, 200);
        assert!(grid.cell_rect(area, 0, 0).is_some());
        assert!(grid.cell_rect(area, 1, 2).is_some());
        assert!(grid.cell_rect(area, 2, 0).is_none());
        assert!(grid.cell_rect(area, 0, 3).is_none());
        assert_eq!(grid.cell_count(), 6);
    }

    #[test]
    fn empty_area_allocates_zero_sized_cells_without_panicking() {
        let grid = FigureGrid::new(2, 2).expect("valid grid");
        let cells = grid.allocate(Rect::new(5, 5, 0, 0));
        for row in cells {
            for cell in row {
                assert_eq!(cell.width, 0);
                assert_eq!(cell.height, 0);
            }
        }
    }
}
