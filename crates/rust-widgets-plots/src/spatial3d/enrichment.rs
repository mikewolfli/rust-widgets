// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D scene enrichments: cones, crosshairs, dots, arrows and boxes.
//!
//! Each enrichment generates a validated [`Mesh3D`] in model space through the
//! [`Enrichment3D`] trait. All geometry is checked before conversion to `f32`,
//! and every constructed mesh goes through [`Mesh3D::new`].

use super::geom::{merge_meshes, rect_prism_mesh, Mesh3D, Mesh3DError, Vec3, Vertex3D};
use crate::base::Point3;
use core::fmt;
use rust_widgets::core::Color;

/// Why an enrichment could not generate its mesh.
#[derive(Debug, Clone, PartialEq)]
pub enum Enrichment3DError {
    /// A coordinate or dimension was NaN or infinite.
    NonFinite {
        /// The offending field name.
        field: &'static str,
    },
    /// A value cannot be represented as a finite `f32` mesh coordinate.
    OutOfRange {
        /// The offending field name.
        field: &'static str,
    },
    /// A dimension or count was outside its valid range.
    InvalidDimension {
        /// The offending field name.
        field: &'static str,
        /// The supplied value.
        value: f64,
    },
    /// An arrow head was at least as long as the whole arrow.
    HeadLongerThanArrow {
        /// Total arrow length.
        length: f64,
        /// Requested head length.
        head_length: f64,
    },
    /// Concatenating meshes overflowed the index type.
    TooManyVertices,
    /// The constructed mesh failed [`Mesh3D::new`] validation.
    Mesh(Mesh3DError),
}

impl fmt::Display for Enrichment3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite { field } => write!(f, "enrichment field `{field}` is not finite"),
            Self::OutOfRange { field } => {
                write!(f, "enrichment field `{field}` cannot be represented as f32")
            }
            Self::InvalidDimension { field, value } => {
                write!(f, "enrichment field `{field}` is out of range: {value}")
            }
            Self::HeadLongerThanArrow { length, head_length } => {
                write!(
                    f,
                    "arrow head length {head_length} must be shorter than arrow length {length}"
                )
            }
            Self::TooManyVertices => write!(f, "too many enrichment vertices to index with u32"),
            Self::Mesh(error) => write!(f, "enrichment mesh is invalid: {error}"),
        }
    }
}

impl core::error::Error for Enrichment3DError {}

fn check_finite(field: &'static str, value: f64) -> Result<(), Enrichment3DError> {
    if !value.is_finite() {
        return Err(Enrichment3DError::NonFinite { field });
    }
    if !(value as f32).is_finite() {
        return Err(Enrichment3DError::OutOfRange { field });
    }
    Ok(())
}

fn check_point(field: &'static str, point: Point3) -> Result<(), Enrichment3DError> {
    check_finite(field, point.x)?;
    check_finite(field, point.y)?;
    check_finite(field, point.z)?;
    Ok(())
}

/// A drawable 3D marker that produces a model-space triangle mesh.
pub trait Enrichment3D {
    /// The marker's primary colour.
    fn color(&self) -> Color;
    /// Generates the marker mesh.
    fn to_mesh(&self) -> Result<Mesh3D, Enrichment3DError>;
}

fn unit_from_axis(axis: Vec3, fallback: Vec3) -> Vec3 {
    axis.normalized().unwrap_or(fallback)
}

/// A cone standing on `base` with its apex at `base + (0, 0, height)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cone3D {
    /// Base centre.
    pub base: Point3,
    /// Base radius.
    pub radius: f64,
    /// Height along +Z.
    pub height: f64,
    /// Number of segments around the circumference (at least 3).
    pub segments: usize,
    /// Cone colour.
    pub color: Color,
}

impl Cone3D {
    /// Creates a 12-segment orange cone.
    pub fn new(base: Point3, radius: f64, height: f64) -> Self {
        Self { base, radius, height, segments: 12, color: Color::rgb(240, 160, 60) }
    }

    /// Sets the segment count (clamped to at least 3).
    pub fn with_segments(mut self, segments: usize) -> Self {
        self.segments = segments.max(3);
        self
    }

    /// Sets the cone colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    fn validate(&self) -> Result<(), Enrichment3DError> {
        check_point("base", self.base)?;
        check_finite("radius", self.radius)?;
        check_finite("height", self.height)?;
        if self.radius <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "radius",
                value: self.radius,
            });
        }
        if self.height <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "height",
                value: self.height,
            });
        }
        if self.segments < 3 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "segments",
                value: self.segments as f64,
            });
        }
        Ok(())
    }
}

impl Enrichment3D for Cone3D {
    fn color(&self) -> Color {
        self.color
    }

    fn to_mesh(&self) -> Result<Mesh3D, Enrichment3DError> {
        self.validate()?;
        let bx = self.base.x as f32;
        let by = self.base.y as f32;
        let bz = self.base.z as f32;
        let radius = self.radius as f32;
        let height = self.height as f32;
        let segments = self.segments;

        let mut vertices = Vec::with_capacity(segments + 3);
        vertices.push(Vertex3D::new(Vec3::new(bx, by, bz + height), self.color));
        for index in 0..=segments {
            let angle = core::f32::consts::TAU * index as f32 / segments as f32;
            vertices.push(Vertex3D::new(
                Vec3::new(bx + radius * angle.cos(), by + radius * angle.sin(), bz),
                self.color,
            ));
        }
        let base_center = vertices.len() as u32;
        vertices.push(Vertex3D::new(Vec3::new(bx, by, bz), self.color));

        let mut indices = Vec::with_capacity(segments * 6);
        for index in 0..segments {
            let ring_a = 1 + index as u32;
            let ring_b = ring_a + 1;
            indices.extend_from_slice(&[0, ring_a, ring_b]);
            indices.extend_from_slice(&[base_center, ring_b, ring_a]);
        }
        Mesh3D::new(vertices, indices).map_err(Enrichment3DError::Mesh)
    }
}

/// Three thin bars crossing at `center` along the coordinate axes.
#[derive(Debug, Clone, PartialEq)]
pub struct CrossHair3D {
    /// Crossing point.
    pub center: Point3,
    /// Total span along each axis.
    pub size: f64,
    /// Bar thickness along the two cross axes.
    pub thickness: f64,
    /// Bar colour.
    pub color: Color,
}

impl CrossHair3D {
    /// Creates a crosshair with span `size` and thickness `0.08`.
    pub fn new(center: Point3, size: f64) -> Self {
        Self { center, size, thickness: 0.08, color: Color::rgb(230, 230, 230) }
    }

    /// Sets the bar thickness.
    pub fn with_thickness(mut self, thickness: f64) -> Self {
        self.thickness = thickness;
        self
    }

    /// Sets the colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    fn validate(&self) -> Result<(), Enrichment3DError> {
        check_point("center", self.center)?;
        check_finite("size", self.size)?;
        check_finite("thickness", self.thickness)?;
        if self.size <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension { field: "size", value: self.size });
        }
        if self.thickness <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "thickness",
                value: self.thickness,
            });
        }
        Ok(())
    }
}

impl Enrichment3D for CrossHair3D {
    fn color(&self) -> Color {
        self.color
    }

    fn to_mesh(&self) -> Result<Mesh3D, Enrichment3DError> {
        self.validate()?;
        let c = self.center;
        let half = self.size * 0.5;
        let half_t = self.thickness * 0.5;
        let bars = [
            (
                Vec3::new((c.x - half) as f32, (c.y - half_t) as f32, (c.z - half_t) as f32),
                Vec3::new((c.x + half) as f32, (c.y + half_t) as f32, (c.z + half_t) as f32),
            ),
            (
                Vec3::new((c.x - half_t) as f32, (c.y - half) as f32, (c.z - half_t) as f32),
                Vec3::new((c.x + half_t) as f32, (c.y + half) as f32, (c.z + half_t) as f32),
            ),
            (
                Vec3::new((c.x - half_t) as f32, (c.y - half_t) as f32, (c.z - half) as f32),
                Vec3::new((c.x + half_t) as f32, (c.y + half_t) as f32, (c.z + half) as f32),
            ),
        ];
        let meshes: Vec<Mesh3D> =
            bars.iter().map(|(min, max)| rect_prism_mesh(*min, *max, self.color)).collect();
        merge_meshes(&meshes).ok_or(Enrichment3DError::TooManyVertices)
    }
}

/// A small UV sphere marking a point.
#[derive(Debug, Clone, PartialEq)]
pub struct Dot3D {
    /// Sphere centre.
    pub center: Point3,
    /// Sphere radius.
    pub radius: f64,
    /// Longitude segments (at least 3).
    pub segments: usize,
    /// Latitude rings (at least 2).
    pub rings: usize,
    /// Sphere colour.
    pub color: Color,
}

impl Dot3D {
    /// Creates a 12x6-segment sphere.
    pub fn new(center: Point3, radius: f64) -> Self {
        Self { center, radius, segments: 12, rings: 6, color: Color::rgb(250, 220, 80) }
    }

    /// Sets the longitude segment count (clamped to at least 3).
    pub fn with_segments(mut self, segments: usize) -> Self {
        self.segments = segments.max(3);
        self
    }

    /// Sets the latitude ring count (clamped to at least 2).
    pub fn with_rings(mut self, rings: usize) -> Self {
        self.rings = rings.max(2);
        self
    }

    /// Sets the dot colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    fn validate(&self) -> Result<(), Enrichment3DError> {
        check_point("center", self.center)?;
        check_finite("radius", self.radius)?;
        if self.radius <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "radius",
                value: self.radius,
            });
        }
        if self.segments < 3 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "segments",
                value: self.segments as f64,
            });
        }
        if self.rings < 2 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "rings",
                value: self.rings as f64,
            });
        }
        Ok(())
    }
}

impl Enrichment3D for Dot3D {
    fn color(&self) -> Color {
        self.color
    }

    fn to_mesh(&self) -> Result<Mesh3D, Enrichment3DError> {
        self.validate()?;
        let cx = self.center.x as f32;
        let cy = self.center.y as f32;
        let cz = self.center.z as f32;
        let radius = self.radius as f32;
        let segments = self.segments;
        let rings = self.rings;
        let columns = segments + 1;

        let mut vertices = Vec::with_capacity((rings + 1) * columns);
        for row in 0..=rings {
            let phi =
                -core::f32::consts::FRAC_PI_2 + core::f32::consts::PI * row as f32 / rings as f32;
            let (sin_phi, cos_phi) = phi.sin_cos();
            for column in 0..columns {
                let theta = core::f32::consts::TAU * column as f32 / segments as f32;
                let (sin_theta, cos_theta) = theta.sin_cos();
                vertices.push(Vertex3D::new(
                    Vec3::new(
                        cx + radius * cos_phi * cos_theta,
                        cy + radius * cos_phi * sin_theta,
                        cz + radius * sin_phi,
                    ),
                    self.color,
                ));
            }
        }

        let mut indices = Vec::with_capacity(rings * segments * 6);
        for row in 0..rings {
            for column in 0..segments {
                let top_left = (row * columns + column) as u32;
                let top_right = top_left + 1;
                let bottom_left = ((row + 1) * columns + column) as u32;
                let bottom_right = bottom_left + 1;
                indices.extend_from_slice(&[
                    top_left,
                    bottom_left,
                    top_right,
                    top_right,
                    bottom_left,
                    bottom_right,
                ]);
            }
        }
        Mesh3D::new(vertices, indices).map_err(Enrichment3DError::Mesh)
    }
}

/// A 3D arrow from `start` to `end` with a cylindrical shaft and cone head.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrow3D {
    /// Tail position.
    pub start: Point3,
    /// Tip position.
    pub end: Point3,
    /// Shaft radius.
    pub radius: f64,
    /// Head base radius.
    pub head_radius: f64,
    /// Head length measured back from `end`.
    pub head_length: f64,
    /// Radial segments (at least 3).
    pub segments: usize,
    /// Arrow colour.
    pub color: Color,
}

impl Arrow3D {
    /// Creates a 12-segment yellow arrow with radius `0.05` and head `0.15 x 0.3`.
    pub fn new(start: Point3, end: Point3) -> Self {
        Self {
            start,
            end,
            radius: 0.05,
            head_radius: 0.15,
            head_length: 0.3,
            segments: 12,
            color: Color::rgb(250, 210, 60),
        }
    }

    /// Sets the shaft radius.
    pub fn with_radius(mut self, radius: f64) -> Self {
        self.radius = radius;
        self
    }

    /// Sets the head radius and length.
    pub fn with_head(mut self, head_radius: f64, head_length: f64) -> Self {
        self.head_radius = head_radius;
        self.head_length = head_length;
        self
    }

    /// Sets the radial segment count (clamped to at least 3).
    pub fn with_segments(mut self, segments: usize) -> Self {
        self.segments = segments.max(3);
        self
    }

    /// Sets the arrow colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    fn validate(&self) -> Result<(f64, Vec3), Enrichment3DError> {
        check_point("start", self.start)?;
        check_point("end", self.end)?;
        check_finite("radius", self.radius)?;
        check_finite("head_radius", self.head_radius)?;
        check_finite("head_length", self.head_length)?;
        if self.radius <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "radius",
                value: self.radius,
            });
        }
        if self.head_radius <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "head_radius",
                value: self.head_radius,
            });
        }
        if self.head_length <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "head_length",
                value: self.head_length,
            });
        }
        if self.segments < 3 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "segments",
                value: self.segments as f64,
            });
        }
        let direction = Vec3::new(
            (self.end.x - self.start.x) as f32,
            (self.end.y - self.start.y) as f32,
            (self.end.z - self.start.z) as f32,
        );
        let length = direction.length() as f64;
        if !length.is_finite() || length <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension { field: "length", value: length });
        }
        if self.head_length >= length {
            return Err(Enrichment3DError::HeadLongerThanArrow {
                length,
                head_length: self.head_length,
            });
        }
        let Some(unit) = direction.normalized() else {
            return Err(Enrichment3DError::InvalidDimension { field: "length", value: length });
        };
        Ok((length, unit))
    }
}

fn perpendicular_basis(direction: Vec3) -> (Vec3, Vec3) {
    let helper = if direction.z.abs() < 0.99 { Vec3::Z } else { Vec3::Y };
    let u = unit_from_axis(direction.cross(helper), Vec3::X);
    let v = unit_from_axis(direction.cross(u), Vec3::Y);
    (u, v)
}

impl Enrichment3D for Arrow3D {
    fn color(&self) -> Color {
        self.color
    }

    fn to_mesh(&self) -> Result<Mesh3D, Enrichment3DError> {
        let (_length, direction) = self.validate()?;
        let (u, v) = perpendicular_basis(direction);
        let start = Vec3::new(self.start.x as f32, self.start.y as f32, self.start.z as f32);
        let end = Vec3::new(self.end.x as f32, self.end.y as f32, self.end.z as f32);
        let head_base = Vec3::new(
            end.x - direction.x * self.head_length as f32,
            end.y - direction.y * self.head_length as f32,
            end.z - direction.z * self.head_length as f32,
        );
        let radius = self.radius as f32;
        let head_radius = self.head_radius as f32;
        let segments = self.segments;

        let mut vertices = Vec::new();
        let mut indices = Vec::new();

        // Shaft: two rings connected around the circumference.
        let ring = |center: Vec3, r: f32| -> Vec<(f32, f32, f32)> {
            (0..=segments)
                .map(|index| {
                    let angle = core::f32::consts::TAU * index as f32 / segments as f32;
                    let (sin, cos) = angle.sin_cos();
                    (
                        center.x + u.x * r * cos + v.x * r * sin,
                        center.y + u.y * r * cos + v.y * r * sin,
                        center.z + u.z * r * cos + v.z * r * sin,
                    )
                })
                .collect()
        };

        let start_ring = ring(start, radius);
        let end_ring = ring(head_base, radius);
        for (px, py, pz) in &start_ring {
            vertices.push(Vertex3D::new(Vec3::new(*px, *py, *pz), self.color));
        }
        for (px, py, pz) in &end_ring {
            vertices.push(Vertex3D::new(Vec3::new(*px, *py, *pz), self.color));
        }
        let ring_stride = (segments + 1) as u32;
        for index in 0..segments as u32 {
            let a = index;
            let b = index + 1;
            let c = ring_stride + index;
            let d = ring_stride + index + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }

        // Head: base ring, center cap and apex at `end`.
        let head_ring_start = vertices.len() as u32;
        let head_base_ring = ring(head_base, head_radius);
        for (px, py, pz) in &head_base_ring {
            vertices.push(Vertex3D::new(Vec3::new(*px, *py, *pz), self.color));
        }
        let head_center = vertices.len() as u32;
        vertices.push(Vertex3D::new(head_base, self.color));
        let apex = vertices.len() as u32;
        vertices.push(Vertex3D::new(end, self.color));
        for index in 0..segments as u32 {
            let a = head_ring_start + index;
            let b = head_ring_start + index + 1;
            indices.extend_from_slice(&[apex, a, b]);
            indices.extend_from_slice(&[head_center, b, a]);
        }

        Mesh3D::new(vertices, indices).map_err(Enrichment3DError::Mesh)
    }
}

/// An axis-aligned box centred on `center` with extents `size`.
#[derive(Debug, Clone, PartialEq)]
pub struct Box3D {
    /// Box centre.
    pub center: Point3,
    /// Full extents along x, y and z.
    pub size: Point3,
    /// Box colour (faces are brightness-shaded).
    pub color: Color,
}

impl Box3D {
    /// Creates a box of the given extents.
    pub fn new(center: Point3, size: Point3) -> Self {
        Self { center, size, color: Color::rgb(120, 160, 210) }
    }

    /// Sets the box colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    fn validate(&self) -> Result<(), Enrichment3DError> {
        check_point("center", self.center)?;
        check_point("size", self.size)?;
        if self.size.x <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "size.x",
                value: self.size.x,
            });
        }
        if self.size.y <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "size.y",
                value: self.size.y,
            });
        }
        if self.size.z <= 0.0 {
            return Err(Enrichment3DError::InvalidDimension {
                field: "size.z",
                value: self.size.z,
            });
        }
        Ok(())
    }
}

impl Enrichment3D for Box3D {
    fn color(&self) -> Color {
        self.color
    }

    fn to_mesh(&self) -> Result<Mesh3D, Enrichment3DError> {
        self.validate()?;
        let half = Point3::new(self.size.x * 0.5, self.size.y * 0.5, self.size.z * 0.5);
        let min = Vec3::new(
            (self.center.x - half.x) as f32,
            (self.center.y - half.y) as f32,
            (self.center.z - half.z) as f32,
        );
        let max = Vec3::new(
            (self.center.x + half.x) as f32,
            (self.center.y + half.y) as f32,
            (self.center.z + half.z) as f32,
        );
        Ok(rect_prism_mesh(min, max, self.color))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_bounds(mesh: &Mesh3D, min: (f32, f32, f32), max: (f32, f32, f32)) {
        for vertex in mesh.vertices() {
            let p = vertex.position;
            assert!(p.x >= min.0 - 1e-5 && p.x <= max.0 + 1e-5, "x out of bounds: {p:?}");
            assert!(p.y >= min.1 - 1e-5 && p.y <= max.1 + 1e-5, "y out of bounds: {p:?}");
            assert!(p.z >= min.2 - 1e-5 && p.z <= max.2 + 1e-5, "z out of bounds: {p:?}");
        }
    }

    #[test]
    fn cone_mesh_has_apex_ring_and_base_cap() {
        let cone = Cone3D::new(Point3::new(1.0, 2.0, 3.0), 2.0, 4.0)
            .with_segments(8)
            .with_color(Color::GREEN);
        assert_eq!(cone.color(), Color::GREEN);
        let mesh = cone.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 8 + 3);
        assert_eq!(mesh.triangle_count(), 16);
        assert_eq!(mesh.vertices()[0].position, Vec3::new(1.0, 2.0, 7.0));
        assert_bounds(&mesh, (-1.0, 0.0, 3.0), (3.0, 4.0, 7.0));
        assert!(mesh.vertices().iter().all(|v| v.color == Color::GREEN));

        assert_eq!(
            Cone3D::new(Point3::zero(), 0.0, 1.0).to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "radius", value: 0.0 })
        );
        assert_eq!(
            Cone3D::new(Point3::zero(), 1.0, -1.0).to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "height", value: -1.0 })
        );
        let mut bad = Cone3D::new(Point3::zero(), 1.0, 1.0);
        bad.segments = 2;
        assert!(matches!(
            bad.to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "segments", .. })
        ));
    }

    #[test]
    fn crosshair_mesh_has_three_crossing_bars() {
        let cross = CrossHair3D::new(Point3::new(1.0, 2.0, 3.0), 2.0)
            .with_thickness(0.2)
            .with_color(Color::CYAN);
        assert_eq!(cross.color(), Color::CYAN);
        let mesh = cross.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 3 * 24);
        assert_eq!(mesh.triangle_count(), 3 * 12);
        assert_bounds(&mesh, (0.0, 1.0, 2.0), (2.0, 3.0, 4.0));

        assert_eq!(
            CrossHair3D::new(Point3::zero(), 0.0).to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "size", value: 0.0 })
        );
        assert_eq!(
            CrossHair3D::new(Point3::zero(), 1.0).with_thickness(0.0).to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "thickness", value: 0.0 })
        );
    }

    #[test]
    fn dot_mesh_is_a_unit_sphere_around_its_center() {
        let dot = Dot3D::new(Point3::new(-1.0, 0.5, 2.0), 1.5)
            .with_segments(8)
            .with_rings(4)
            .with_color(Color::MAGENTA);
        assert_eq!(dot.color(), Color::MAGENTA);
        let mesh = dot.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), (4 + 1) * (8 + 1));
        assert_eq!(mesh.triangle_count(), 4 * 8 * 2);
        assert_bounds(&mesh, (-2.5, -1.0, 0.5), (0.5, 2.0, 3.5));
        for vertex in mesh.vertices() {
            let p = vertex.position;
            let dx = p.x - (-1.0);
            let dy = p.y - 0.5;
            let dz = p.z - 2.0;
            let radius = (dx * dx + dy * dy + dz * dz).sqrt();
            assert!((radius - 1.5).abs() < 1e-4, "vertex not on sphere: {radius}");
        }

        let mut bad = Dot3D::new(Point3::zero(), 1.0);
        bad.segments = 2;
        assert!(matches!(
            bad.to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "segments", .. })
        ));
        assert!(Dot3D::new(Point3::zero(), f64::NAN).to_mesh().is_err());
    }

    #[test]
    fn arrow_mesh_spans_tail_to_tip_along_any_direction() {
        let arrow = Arrow3D::new(Point3::zero(), Point3::new(0.0, 0.0, 2.0))
            .with_radius(0.1)
            .with_head(0.2, 0.5)
            .with_segments(8)
            .with_color(Color::YELLOW);
        assert_eq!(arrow.color(), Color::YELLOW);
        let mesh = arrow.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 3 * 8 + 5);
        assert_eq!(mesh.triangle_count(), 4 * 8);
        assert_bounds(&mesh, (-0.2, -0.2, 0.0), (0.2, 0.2, 2.0));
        assert!(mesh.vertices().iter().any(|v| (v.position.z - 2.0).abs() < 1e-5));

        let horizontal = Arrow3D::new(Point3::zero(), Point3::new(2.0, 0.0, 0.0))
            .with_radius(0.1)
            .with_head(0.2, 0.5)
            .with_segments(6)
            .with_color(Color::RED);
        let mesh = horizontal.to_mesh().unwrap();
        assert_eq!(mesh.triangle_count(), 4 * 6);
        assert_bounds(&mesh, (0.0, -0.2, -0.2), (2.0, 0.2, 0.2));
    }

    #[test]
    fn arrow_rejects_invalid_geometry() {
        assert!(matches!(
            Arrow3D::new(Point3::zero(), Point3::zero()).to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "length", .. })
        ));
        assert!(matches!(
            Arrow3D::new(Point3::zero(), Point3::new(0.0, 0.0, 1.0)).with_head(0.2, 1.0).to_mesh(),
            Err(Enrichment3DError::HeadLongerThanArrow { .. })
        ));
        assert_eq!(
            Arrow3D::new(Point3::zero(), Point3::new(1.0, 0.0, 0.0)).with_radius(0.0).to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "radius", value: 0.0 })
        );
        assert_eq!(
            Arrow3D::new(Point3::new(f64::NAN, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)).to_mesh(),
            Err(Enrichment3DError::NonFinite { field: "start" })
        );
    }

    #[test]
    fn box_mesh_matches_extents_and_validates_size() {
        let box3d = Box3D::new(Point3::new(1.0, 2.0, 3.0), Point3::new(2.0, 4.0, 6.0))
            .with_color(Color::BLUE);
        assert_eq!(box3d.color(), Color::BLUE);
        let mesh = box3d.to_mesh().unwrap();
        assert_eq!(mesh.vertex_count(), 24);
        assert_eq!(mesh.triangle_count(), 12);
        assert_bounds(&mesh, (0.0, 0.0, 0.0), (2.0, 4.0, 6.0));

        assert_eq!(
            Box3D::new(Point3::zero(), Point3::new(1.0, 0.0, 1.0)).to_mesh(),
            Err(Enrichment3DError::InvalidDimension { field: "size.y", value: 0.0 })
        );
        assert_eq!(
            Box3D::new(Point3::zero(), Point3::new(1.0, 1.0, f64::INFINITY)).to_mesh(),
            Err(Enrichment3DError::NonFinite { field: "size" })
        );
    }
}
