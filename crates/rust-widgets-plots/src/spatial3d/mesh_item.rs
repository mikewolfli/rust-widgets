// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Arbitrary mesh item built from triangle/quad primitives.

use core::fmt;
use rust_widgets::core::Color;

use super::chart3d::Chart3DItem;
use super::geom::{Mesh3D, Mesh3DError, Vec3, Vertex3D};

/// Why a primitive could not be added to a [`MeshItem3D`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeshItem3DError {
    /// A primitive coordinate was NaN or infinite.
    NonFiniteCoordinate {
        /// Which primitive kind was rejected.
        primitive: &'static str,
    },
    /// Indexing the vertex list with `u32` would overflow.
    TooManyVertices,
}

impl fmt::Display for MeshItem3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteCoordinate { primitive } => {
                write!(f, "{primitive} contains a non-finite coordinate")
            }
            Self::TooManyVertices => write!(f, "mesh item exceeds the u32 vertex limit"),
        }
    }
}

impl core::error::Error for MeshItem3DError {}

/// A directly registered triangle/quad mesh item.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshItem3D {
    name: String,
    vertices: Vec<Vertex3D>,
    indices: Vec<u32>,
}

impl MeshItem3D {
    /// Creates an empty mesh item with the given name.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), vertices: Vec::new(), indices: Vec::new() }
    }

    /// Wraps an existing validated mesh.
    pub fn from_mesh(name: impl Into<String>, mesh: &Mesh3D) -> Self {
        Self {
            name: name.into(),
            vertices: mesh.vertices().to_vec(),
            indices: mesh.indices().to_vec(),
        }
    }

    /// The item name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Number of vertices.
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Whether no primitive has been added.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The vertex list.
    pub fn vertices(&self) -> &[Vertex3D] {
        &self.vertices
    }

    /// The triangle index list.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// Adds a triangle with a shared colour.
    pub fn add_triangle(&mut self, points: [Vec3; 3], color: Color) -> Result<(), MeshItem3DError> {
        if !points.iter().all(|point| point.is_finite()) {
            return Err(MeshItem3DError::NonFiniteCoordinate { primitive: "triangle" });
        }
        let base = self.reserve_vertices(3)?;
        for point in points {
            self.vertices.push(Vertex3D::new(point, color));
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
        Ok(())
    }

    /// Adds a quad as two triangles `(0, 1, 2)` and `(0, 2, 3)`.
    ///
    /// Both triangles share the winding of the supplied corner order, so the
    /// face normal matches the caller's orientation.
    pub fn add_quad(&mut self, points: [Vec3; 4], color: Color) -> Result<(), MeshItem3DError> {
        if !points.iter().all(|point| point.is_finite()) {
            return Err(MeshItem3DError::NonFiniteCoordinate { primitive: "quad" });
        }
        let base = self.reserve_vertices(4)?;
        for point in points {
            self.vertices.push(Vertex3D::new(point, color));
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        Ok(())
    }

    /// Unit normal of triangle `index` (cross of the first two edges).
    ///
    /// Returns `None` when the index is out of bounds or the triangle is degenerate.
    pub fn face_normal(&self, index: usize) -> Option<Vec3> {
        let triangle = self.indices.get(index * 3..index * 3 + 3)?;
        let a = self.vertices.get(triangle[0] as usize)?.position;
        let b = self.vertices.get(triangle[1] as usize)?.position;
        let c = self.vertices.get(triangle[2] as usize)?.position;
        b.sub(a).cross(c.sub(a)).normalized()
    }

    /// Centroid of triangle `index`, or `None` when out of bounds.
    pub fn face_centroid(&self, index: usize) -> Option<Vec3> {
        let triangle = self.indices.get(index * 3..index * 3 + 3)?;
        let a = self.vertices.get(triangle[0] as usize)?.position;
        let b = self.vertices.get(triangle[1] as usize)?.position;
        let c = self.vertices.get(triangle[2] as usize)?.position;
        Some(Vec3::new((a.x + b.x + c.x) / 3.0, (a.y + b.y + c.y) / 3.0, (a.z + b.z + c.z) / 3.0))
    }

    /// Validates and converts to a [`Mesh3D`].
    pub fn to_mesh(&self) -> Result<Mesh3D, Mesh3DError> {
        Mesh3D::new(self.vertices.clone(), self.indices.clone())
    }

    /// Converts to a [`Chart3DItem`] ready for registration on a container.
    pub fn to_chart_item(&self) -> Result<Chart3DItem, Mesh3DError> {
        Ok(Chart3DItem::new(self.name.clone(), self.to_mesh()?))
    }

    fn reserve_vertices(&self, additional: usize) -> Result<u32, MeshItem3DError> {
        let total = self.vertices.len() + additional;
        if total > u32::MAX as usize {
            return Err(MeshItem3DError::TooManyVertices);
        }
        Ok(self.vertices.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial3d::chart3d::Chart3D;
    use rust_widgets::core::Rect;

    #[test]
    fn primitives_register_with_consistent_normals() {
        let mut item = MeshItem3D::new("quad");
        assert!(item.is_empty());
        let color = Color::rgb(10, 20, 30);
        item.add_quad(
            [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            color,
        )
        .expect("finite quad");
        assert_eq!(item.vertex_count(), 4);
        assert_eq!(item.triangle_count(), 2);
        assert_eq!(item.name(), "quad");
        let normal_a = item.face_normal(0).expect("normal a");
        let normal_b = item.face_normal(1).expect("normal b");
        assert_eq!(normal_a, Vec3::Z);
        assert_eq!(normal_b, Vec3::Z);
        assert_eq!(item.face_centroid(0), Some(Vec3::new(2.0 / 3.0, 1.0 / 3.0, 0.0)));
        assert_eq!(item.face_normal(5), None);

        item.add_triangle(
            [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            color,
        )
        .expect("finite triangle");
        assert_eq!(item.triangle_count(), 3);
        assert_eq!(item.face_normal(2), Some(Vec3::new(0.0, 0.0, -1.0)));

        assert_eq!(
            item.add_triangle([Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO,], color),
            Err(MeshItem3DError::NonFiniteCoordinate { primitive: "triangle" })
        );
        assert_eq!(
            item.add_quad(
                [Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::new(f32::INFINITY, 0.0, 0.0)],
                color
            ),
            Err(MeshItem3DError::NonFiniteCoordinate { primitive: "quad" })
        );
    }

    #[test]
    fn mesh_registration_culling_and_empty_meshes() {
        let empty = MeshItem3D::new("empty");
        assert_eq!(empty.to_mesh().map(|mesh| mesh.triangle_count()), Ok(0));
        assert!(empty.face_normal(0).is_none());

        let mut item = MeshItem3D::new("panel");
        item.add_quad(
            [
                Vec3::new(-1.0, -1.0, 0.0),
                Vec3::new(1.0, -1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(-1.0, 1.0, 0.0),
            ],
            Color::GREEN,
        )
        .expect("quad");
        let mut chart = Chart3D::new().with_viewport(Rect::new(0, 0, 100, 100));
        let index = chart.add_item(item.to_chart_item().expect("chart item"));
        assert_eq!(index, 0);
        let frame = chart.render_frame(rust_widgets::core::Size::new(100, 100)).expect("frame");
        assert_eq!(frame.triangles.len(), 2);
        // Culling: hide the item and render again.
        chart.items_mut()[0].visible = false;
        let culled = chart.render_frame(rust_widgets::core::Size::new(100, 100)).expect("frame");
        assert!(culled.triangles.is_empty());
        chart.items_mut()[0].visible = true;
        assert!(chart.remove_item("panel").is_some());
        assert_eq!(chart.item_count(), 0);

        let from_mesh = MeshItem3D::from_mesh("copy", &item.to_mesh().expect("mesh"));
        assert_eq!(from_mesh.triangle_count(), 2);
        assert_eq!(from_mesh.name(), "copy");
    }
}
