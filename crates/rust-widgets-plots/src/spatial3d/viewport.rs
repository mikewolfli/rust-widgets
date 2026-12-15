// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Multi-viewport 3D layouts.
//!
//! A [`Viewport3D`] pairs a pixel rectangle on the render target with a camera,
//! model transform and clear colour. [`partition`] divides a target into a
//! row-major grid of rectangles that tile the whole surface without gaps or
//! overlaps (remainder pixels are distributed by exact integer boundaries).

use super::geom::{project_mesh, project_point, Camera, Mat4, Mesh3D, ProjectedTriangle, Vec3};
use core::fmt;
use rust_widgets::core::{Color, Rect, Size};

/// Why a viewport grid could not be created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewport3DError {
    /// The grid requested zero rows.
    ZeroRows,
    /// The grid requested zero columns.
    ZeroColumns,
    /// The target surface has a zero dimension or the grid has more cells than
    /// the target has pixels along an axis.
    GridExceedsTarget {
        /// Requested rows.
        rows: usize,
        /// Requested columns.
        columns: usize,
        /// Target width in pixels.
        width: u32,
        /// Target height in pixels.
        height: u32,
    },
    /// `rows * columns` overflowed.
    GridTooLarge,
}

impl fmt::Display for Viewport3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroRows => write!(f, "a viewport grid needs at least one row"),
            Self::ZeroColumns => write!(f, "a viewport grid needs at least one column"),
            Self::GridExceedsTarget { rows, columns, width, height } => {
                write!(f, "a {rows}x{columns} grid cannot partition a {width}x{height} target")
            }
            Self::GridTooLarge => write!(f, "the viewport grid dimensions overflow"),
        }
    }
}

impl core::error::Error for Viewport3DError {}

/// One 3D view: pixel rectangle, camera, model transform and clear colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Viewport3D {
    /// Region of the render target in pixels.
    pub rect: Rect,
    /// Camera for this view.
    pub camera: Camera,
    /// Model transform applied before the view-projection.
    pub model: Mat4,
    /// Clear colour behind the scene.
    pub background: Color,
}

impl Viewport3D {
    /// Creates a viewport with identity model transform and black background.
    pub fn new(rect: Rect, camera: Camera) -> Self {
        Self { rect, camera, model: Mat4::IDENTITY, background: Color::BLACK }
    }

    /// Replaces the model transform.
    pub fn with_model(mut self, model: Mat4) -> Self {
        self.model = model;
        self
    }

    /// Replaces the clear colour.
    pub fn with_background(mut self, background: Color) -> Self {
        self.background = background;
        self
    }

    /// Width divided by height, falling back to `1.0` for a zero-height region.
    pub fn aspect(&self) -> f32 {
        if self.rect.height == 0 {
            1.0
        } else {
            self.rect.width as f32 / self.rect.height as f32
        }
    }

    /// The world-to-clip matrix for this view's aspect ratio.
    pub fn view_projection(&self) -> Mat4 {
        self.camera.view_projection(self.aspect())
    }

    /// Projects one model-space point into the full target's pixel coordinates.
    pub fn project_point(&self, point: Vec3, target: Size) -> Option<[f32; 3]> {
        project_point(point, &self.model, &self.camera, self.rect, target)
    }

    /// Projects a mesh into the full target's pixel coordinates.
    pub fn project_mesh(&self, mesh: &Mesh3D, target: Size) -> Vec<ProjectedTriangle> {
        project_mesh(mesh, &self.model, &self.camera, self.rect, target)
    }
}

/// Partitions `target` into `rows` x `columns` rectangles in row-major order.
///
/// Integer boundaries `coord = index * extent / count` guarantee that every
/// rectangle is non-empty (when the grid fits the target), cells never overlap
/// and their union is exactly `target`.
pub fn partition(target: Size, rows: usize, columns: usize) -> Result<Vec<Rect>, Viewport3DError> {
    if rows == 0 {
        return Err(Viewport3DError::ZeroRows);
    }
    if columns == 0 {
        return Err(Viewport3DError::ZeroColumns);
    }
    let count = rows.checked_mul(columns).ok_or(Viewport3DError::GridTooLarge)?;
    let width = target.width as u64;
    let height = target.height as u64;
    let rows_u64 = u64::try_from(rows).map_err(|_| Viewport3DError::GridTooLarge)?;
    let columns_u64 = u64::try_from(columns).map_err(|_| Viewport3DError::GridTooLarge)?;
    if width == 0 || height == 0 || columns_u64 > width || rows_u64 > height {
        return Err(Viewport3DError::GridExceedsTarget {
            rows,
            columns,
            width: target.width,
            height: target.height,
        });
    }

    let mut rects = Vec::with_capacity(count);
    for row in 0..rows_u64 {
        let y0 = (row * height / rows_u64) as i32;
        let y1 = ((row + 1) * height / rows_u64) as i32;
        for column in 0..columns_u64 {
            let x0 = (column * width / columns_u64) as i32;
            let x1 = ((column + 1) * width / columns_u64) as i32;
            rects.push(Rect::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32));
        }
    }
    Ok(rects)
}

/// Builds a row-major grid of viewports sharing one camera.
pub fn grid_viewports(
    target: Size,
    rows: usize,
    columns: usize,
    camera: Camera,
) -> Result<Vec<Viewport3D>, Viewport3DError> {
    let rects = partition(target, rows, columns)?;
    Ok(rects.into_iter().map(|rect| Viewport3D::new(rect, camera)).collect())
}

#[cfg(test)]
mod tests {
    use super::super::geom::{Mesh3D, Vertex3D};
    use super::*;
    use rust_widgets::core::Color;

    fn test_camera() -> Camera {
        Camera::new(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y)
    }

    fn assert_close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "expected {b}, got {a}");
    }

    #[test]
    fn partition_exact_grid_is_row_major_and_tiles_the_target() {
        let rects = partition(Size::new(100, 100), 2, 2).unwrap();
        assert_eq!(
            rects,
            vec![
                Rect::new(0, 0, 50, 50),
                Rect::new(50, 0, 50, 50),
                Rect::new(0, 50, 50, 50),
                Rect::new(50, 50, 50, 50),
            ]
        );

        let single = partition(Size::new(30, 20), 1, 1).unwrap();
        assert_eq!(single, vec![Rect::new(0, 0, 30, 20)]);
    }

    #[test]
    fn partition_distributes_remainder_pixels_without_gaps_or_overlap() {
        let target = Size::new(101, 103);
        let rects = partition(target, 2, 2).unwrap();
        assert_eq!(
            rects,
            vec![
                Rect::new(0, 0, 50, 51),
                Rect::new(50, 0, 51, 51),
                Rect::new(0, 51, 50, 52),
                Rect::new(50, 51, 51, 52),
            ]
        );
        let area: u64 = rects.iter().map(|r| r.width as u64 * r.height as u64).sum();
        assert_eq!(area, target.width as u64 * target.height as u64);
        for (index, rect) in rects.iter().enumerate() {
            assert!(rect.width > 0 && rect.height > 0);
            assert!(rect.x >= 0 && rect.y >= 0);
            assert!((rect.x as u32 + rect.width) <= target.width);
            assert!((rect.y as u32 + rect.height) <= target.height);
            for other in rects.iter().skip(index + 1) {
                let separated = rect.x + rect.width as i32 <= other.x
                    || other.x + other.width as i32 <= rect.x
                    || rect.y + rect.height as i32 <= other.y
                    || other.y + other.height as i32 <= rect.y;
                assert!(separated, "cells {rect:?} and {other:?} overlap");
            }
        }

        let odd = partition(Size::new(7, 5), 3, 4).unwrap();
        assert_eq!(odd.len(), 12);
        let area: u64 = odd.iter().map(|r| r.width as u64 * r.height as u64).sum();
        assert_eq!(area, 7 * 5);
        assert!(odd.iter().all(|r| r.width > 0 && r.height > 0));
    }

    #[test]
    fn partition_rejects_invalid_grids() {
        assert_eq!(partition(Size::new(10, 10), 0, 2), Err(Viewport3DError::ZeroRows));
        assert_eq!(partition(Size::new(10, 10), 2, 0), Err(Viewport3DError::ZeroColumns));
        assert_eq!(
            partition(Size::new(10, 2), 3, 1),
            Err(Viewport3DError::GridExceedsTarget { rows: 3, columns: 1, width: 10, height: 2 })
        );
        assert_eq!(
            partition(Size::new(2, 10), 1, 3),
            Err(Viewport3DError::GridExceedsTarget { rows: 1, columns: 3, width: 2, height: 10 })
        );
        assert_eq!(
            partition(Size::new(0, 10), 1, 1),
            Err(Viewport3DError::GridExceedsTarget { rows: 1, columns: 1, width: 0, height: 10 })
        );
    }

    #[test]
    fn multi_viewport_projection_lands_each_view_in_its_own_region() {
        let target = Size::new(100, 80);
        let camera = test_camera();
        let views = grid_viewports(target, 1, 2, camera).unwrap();
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].rect, Rect::new(0, 0, 50, 80));
        assert_eq!(views[1].rect, Rect::new(50, 0, 50, 80));

        let left = views[0].project_point(Vec3::ZERO, target).unwrap();
        let right = views[1].project_point(Vec3::ZERO, target).unwrap();
        assert_close(left[0], 25.0);
        assert_close(left[1], 40.0);
        assert_close(right[0], 75.0);
        assert_close(right[1], 40.0);
        assert_close(views[0].aspect(), 50.0 / 80.0);
        assert_eq!(views[0].background, Color::BLACK);
    }

    #[test]
    fn viewport_builders_and_mesh_projection() {
        let target = Size::new(100, 80);
        let camera = test_camera();
        let mesh = Mesh3D::new(
            vec![
                Vertex3D::new(Vec3::new(-0.5, -0.5, 0.0), Color::RED),
                Vertex3D::new(Vec3::new(0.5, -0.5, 0.0), Color::RED),
                Vertex3D::new(Vec3::new(0.0, 0.5, 0.0), Color::RED),
            ],
            vec![0, 1, 2],
        )
        .unwrap();
        let viewport = Viewport3D::new(Rect::new(10, 0, 40, 80), camera)
            .with_model(Mat4::translation(0.0, 0.0, 0.0))
            .with_background(Color::rgb(5, 6, 7));
        assert_eq!(viewport.background, Color::rgb(5, 6, 7));
        let projected = viewport.project_mesh(&mesh, target);
        assert_eq!(projected.len(), 1);
        assert_eq!(projected[0].color, Color::RED);
        // The viewport's horizontal center is x = 10 + 40/2 = 30.
        let center = viewport.project_point(Vec3::ZERO, target).unwrap();
        assert_close(center[0], 30.0);
        assert_close(center[1], 40.0);

        let zero_height = Viewport3D::new(Rect::new(0, 0, 10, 0), camera);
        assert_eq!(zero_height.aspect(), 1.0);
        assert_eq!(zero_height.view_projection(), camera.view_projection(1.0));
    }
}
