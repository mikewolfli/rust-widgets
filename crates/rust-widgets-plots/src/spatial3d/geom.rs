// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Pure 3D geometry used by the `spatial3d` family.
//!
//! # Why this module exists
//!
//! The parent crate owns [`rust_widgets::render::mesh3d`] and
//! [`rust_widgets::render::math3d`] behind the `3d` feature. The plots
//! `spatial3d` feature currently enables only `rust_widgets/gpu`, so those
//! modules are not compiled into the dependency graph. This module mirrors
//! the parent conventions exactly (right-handed eye space, top-left pixel
//! coordinates, depth in `0..=1`, `Mesh3D::new` index validation) so the
//! plot geometry is complete and testable today; when the manifest enables
//! `rust_widgets/3d`, these definitions can be replaced by re-exports with
//! no behaviour change.
//!
//! This is geometry and projection, **not** a CPU rasterizer. Pixels still
//! require a real GPU render path (see [`crate::spatial3d::chart3d`]).

use core::fmt::{self, Formatter};
use rust_widgets::core::{Color, Rect, Size};

/// Default vertical field of view (60 degrees), matching the parent camera.
pub const DEFAULT_FOV_Y: f32 = core::f32::consts::FRAC_PI_3;
/// Default near distance, matching the parent camera.
pub const DEFAULT_NEAR: f32 = 0.1;
/// Default far distance, matching the parent camera.
pub const DEFAULT_FAR: f32 = 1000.0;

const PROJECTION_W_EPSILON: f32 = 1.0e-6;

/// A position or direction in model, world or eye space.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    /// X component.
    pub x: f32,
    /// Y component.
    pub y: f32,
    /// Z component.
    pub z: f32,
}

impl Vec3 {
    /// The zero vector.
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };
    /// The unit vector along +X.
    pub const X: Self = Self { x: 1.0, y: 0.0, z: 0.0 };
    /// The unit vector along +Y.
    pub const Y: Self = Self { x: 0.0, y: 1.0, z: 0.0 };
    /// The unit vector along +Z.
    pub const Z: Self = Self { x: 0.0, y: 0.0, z: 1.0 };

    /// Builds a vector from its three components.
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// Component-wise addition.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    /// Component-wise subtraction.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    /// Scalar multiplication.
    pub fn scale(self, factor: f32) -> Self {
        Self::new(self.x * factor, self.y * factor, self.z * factor)
    }

    /// The dot product.
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// The right-handed cross product.
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    /// The Euclidean length.
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// Whether all components are finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// The unit vector, or `None` for a zero/non-finite vector.
    pub fn normalized(self) -> Option<Self> {
        let length = self.length();
        if !length.is_finite() || length <= f32::EPSILON {
            return None;
        }
        Some(Self::new(self.x / length, self.y / length, self.z / length))
    }
}

impl core::ops::Sub for Vec3 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

/// One mesh vertex: a position and the colour it contributes to its triangles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex3D {
    /// Position in model space.
    pub position: Vec3,
    /// Colour at this vertex.
    pub color: Color,
}

impl Vertex3D {
    /// Builds a vertex from a position and a colour.
    pub const fn new(position: Vec3, color: Color) -> Self {
        Self { position, color }
    }
}

/// Why a [`Mesh3D`] could not be constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mesh3DError {
    /// The index count is not a multiple of three.
    IndexCountNotMultipleOfThree(usize),
    /// An index names a vertex outside the vertex list.
    IndexOutOfRange {
        /// The offending index.
        index: u32,
        /// The number of vertices available.
        vertex_count: usize,
    },
}

impl fmt::Display for Mesh3DError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::IndexCountNotMultipleOfThree(count) => write!(
                f,
                "the index count {count} is not a multiple of three, so the list cannot be read as triangles"
            ),
            Self::IndexOutOfRange { index, vertex_count } => write!(
                f,
                "index {index} is out of range for a mesh with {vertex_count} vertices"
            ),
        }
    }
}

impl core::error::Error for Mesh3DError {}

/// An indexed triangle mesh.
///
/// Every three consecutive indices name one triangle. The constructor validates
/// the index list once, matching the parent `Mesh3D::new` contract.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh3D {
    vertices: Vec<Vertex3D>,
    indices: Vec<u32>,
}

impl Mesh3D {
    /// Builds an indexed triangle mesh after validating every index.
    pub fn new(vertices: Vec<Vertex3D>, indices: Vec<u32>) -> Result<Self, Mesh3DError> {
        if !indices.len().is_multiple_of(3) {
            return Err(Mesh3DError::IndexCountNotMultipleOfThree(indices.len()));
        }
        let vertex_count = vertices.len();
        for &index in &indices {
            if index as usize >= vertex_count {
                return Err(Mesh3DError::IndexOutOfRange { index, vertex_count });
            }
        }
        Ok(Self { vertices, indices })
    }

    /// The mesh vertices in model space.
    pub fn vertices(&self) -> &[Vertex3D] {
        &self.vertices
    }

    /// The triangle index list, three entries per triangle.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    /// How many triangles the mesh has.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// How many vertices the mesh has.
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Builds an axis-aligned cube centred on `center`.
    pub fn cube(center: Vec3, size: f32, face_colors: [Color; 6]) -> Self {
        let half = if size.is_finite() && size > 0.0 { size * 0.5 } else { 0.0 };
        let min = Vec3::new(center.x - half, center.y - half, center.z - half);
        let max = Vec3::new(center.x + half, center.y + half, center.z + half);
        rect_prism_mesh_with_faces(min, max, face_colors)
    }
}

/// Builds a rectangular prism from inclusive bounds with a single base colour
/// and per-face brightness shading so faces stay distinguishable.
pub(crate) fn rect_prism_mesh(min: Vec3, max: Vec3, color: Color) -> Mesh3D {
    let shaded = [
        shade(color, 0.82), // +X
        shade(color, 0.70), // -X
        shade(color, 1.00), // +Y (top)
        shade(color, 0.58), // -Y (bottom)
        shade(color, 0.90), // +Z
        shade(color, 0.74), // -Z
    ];
    rect_prism_mesh_with_faces(min, max, shaded)
}

/// Builds a rectangular prism with explicit `+X,-X,+Y,-Y,+Z,-Z` face colours.
pub(crate) fn rect_prism_mesh_with_faces(min: Vec3, max: Vec3, face_colors: [Color; 6]) -> Mesh3D {
    let (x0, y0, z0) = (min.x, min.y, min.z);
    let (x1, y1, z1) = (max.x, max.y, max.z);
    let faces = [
        [(x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x1, y1, z1)],
        [(x0, y0, z0), (x0, y0, z1), (x0, y1, z1), (x0, y1, z0)],
        [(x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0)],
        [(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)],
        [(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)],
        [(x1, y0, z0), (x0, y0, z0), (x0, y1, z0), (x1, y1, z0)],
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (face, corners) in faces.iter().enumerate() {
        let base = vertices.len() as u32;
        for &(px, py, pz) in corners {
            vertices.push(Vertex3D::new(Vec3::new(px, py, pz), face_colors[face]));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    // The index list was built from the vertex list above, so it is valid by construction.
    Mesh3D { vertices, indices }
}

/// Concatenates several valid meshes into one, shifting each mesh's indices.
///
/// Returns `None` when the combined vertex count overflows `u32`, which is the
/// only way the result can become invalid for [`Mesh3D::new`].
pub(crate) fn merge_meshes(meshes: &[Mesh3D]) -> Option<Mesh3D> {
    let vertex_total =
        meshes.iter().try_fold(0usize, |acc, mesh| acc.checked_add(mesh.vertex_count()))?;
    if vertex_total > u32::MAX as usize {
        return None;
    }
    let index_total =
        meshes.iter().try_fold(0usize, |acc, mesh| acc.checked_add(mesh.indices().len()))?;
    let mut vertices = Vec::with_capacity(vertex_total);
    let mut indices = Vec::with_capacity(index_total);
    for mesh in meshes {
        let base = vertices.len() as u32;
        vertices.extend_from_slice(mesh.vertices());
        for &index in mesh.indices() {
            indices.push(base + index);
        }
    }
    Mesh3D::new(vertices, indices).ok()
}

/// Multiplies a colour's RGB channels by `factor`, preserving alpha.
pub(crate) fn shade(color: Color, factor: f32) -> Color {
    let scale = |channel: u8| {
        if factor.is_finite() {
            (channel as f32 * factor).round().clamp(0.0, 255.0) as u8
        } else {
            channel
        }
    };
    Color::rgba(scale(color.r), scale(color.g), scale(color.b), color.a)
}

/// Which axis a 3D rotation turns about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mat4Axis {
    /// Rotation about the x axis.
    X,
    /// Rotation about the y axis.
    Y,
    /// Rotation about the z axis.
    Z,
}

/// A homogeneous 4x4 matrix stored row-major, matching the parent `math3d` storage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    /// The sixteen coefficients, row-major.
    pub m: [f32; 16],
}

impl Mat4 {
    /// The identity transform.
    pub const IDENTITY: Self = Self {
        m: [
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ],
    };

    /// Rotation by `radians` about `axis`.
    pub fn rotation(axis: Mat4Axis, radians: f32) -> Self {
        let (sin, cos) = radians.sin_cos();
        let mut m = Self::IDENTITY.m;
        match axis {
            Mat4Axis::X => {
                m[5] = cos;
                m[6] = -sin;
                m[9] = sin;
                m[10] = cos;
            }
            Mat4Axis::Y => {
                m[0] = cos;
                m[2] = sin;
                m[8] = -sin;
                m[10] = cos;
            }
            Mat4Axis::Z => {
                m[0] = cos;
                m[1] = -sin;
                m[4] = sin;
                m[5] = cos;
            }
        }
        Self { m }
    }

    /// Translation by `(dx, dy, dz)`.
    pub fn translation(dx: f32, dy: f32, dz: f32) -> Self {
        let mut m = Self::IDENTITY.m;
        m[3] = dx;
        m[7] = dy;
        m[11] = dz;
        Self { m }
    }

    /// A standard right-handed perspective projection.
    pub fn perspective(fov_y: f32, aspect: f32, z_near: f32, z_far: f32) -> Self {
        let (sin, cos) = (fov_y * 0.5).sin_cos();
        let f = if sin.abs() > f32::EPSILON { cos / sin } else { 0.0 };
        let depth = z_near - z_far;
        let mut m = [0.0f32; 16];
        m[0] = f / aspect;
        m[5] = f;
        m[10] = (z_far + z_near) / depth;
        m[11] = (2.0 * z_far * z_near) / depth;
        m[14] = -1.0;
        Self { m }
    }

    /// Composition: `self` first, then `next` (the product `next * self`).
    pub fn then(&self, next: &Self) -> Self {
        let mut out = [0.0f32; 16];
        for row in 0..4 {
            for col in 0..4 {
                let mut sum = 0.0;
                for k in 0..4 {
                    sum += next.m[row * 4 + k] * self.m[k * 4 + col];
                }
                out[row * 4 + col] = sum;
            }
        }
        Self { m: out }
    }

    /// Transforms the homogeneous point `(x, y, z, 1)`.
    pub fn transform_point(&self, x: f32, y: f32, z: f32) -> [f32; 4] {
        let m = &self.m;
        [
            m[0] * x + m[1] * y + m[2] * z + m[3],
            m[4] * x + m[5] * y + m[6] * z + m[7],
            m[8] * x + m[9] * y + m[10] * z + m[11],
            m[12] * x + m[13] * y + m[14] * z + m[15],
        ]
    }
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// A look-at camera with a perspective projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Eye position in world space.
    pub eye: Vec3,
    /// Point the camera looks at.
    pub target: Vec3,
    /// Approximate up direction.
    pub up: Vec3,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    /// Near clip distance.
    pub near: f32,
    /// Far clip distance.
    pub far: f32,
}

impl Camera {
    /// Builds a camera with default field of view and clip planes.
    pub fn new(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        Self { eye, target, up, fov_y: DEFAULT_FOV_Y, near: DEFAULT_NEAR, far: DEFAULT_FAR }
    }

    /// Replaces the vertical field of view in radians.
    pub fn with_field_of_view(mut self, fov_y: f32) -> Self {
        self.fov_y = fov_y;
        self
    }

    /// Replaces the near and far clip distances.
    pub fn with_clip(mut self, near: f32, far: f32) -> Self {
        self.near = near;
        self.far = far;
        self
    }

    /// The world-to-eye view matrix.
    pub fn view(&self) -> Mat4 {
        let Some(forward) = (self.target - self.eye).normalized() else {
            return Mat4::IDENTITY;
        };
        let Some(right) = forward.cross(self.up).normalized() else {
            return Mat4::IDENTITY;
        };
        let up = right.cross(forward);
        Mat4 {
            m: [
                right.x,
                right.y,
                right.z,
                -right.dot(self.eye),
                up.x,
                up.y,
                up.z,
                -up.dot(self.eye),
                -forward.x,
                -forward.y,
                -forward.z,
                forward.dot(self.eye),
                0.0,
                0.0,
                0.0,
                1.0,
            ],
        }
    }

    /// The eye-to-clip perspective matrix for `aspect`.
    pub fn projection(&self, aspect: f32) -> Mat4 {
        let fov =
            if self.fov_y.is_finite() && self.fov_y > 0.0 && self.fov_y < core::f32::consts::PI {
                self.fov_y
            } else {
                DEFAULT_FOV_Y
            };
        let near = if self.near.is_finite() && self.near > 0.0 { self.near } else { DEFAULT_NEAR };
        let far = if self.far.is_finite() && self.far > near { self.far } else { near + 1.0 };
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.0 };
        Mat4::perspective(fov, aspect, near, far)
    }

    /// The composed world-to-clip matrix for `aspect`.
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.view().then(&self.projection(aspect))
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self::new(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y)
    }
}

/// Maps NDC onto `viewport` inside `target`, remapping depth from `-1..=1` to `0..=1`.
pub fn viewport_matrix(viewport: Rect, target: Size) -> Mat4 {
    let width = target.width.max(1) as f32;
    let height = target.height.max(1) as f32;
    let sx = viewport.width as f32 / width;
    let sy = viewport.height as f32 / height;
    let tx = (2.0 * viewport.x as f32 + viewport.width as f32) / width - 1.0;
    let ty = 1.0 - (2.0 * viewport.y as f32 + viewport.height as f32) / height;
    Mat4 {
        m: [
            sx, 0.0, 0.0, tx, //
            0.0, sy, 0.0, ty, //
            0.0, 0.0, 0.5, 0.5, //
            0.0, 0.0, 0.0, 1.0,
        ],
    }
}

/// A projected triangle vertex in surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedVertex {
    /// X position in surface pixels.
    pub x: f32,
    /// Y position in surface pixels, top-left origin.
    pub y: f32,
    /// Normalised depth in `0..=1`; smaller is nearer.
    pub depth: f32,
}

/// A triangle projected to surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedTriangle {
    /// The three vertices, in the mesh's index order.
    pub vertices: [ProjectedVertex; 3],
    /// Flat colour: the mean of the three vertex colours.
    pub color: Color,
}

impl ProjectedTriangle {
    /// Mean depth of the three vertices.
    pub fn depth(&self) -> f32 {
        (self.vertices[0].depth + self.vertices[1].depth + self.vertices[2].depth) / 3.0
    }
}

struct Projector {
    mvp: Mat4,
    width: f32,
    height: f32,
}

impl Projector {
    fn new(model: &Mat4, camera: &Camera, viewport: Rect, target: Size) -> Self {
        let aspect =
            if viewport.height > 0 { viewport.width as f32 / viewport.height as f32 } else { 1.0 };
        let mvp =
            model.then(&camera.view_projection(aspect)).then(&viewport_matrix(viewport, target));
        Self { mvp, width: target.width.max(1) as f32, height: target.height.max(1) as f32 }
    }

    fn project(&self, point: Vec3) -> Option<[f32; 3]> {
        let clip = self.mvp.transform_point(point.x, point.y, point.z);
        let w = clip[3];
        if !w.is_finite() || w <= PROJECTION_W_EPSILON {
            return None;
        }
        let inverse_w = 1.0 / w;
        let ndc_x = clip[0] * inverse_w;
        let ndc_y = clip[1] * inverse_w;
        let depth = clip[2] * inverse_w;
        if !ndc_x.is_finite() || !ndc_y.is_finite() || !depth.is_finite() {
            return None;
        }
        Some([(ndc_x * 0.5 + 0.5) * self.width, (0.5 - ndc_y * 0.5) * self.height, depth])
    }
}

/// Projects one model-space point into surface pixels and normalised depth.
pub fn project_point(
    point: Vec3,
    model: &Mat4,
    camera: &Camera,
    viewport: Rect,
    target: Size,
) -> Option<[f32; 3]> {
    Projector::new(model, camera, viewport, target).project(point)
}

/// Projects every triangle of `mesh` into surface pixels, dropping triangles
/// that have any vertex on or behind the view plane.
pub fn project_mesh(
    mesh: &Mesh3D,
    model: &Mat4,
    camera: &Camera,
    viewport: Rect,
    target: Size,
) -> Vec<ProjectedTriangle> {
    let mut triangles = Vec::new();
    let projector = Projector::new(model, camera, viewport, target);
    for indices in mesh.indices.as_chunks::<3>().0 {
        let a = mesh.vertices[indices[0] as usize];
        let b = mesh.vertices[indices[1] as usize];
        let c = mesh.vertices[indices[2] as usize];
        let (Some(pa), Some(pb), Some(pc)) = (
            projector.project(a.position),
            projector.project(b.position),
            projector.project(c.position),
        ) else {
            continue;
        };
        triangles.push(ProjectedTriangle {
            vertices: [
                ProjectedVertex { x: pa[0], y: pa[1], depth: pa[2] },
                ProjectedVertex { x: pb[0], y: pb[1], depth: pb[2] },
                ProjectedVertex { x: pc[0], y: pc[1], depth: pc[2] },
            ],
            color: mean_color([a.color, b.color, c.color]),
        });
    }
    triangles
}

fn mean_color(colors: [Color; 3]) -> Color {
    let mean = |a: u8, b: u8, c: u8| ((a as u32 + b as u32 + c as u32) / 3) as u8;
    Color::rgba(
        mean(colors[0].r, colors[1].r, colors[2].r),
        mean(colors[0].g, colors[1].g, colors[2].g),
        mean(colors[0].b, colors[1].b, colors[2].b),
        mean(colors[0].a, colors[1].a, colors[2].a),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(a: f32, b: f32) {
        assert!((a - b).abs() < 1.0e-4, "expected {b}, got {a}");
    }

    #[test]
    fn mesh_validates_index_lists() {
        let v = vec![Vertex3D::new(Vec3::ZERO, Color::rgb(1, 2, 3))];
        assert_eq!(
            Mesh3D::new(v.clone(), vec![0, 1]),
            Err(Mesh3DError::IndexCountNotMultipleOfThree(2))
        );
        assert_eq!(
            Mesh3D::new(v, vec![0, 0, 1]),
            Err(Mesh3DError::IndexOutOfRange { index: 1, vertex_count: 1 })
        );
    }

    #[test]
    fn cube_has_twelve_triangles_and_expected_extent() {
        let cube = Mesh3D::cube(Vec3::new(1.0, 2.0, 3.0), 2.0, [Color::rgb(10, 20, 30); 6]);
        assert_eq!(cube.vertex_count(), 24);
        assert_eq!(cube.triangle_count(), 12);
        assert!(cube.vertices().iter().all(|v| {
            (v.position.x - 1.0).abs() <= 1.0 + 1e-6
                && (v.position.y - 2.0).abs() <= 1.0 + 1e-6
                && (v.position.z - 3.0).abs() <= 1.0 + 1e-6
        }));
    }

    #[test]
    fn perspective_projection_puts_origin_at_viewport_center() {
        let camera = Camera::new(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y);
        let target = Size::new(100, 80);
        let viewport = Rect::new(0, 0, 100, 80);
        let projected =
            project_point(Vec3::ZERO, &Mat4::IDENTITY, &camera, viewport, target).unwrap();
        assert_close(projected[0], 50.0);
        assert_close(projected[1], 40.0);
        assert!(projected[2] > 0.0 && projected[2] < 1.0);
    }

    #[test]
    fn a_point_behind_the_eye_is_rejected() {
        let camera = Camera::new(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y);
        let projected = project_point(
            Vec3::new(0.0, 0.0, 10.0),
            &Mat4::IDENTITY,
            &camera,
            Rect::new(0, 0, 100, 100),
            Size::new(100, 100),
        );
        assert!(projected.is_none());
    }

    #[test]
    fn mesh_projection_carries_mean_colour() {
        let mesh = Mesh3D::new(
            vec![
                Vertex3D::new(Vec3::new(-0.5, -0.5, 0.0), Color::rgba(30, 0, 0, 255)),
                Vertex3D::new(Vec3::new(0.5, -0.5, 0.0), Color::rgba(60, 30, 0, 255)),
                Vertex3D::new(Vec3::new(0.0, 0.5, 0.0), Color::rgba(90, 60, 0, 255)),
            ],
            vec![0, 1, 2],
        )
        .unwrap();
        let camera = Camera::new(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y);
        let triangles = project_mesh(
            &mesh,
            &Mat4::IDENTITY,
            &camera,
            Rect::new(0, 0, 100, 100),
            Size::new(100, 100),
        );
        assert_eq!(triangles.len(), 1);
        assert_eq!(triangles[0].color, Color::rgba(60, 30, 0, 255));
    }
}
