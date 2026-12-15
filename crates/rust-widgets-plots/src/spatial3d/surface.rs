// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Grid surface data and its triangle mesh conversion.
//!
//! # Ordering convention
//!
//! A surface is a matrix of samples `z[row][column]`. Row `r` has the fixed
//! `y` coordinate `y_coords()[r]` and column `c` has the fixed `x` coordinate
//! `x_coords()[c]`. Vertices are emitted in row-major order, so column varies
//! fastest: `vertex_index = row * columns + column`. Each grid cell emits the
//! two triangles `[v00, v10, v11]` and `[v00, v11, v01]` with counter-clockwise
//! winding when viewed from +z.
//!
//! The mesh is built with [`Mesh3D::new`] so malformed index lists are caught
//! by the same validation the parent renderer uses.

use super::geom::{Mesh3D, Mesh3DError, Vec3, Vertex3D};
use super::theme::ColorMap3DAdapter;
use crate::base::Interval;
use core::fmt;

/// Why a [`Surface3D`] grid could not be built.
#[derive(Debug, Clone, PartialEq)]
pub enum Surface3DError {
    /// Fewer than two x coordinates were supplied.
    TooFewColumns {
        /// Number of columns supplied.
        columns: usize,
        /// Minimum required columns.
        minimum: usize,
    },
    /// Fewer than two y coordinates were supplied.
    TooFewRows {
        /// Number of rows supplied.
        rows: usize,
        /// Minimum required rows.
        minimum: usize,
    },
    /// The outer z list length did not match the y coordinate count.
    RowCountMismatch {
        /// Expected number of rows.
        expected: usize,
        /// Number of rows found.
        found: usize,
    },
    /// One z row did not match the x coordinate count.
    RowWidthMismatch {
        /// Row index of the offending row.
        row: usize,
        /// Expected number of columns.
        expected: usize,
        /// Number of columns found.
        found: usize,
    },
    /// A flat value list did not match `rows * columns`.
    ValueCountMismatch {
        /// Expected number of values.
        expected: usize,
        /// Number of values found.
        found: usize,
    },
    /// An x or y coordinate was NaN or infinite.
    NonFiniteCoordinate {
        /// Which coordinate list.
        axis: &'static str,
        /// Index in that list.
        index: usize,
    },
    /// A coordinate cannot be represented as a finite `f32` mesh position.
    CoordinateOutOfRange {
        /// Which coordinate list.
        axis: &'static str,
        /// Index in that list.
        index: usize,
    },
    /// A z sample was NaN or infinite.
    NonFiniteValue {
        /// Row index.
        row: usize,
        /// Column index.
        column: usize,
    },
    /// The generated mesh failed [`Mesh3D::new`] validation.
    Mesh(Mesh3DError),
}

impl fmt::Display for Surface3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewColumns { columns, minimum } => {
                write!(f, "a surface needs at least {minimum} columns, got {columns}")
            }
            Self::TooFewRows { rows, minimum } => {
                write!(f, "a surface needs at least {minimum} rows, got {rows}")
            }
            Self::RowCountMismatch { expected, found } => {
                write!(f, "expected {expected} z rows, found {found}")
            }
            Self::RowWidthMismatch { row, expected, found } => {
                write!(f, "row {row} expected {expected} columns, found {found}")
            }
            Self::ValueCountMismatch { expected, found } => {
                write!(f, "expected {expected} z values, found {found}")
            }
            Self::NonFiniteCoordinate { axis, index } => {
                write!(f, "{axis} coordinate at index {index} is not finite")
            }
            Self::CoordinateOutOfRange { axis, index } => {
                write!(f, "{axis} coordinate at index {index} exceeds the f32 range")
            }
            Self::NonFiniteValue { row, column } => {
                write!(f, "z value at row {row}, column {column} is not finite")
            }
            Self::Mesh(error) => write!(f, "surface mesh is invalid: {error}"),
        }
    }
}

impl core::error::Error for Surface3DError {}

fn validate_axis(values: &[f64], axis: &'static str) -> Result<(), Surface3DError> {
    for (index, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            return Err(Surface3DError::NonFiniteCoordinate { axis, index });
        }
        if !(value as f32).is_finite() {
            return Err(Surface3DError::CoordinateOutOfRange { axis, index });
        }
    }
    Ok(())
}

/// A regular x/y grid carrying scalar z heights and a colour map.
#[derive(Debug, Clone, PartialEq)]
pub struct Surface3D {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
    color_map: ColorMap3DAdapter,
}

impl Surface3D {
    /// Builds a surface from x coordinates, y coordinates and row-major z rows.
    ///
    /// `z_rows[row][column]` is the height at `(x[column], y[row])`. At least
    /// two coordinates are required on each axis so the grid contains a cell.
    pub fn new(x: Vec<f64>, y: Vec<f64>, z_rows: Vec<Vec<f64>>) -> Result<Self, Surface3DError> {
        if x.len() < 2 {
            return Err(Surface3DError::TooFewColumns { columns: x.len(), minimum: 2 });
        }
        if y.len() < 2 {
            return Err(Surface3DError::TooFewRows { rows: y.len(), minimum: 2 });
        }
        validate_axis(&x, "x")?;
        validate_axis(&y, "y")?;
        if z_rows.len() != y.len() {
            return Err(Surface3DError::RowCountMismatch {
                expected: y.len(),
                found: z_rows.len(),
            });
        }
        let columns = x.len();
        let mut z = Vec::with_capacity(columns * y.len());
        for (row, values) in z_rows.into_iter().enumerate() {
            if values.len() != columns {
                return Err(Surface3DError::RowWidthMismatch {
                    row,
                    expected: columns,
                    found: values.len(),
                });
            }
            for (column, value) in values.into_iter().enumerate() {
                if !value.is_finite() {
                    return Err(Surface3DError::NonFiniteValue { row, column });
                }
                if !(value as f32).is_finite() {
                    return Err(Surface3DError::CoordinateOutOfRange {
                        axis: "z",
                        index: row * columns + column,
                    });
                }
                z.push(value);
            }
        }
        Ok(Self { x, y, z, color_map: ColorMap3DAdapter::default() })
    }

    /// Builds a surface from a flat row-major value list.
    pub fn from_flat(x: Vec<f64>, y: Vec<f64>, z: Vec<f64>) -> Result<Self, Surface3DError> {
        if x.len() < 2 {
            return Err(Surface3DError::TooFewColumns { columns: x.len(), minimum: 2 });
        }
        if y.len() < 2 {
            return Err(Surface3DError::TooFewRows { rows: y.len(), minimum: 2 });
        }
        let expected = x
            .len()
            .checked_mul(y.len())
            .ok_or(Surface3DError::ValueCountMismatch { expected: usize::MAX, found: z.len() })?;
        if z.len() != expected {
            return Err(Surface3DError::ValueCountMismatch { expected, found: z.len() });
        }
        let rows: Vec<Vec<f64>> = z.chunks(x.len()).map(|row| row.to_vec()).collect();
        Self::new(x, y, rows)
    }

    /// Replaces the colour map used when converting heights to vertex colours.
    pub fn with_color_map(mut self, color_map: ColorMap3DAdapter) -> Self {
        self.color_map = color_map;
        self
    }

    /// The configured colour map.
    pub fn color_map(&self) -> &ColorMap3DAdapter {
        &self.color_map
    }

    /// X coordinates, one per column.
    pub fn x_coords(&self) -> &[f64] {
        &self.x
    }

    /// Y coordinates, one per row.
    pub fn y_coords(&self) -> &[f64] {
        &self.y
    }

    /// Flat row-major z values.
    pub fn z_values(&self) -> &[f64] {
        &self.z
    }

    /// Number of rows and columns as `(rows, columns)`.
    pub fn dimensions(&self) -> (usize, usize) {
        (self.y.len(), self.x.len())
    }

    /// Height at `(row, column)`, or `None` outside the grid.
    pub fn z_at(&self, row: usize, column: usize) -> Option<f64> {
        let (_, columns) = self.dimensions();
        if row >= self.y.len() || column >= columns {
            return None;
        }
        self.z.get(row * columns + column).copied()
    }

    /// Minimum and maximum z values.
    pub fn z_bounds(&self) -> Option<Interval> {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for &value in &self.z {
            min = min.min(value);
            max = max.max(value);
        }
        if min.is_finite() && max.is_finite() {
            Some(Interval::new(min, max))
        } else {
            None
        }
    }

    /// Colour for a height value normalised against this surface's z bounds.
    pub fn color_for_value(&self, value: f64) -> rust_widgets::core::Color {
        match self.z_bounds() {
            Some(bounds) => self.color_map.sample_in(value, bounds),
            None => self.color_map.sample(0.5),
        }
    }

    /// Converts the grid to the indexed triangle mesh shared by the render layer.
    ///
    /// The vertex order is row-major (`row * columns + column`). Each cell
    /// produces two triangles with counter-clockwise winding viewed from +z.
    pub fn to_mesh(&self) -> Result<Mesh3D, Surface3DError> {
        let (rows, columns) = self.dimensions();
        let bounds = self.z_bounds();
        let span = bounds.map(|b| b.width()).unwrap_or(0.0);
        let min = bounds.map(|b| b.min).unwrap_or(0.0);

        let mut vertices = Vec::with_capacity(rows * columns);
        for row in 0..rows {
            for column in 0..columns {
                let z = self.z[row * columns + column];
                let t = if span > 0.0 { (z - min) / span } else { 0.5 };
                let color = self.color_map.sample(t);
                vertices.push(Vertex3D::new(
                    Vec3::new(self.x[column] as f32, self.y[row] as f32, z as f32),
                    color,
                ));
            }
        }

        let mut indices = Vec::with_capacity((rows - 1) * (columns - 1) * 6);
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let top_left = (row * columns + column) as u32;
                let top_right = top_left + 1;
                let bottom_left = ((row + 1) * columns + column) as u32;
                let bottom_right = bottom_left + 1;
                indices.extend_from_slice(&[
                    top_left,
                    top_right,
                    bottom_right,
                    top_left,
                    bottom_right,
                    bottom_left,
                ]);
            }
        }
        Mesh3D::new(vertices, indices).map_err(Surface3DError::Mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::ColorMapPreset;

    fn grid_2x2() -> Surface3D {
        Surface3D::new(vec![0.0, 1.0], vec![10.0, 20.0], vec![vec![1.0, 2.0], vec![3.0, 4.0]])
            .unwrap()
    }

    #[test]
    fn mesh_vertices_follow_row_major_column_fastest_order() {
        let surface = grid_2x2();
        assert_eq!(surface.dimensions(), (2, 2));
        assert_eq!(surface.z_at(0, 0), Some(1.0));
        assert_eq!(surface.z_at(1, 1), Some(4.0));
        assert_eq!(surface.z_at(2, 0), None);
        assert_eq!(surface.z_at(0, 2), None);

        let mesh = surface.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 4);
        assert_eq!(mesh.triangle_count(), 2);
        let positions: Vec<(f32, f32, f32)> =
            mesh.vertices().iter().map(|v| (v.position.x, v.position.y, v.position.z)).collect();
        // row 0, col 0; row 0, col 1; row 1, col 0; row 1, col 1
        assert_eq!(
            positions,
            vec![(0.0, 10.0, 1.0), (1.0, 10.0, 2.0), (0.0, 20.0, 3.0), (1.0, 20.0, 4.0)]
        );
        assert_eq!(mesh.indices(), &[0, 1, 3, 0, 3, 2]);
    }

    #[test]
    fn larger_grid_vertex_and_triangle_counts_match_density() {
        let x = vec![0.0, 1.0, 2.0, 3.0];
        let y = vec![0.0, 1.0, 2.0];
        let z: Vec<Vec<f64>> =
            y.iter().map(|row| x.iter().map(|col| row + col).collect()).collect();
        let surface = Surface3D::new(x, y, z).unwrap();
        let mesh = surface.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 12);
        assert_eq!(mesh.triangle_count(), 2 * (4 - 1) * (3 - 1));
        assert_eq!(mesh.indices().len(), 12 * 3);
        assert_eq!(surface.z_bounds().unwrap(), Interval::new(0.0, 5.0));
        // row 1, col 2 -> 1 + 2 = 3
        let vertex = mesh.vertices()[4 + 2];
        assert_eq!(vertex.position, Vec3::new(2.0, 1.0, 3.0));
    }

    #[test]
    fn vertex_colours_follow_the_colour_map_and_z_bounds() {
        let surface = grid_2x2().with_color_map(ColorMap3DAdapter::preset(ColorMapPreset::Turbo));
        let mesh = surface.to_mesh().unwrap();
        let low = ColorMapPreset::Turbo.start_color();
        let high = ColorMapPreset::Turbo.end_color();
        assert_eq!(mesh.vertices()[0].color, low);
        assert_eq!(mesh.vertices()[3].color, high);
        assert_ne!(mesh.vertices()[1].color, mesh.vertices()[2].color);

        let flat =
            Surface3D::new(vec![0.0, 1.0], vec![0.0, 1.0], vec![vec![5.0, 5.0], vec![5.0, 5.0]])
                .unwrap();
        let flat_mesh = flat.to_mesh().unwrap();
        assert_eq!(flat_mesh.vertices()[0].color, flat.color_map().sample(0.5));
        assert_eq!(flat.color_for_value(5.0), flat.color_map().sample(0.5));
    }

    #[test]
    fn invalid_grids_are_rejected_honestly() {
        assert_eq!(
            Surface3D::new(vec![0.0], vec![0.0, 1.0], vec![vec![0.0], vec![1.0]]),
            Err(Surface3DError::TooFewColumns { columns: 1, minimum: 2 })
        );
        assert_eq!(
            Surface3D::new(vec![0.0, 1.0], vec![0.0], vec![vec![0.0, 1.0]]),
            Err(Surface3DError::TooFewRows { rows: 1, minimum: 2 })
        );
        assert_eq!(
            Surface3D::new(vec![0.0, 1.0], vec![0.0, 1.0], vec![vec![0.0, 1.0]]),
            Err(Surface3DError::RowCountMismatch { expected: 2, found: 1 })
        );
        assert_eq!(
            Surface3D::new(vec![0.0, 1.0], vec![0.0, 1.0], vec![vec![0.0, 1.0], vec![0.0]]),
            Err(Surface3DError::RowWidthMismatch { row: 1, expected: 2, found: 1 })
        );
        assert_eq!(
            Surface3D::new(
                vec![f64::NAN, 1.0],
                vec![0.0, 1.0],
                vec![vec![0.0, 1.0], vec![0.0, 1.0]]
            ),
            Err(Surface3DError::NonFiniteCoordinate { axis: "x", index: 0 })
        );
        assert_eq!(
            Surface3D::new(
                vec![0.0, 1.0],
                vec![0.0, 1.0],
                vec![vec![0.0, 1.0], vec![0.0, f64::NAN]]
            ),
            Err(Surface3DError::NonFiniteValue { row: 1, column: 1 })
        );
        assert_eq!(
            Surface3D::from_flat(vec![0.0, 1.0], vec![0.0, 1.0], vec![0.0, 1.0, 2.0]),
            Err(Surface3DError::ValueCountMismatch { expected: 4, found: 3 })
        );
        assert_eq!(grid_2x2().z_bounds(), Some(Interval::new(1.0, 4.0)));
    }
}
