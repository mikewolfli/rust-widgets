// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D scatter (point cloud) item and its projected representation.

use core::fmt;
use rust_widgets::core::Color;

use super::geom::{project_point, Camera, Mat4, Vec3};
use rust_widgets::core::{Rect, Size};

/// One point in a 3D point cloud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScatterPoint3D {
    /// Model-space position.
    pub position: Vec3,
    /// Point colour.
    pub color: Color,
}

impl ScatterPoint3D {
    /// Creates a coloured scatter point.
    pub const fn new(position: Vec3, color: Color) -> Self {
        Self { position, color }
    }
}

/// A point projected to surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedScatterPoint {
    /// X position in surface pixels.
    pub x: f32,
    /// Y position in surface pixels.
    pub y: f32,
    /// Normalised depth in `0..=1`.
    pub depth: f32,
    /// Point colour.
    pub color: Color,
}

/// Why a scatter point could not be added.
#[derive(Debug, Clone, PartialEq)]
pub enum Scatter3DError {
    /// The position contained a non-finite component.
    NonFinitePosition,
}

impl fmt::Display for Scatter3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinitePosition => write!(f, "scatter point position is not finite"),
        }
    }
}

impl core::error::Error for Scatter3DError {}

/// A 3D point-cloud item (distinct from the single-point `Dot3D` enrichment).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scatter3D {
    points: Vec<ScatterPoint3D>,
    point_size: f32,
}

impl Scatter3D {
    /// Creates an empty point cloud with a default point size of `3.0`.
    pub fn new() -> Self {
        Self { points: Vec::new(), point_size: 3.0 }
    }

    /// Builds a point cloud from already validated points.
    pub fn from_points(points: Vec<ScatterPoint3D>) -> Self {
        let mut scatter = Self::new();
        for point in points {
            if point.position.is_finite() {
                scatter.points.push(point);
            }
        }
        scatter
    }

    /// Builder helper setting the point size in pixels.
    pub fn with_point_size(mut self, size: f32) -> Self {
        self.set_point_size(size);
        self
    }

    /// Adds a point; rejects non-finite positions.
    pub fn add_point(&mut self, point: ScatterPoint3D) -> Result<usize, Scatter3DError> {
        if !point.position.is_finite() {
            return Err(Scatter3DError::NonFinitePosition);
        }
        let index = self.points.len();
        self.points.push(point);
        Ok(index)
    }

    /// The point list.
    pub fn points(&self) -> &[ScatterPoint3D] {
        &self.points
    }

    /// Number of points.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether the cloud is empty.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Removes all points.
    pub fn clear(&mut self) {
        self.points.clear();
    }

    /// The point size in pixels.
    pub fn point_size(&self) -> f32 {
        self.point_size
    }

    /// Sets the point size, clamped to a positive finite value.
    pub fn set_point_size(&mut self, size: f32) {
        self.point_size = if size.is_finite() { size.max(0.5) } else { 3.0 };
    }

    /// Projects every finite point into surface pixels.
    ///
    /// Points behind the camera or with non-finite projection are dropped.
    pub fn project(
        &self,
        model: &Mat4,
        camera: &Camera,
        viewport: Rect,
        target: Size,
    ) -> Vec<ProjectedScatterPoint> {
        if target.width == 0 || target.height == 0 || viewport.width == 0 || viewport.height == 0 {
            return Vec::new();
        }
        let mut projected = Vec::with_capacity(self.points.len());
        for point in &self.points {
            if !point.position.is_finite() {
                continue;
            }
            if let Some([x, y, depth]) =
                project_point(point.position, model, camera, viewport, target)
            {
                if x.is_finite() && y.is_finite() && depth.is_finite() {
                    projected.push(ProjectedScatterPoint { x, y, depth, color: point.color });
                }
            }
        }
        projected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Camera {
        Camera::new(Vec3::new(4.0, 3.0, 6.0), Vec3::ZERO, Vec3::Y)
    }

    #[test]
    fn projects_points_and_drops_nothing_in_front() {
        let mut scatter = Scatter3D::new();
        assert!(scatter.is_empty());
        assert_eq!(
            scatter.add_point(ScatterPoint3D::new(Vec3::new(f32::NAN, 0.0, 0.0), Color::RED)),
            Err(Scatter3DError::NonFinitePosition)
        );
        assert_eq!(scatter.add_point(ScatterPoint3D::new(Vec3::ZERO, Color::RED)), Ok(0));
        scatter
            .add_point(ScatterPoint3D::new(Vec3::new(1.0, 1.0, 1.0), Color::BLUE))
            .expect("finite");
        assert_eq!(scatter.len(), 2);
        let projected = scatter.project(
            &Mat4::IDENTITY,
            &camera(),
            Rect::new(0, 0, 200, 150),
            Size::new(200, 150),
        );
        assert_eq!(projected.len(), 2);
        for point in &projected {
            assert!(point.x.is_finite() && point.y.is_finite());
            assert!(point.depth >= 0.0 && point.depth <= 1.0);
        }
        let from_points = Scatter3D::from_points(vec![
            ScatterPoint3D::new(Vec3::ZERO, Color::RED),
            ScatterPoint3D::new(Vec3::new(f32::INFINITY, 0.0, 0.0), Color::RED),
        ]);
        assert_eq!(from_points.len(), 1);
        assert_eq!(from_points.point_size(), 3.0);
        let sized = from_points.with_point_size(8.0);
        assert_eq!(sized.point_size(), 8.0);
        let mut normalized = sized.clone();
        normalized.set_point_size(f32::NAN);
        assert_eq!(normalized.point_size(), 3.0);
    }

    #[test]
    fn empty_and_degenerate_projections_are_honest() {
        let empty = Scatter3D::new();
        assert!(empty
            .project(&Mat4::IDENTITY, &camera(), Rect::new(0, 0, 100, 100), Size::new(100, 100))
            .is_empty());
        // Behind the camera: w <= epsilon, dropped.
        let behind = Scatter3D::from_points(vec![ScatterPoint3D::new(
            Vec3::new(0.0, 0.0, 1000.0),
            Color::GREEN,
        )]);
        assert!(behind
            .project(&Mat4::IDENTITY, &camera(), Rect::new(0, 0, 100, 100), Size::new(100, 100))
            .is_empty());
        // Zero target/viewport produce no projection.
        let single = Scatter3D::from_points(vec![ScatterPoint3D::new(Vec3::ZERO, Color::RED)]);
        assert!(single
            .project(&Mat4::IDENTITY, &camera(), Rect::new(0, 0, 0, 100), Size::new(100, 100))
            .is_empty());
        assert!(single
            .project(&Mat4::IDENTITY, &camera(), Rect::new(0, 0, 100, 100), Size::new(0, 100))
            .is_empty());
        let mut cleared = single;
        cleared.clear();
        assert!(cleared.is_empty());
    }
}
