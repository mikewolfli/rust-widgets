// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D image item: a textured rectangle in 3D space projected through the CPU
//! geometry path (decision D3: no CPU 3D pixel rasterizer).
//!
//! An [`ImageItem3D`] owns an RGBA pixel buffer and a planar rectangle built
//! either from a centre plus two half-extent axes or from four explicit corner
//! points. [`ImageItem3D::tessellate`] samples the image into a coloured mesh so
//! it renders through the same projection, SVG and GPU rasterization pipeline
//! as every other [`Mesh3D`] item.

use core::fmt;
use rust_widgets::core::Color;

use super::chart3d::Chart3DItem;
use super::geom::{Mat4, Mesh3D, Mesh3DError, Vec3, Vertex3D};

/// Owned RGBA pixel buffer for [`ImageItem3D`].
#[derive(Debug, Clone, PartialEq)]
pub struct Image3D {
    width: usize,
    height: usize,
    pixels: Vec<Color>,
}

impl Image3D {
    /// Creates image data; returns `None` for zero dimensions or a wrong pixel count.
    pub fn new(width: usize, height: usize, pixels: Vec<Color>) -> Option<Self> {
        if width == 0 || height == 0 || pixels.len() != width.checked_mul(height)? {
            return None;
        }
        Some(Self { width, height, pixels })
    }

    /// Image width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Image height in pixels.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Pixel at `(x, y)`, or `None` when out of bounds.
    pub fn pixel(&self, x: usize, y: usize) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.pixels.get(y * self.width + x).copied()
    }

    /// Raw pixels in row-major order.
    pub fn pixels(&self) -> &[Color] {
        &self.pixels
    }

    /// Samples the image with `u`/`v` in `0..=1`, clamped to the image bounds.
    ///
    /// Sampling is nearest-neighbour, matching the 2D [`crate::items::ImageItem`]
    /// CPU path. Non-finite coordinates fall back to the closest edge.
    pub fn sample_uv(&self, u: f64, v: f64) -> Color {
        let clamp_coord = |value: f64, extent: usize| -> usize {
            if !value.is_finite() {
                return 0;
            }
            let max = extent.saturating_sub(1);
            ((value.clamp(0.0, 1.0) * extent as f64).floor() as usize).min(max)
        };
        let x = clamp_coord(u, self.width);
        let y = clamp_coord(v, self.height);
        self.pixel(x, y).unwrap_or(Color::TRANSPARENT)
    }
}

/// Why an [`ImageItem3D`] could not be tessellated.
#[derive(Debug, Clone, PartialEq)]
pub enum ImageItem3DError {
    /// No image data was attached.
    EmptyImage,
    /// A coordinate, axis or corner was NaN or infinite.
    NonFiniteCoordinate {
        /// Which field was rejected.
        field: &'static str,
    },
    /// One or both UV coordinates were non-finite.
    NonFiniteUv,
    /// The requested tessellation grid had a zero or non-finite cell count.
    InvalidResolution {
        /// Requested column count.
        columns: usize,
        /// Requested row count.
        rows: usize,
    },
    /// The generated mesh failed `Mesh3D::new` validation.
    Mesh(Mesh3DError),
}

impl fmt::Display for ImageItem3DError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImage => write!(f, "the 3D image item has no image data"),
            Self::NonFiniteCoordinate { field } => {
                write!(f, "the 3D image {field} contains a non-finite coordinate")
            }
            Self::NonFiniteUv => write!(f, "the 3D image UV coordinates must be finite"),
            Self::InvalidResolution { columns, rows } => {
                write!(f, "the 3D image resolution must be non-zero, got {columns}x{rows}")
            }
            Self::Mesh(error) => write!(f, "the tessellated image mesh is invalid: {error}"),
        }
    }
}

impl core::error::Error for ImageItem3DError {}

const DEFAULT_RESOLUTION: usize = 8;

/// A textured rectangle in 3D model space.
///
/// In the default (rectangle) mode the corners are derived from `center`,
/// `axis_u` and `axis_v`, which are half-extent vectors. Quad mode uses the
/// four explicit corners in perimeter order `p0..p3`; UV coordinates are
/// bilinearly interpolated between corners.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageItem3D {
    name: String,
    visible: bool,
    image: Option<Image3D>,
    center: Vec3,
    axis_u: Vec3,
    axis_v: Vec3,
    uv_min: (f64, f64),
    uv_max: (f64, f64),
    tint: Option<Color>,
    quad_corners: Option<[Vec3; 4]>,
    corner_uvs: Option<[(f64, f64); 4]>,
    resolution: (usize, usize),
    model: Mat4,
}

impl ImageItem3D {
    /// Creates a visible item centred at `center` with half-extent axes
    /// `axis_u` and `axis_v` and full `0..=1` UV coverage.
    pub fn new(
        name: impl Into<String>,
        image: Image3D,
        center: Vec3,
        axis_u: Vec3,
        axis_v: Vec3,
    ) -> Self {
        let (columns, rows) = default_resolution(&image);
        Self {
            name: name.into(),
            visible: true,
            image: Some(image),
            center,
            axis_u,
            axis_v,
            uv_min: (0.0, 0.0),
            uv_max: (1.0, 1.0),
            tint: None,
            quad_corners: None,
            corner_uvs: None,
            resolution: (columns, rows),
            model: Mat4::IDENTITY,
        }
    }

    /// Creates an item with no image data.
    pub fn empty(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            visible: true,
            image: None,
            center: Vec3::ZERO,
            axis_u: Vec3::new(1.0, 0.0, 0.0),
            axis_v: Vec3::new(0.0, 1.0, 0.0),
            uv_min: (0.0, 0.0),
            uv_max: (1.0, 1.0),
            tint: None,
            quad_corners: None,
            corner_uvs: None,
            resolution: (DEFAULT_RESOLUTION, DEFAULT_RESOLUTION),
            model: Mat4::IDENTITY,
        }
    }

    /// Builder helper setting the UV range.
    pub fn with_uv(mut self, u0: f64, v0: f64, u1: f64, v1: f64) -> Self {
        self.set_uv(u0, v0, u1, v1);
        self
    }

    /// Builder helper setting the multiplicative RGB tint.
    pub fn with_tint(mut self, tint: Option<Color>) -> Self {
        self.tint = tint;
        self
    }

    /// Builder helper setting the item model transform.
    pub fn with_model(mut self, model: Mat4) -> Self {
        self.model = model;
        self
    }

    /// Builder helper setting visibility.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Builder helper enabling quad mode with four explicit corners and corner UVs.
    pub fn with_quad(mut self, corners: [Vec3; 4], uvs: [(f64, f64); 4]) -> Self {
        self.quad_corners = Some(corners);
        self.corner_uvs = Some(uvs);
        self
    }

    /// Builder helper setting the tessellation grid `(columns, rows)`.
    pub fn with_resolution(mut self, columns: usize, rows: usize) -> Self {
        if columns > 0 && rows > 0 {
            self.resolution = (columns, rows);
        }
        self
    }

    /// The item name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the item participates in frames.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The attached image, if any.
    pub fn image(&self) -> Option<&Image3D> {
        self.image.as_ref()
    }

    /// Replaces the image.
    pub fn set_image(&mut self, image: Option<Image3D>) {
        self.image = image;
    }

    /// The centre point.
    pub fn center(&self) -> Vec3 {
        self.center
    }

    /// The two half-extent axes.
    pub fn axes(&self) -> (Vec3, Vec3) {
        (self.axis_u, self.axis_v)
    }

    /// Sets the UV range, ordered and clamped into `0..=1`.
    pub fn set_uv(&mut self, u0: f64, v0: f64, u1: f64, v1: f64) {
        if !u0.is_finite() || !v0.is_finite() || !u1.is_finite() || !v1.is_finite() {
            return;
        }
        let (u_min, u_max) = if u0 <= u1 { (u0, u1) } else { (u1, u0) };
        let (v_min, v_max) = if v0 <= v1 { (v0, v1) } else { (v1, v0) };
        self.uv_min = (u_min.clamp(0.0, 1.0), v_min.clamp(0.0, 1.0));
        self.uv_max = (u_max.clamp(0.0, 1.0), v_max.clamp(0.0, 1.0));
    }

    /// The UV range.
    pub fn uv(&self) -> ((f64, f64), (f64, f64)) {
        (self.uv_min, self.uv_max)
    }

    /// The tint colour, if any.
    pub fn tint(&self) -> Option<Color> {
        self.tint
    }

    /// The model transform.
    pub fn model(&self) -> Mat4 {
        self.model
    }

    /// Whether quad mode is active.
    pub fn quad_mode(&self) -> bool {
        self.quad_corners.is_some()
    }

    /// The explicit quad corners when quad mode is active.
    pub fn quad_corners(&self) -> Option<[Vec3; 4]> {
        self.quad_corners
    }

    /// The tessellation grid `(columns, rows)`.
    pub fn resolution(&self) -> (usize, usize) {
        self.resolution
    }

    fn corners(&self) -> Result<([Vec3; 4], [(f64, f64); 4]), ImageItem3DError> {
        if let Some(corners) = self.quad_corners {
            if !corners.iter().all(|corner| corner.is_finite()) {
                return Err(ImageItem3DError::NonFiniteCoordinate { field: "corner" });
            }
            let uvs = self.corner_uvs.unwrap_or([
                (self.uv_min.0, self.uv_max.1),
                (self.uv_max.0, self.uv_max.1),
                (self.uv_max.0, self.uv_min.1),
                (self.uv_min.0, self.uv_min.1),
            ]);
            if !uvs.iter().all(|(u, v)| u.is_finite() && v.is_finite()) {
                return Err(ImageItem3DError::NonFiniteUv);
            }
            return Ok((corners, uvs));
        }
        if !self.center.is_finite() {
            return Err(ImageItem3DError::NonFiniteCoordinate { field: "center" });
        }
        if !self.axis_u.is_finite() {
            return Err(ImageItem3DError::NonFiniteCoordinate { field: "u axis" });
        }
        if !self.axis_v.is_finite() {
            return Err(ImageItem3DError::NonFiniteCoordinate { field: "v axis" });
        }
        let (u, v) = (self.axis_u, self.axis_v);
        let c = self.center;
        let corners = [c.sub(u).sub(v), c.add(u).sub(v), c.add(u).add(v), c.sub(u).add(v)];
        let uvs = [
            (self.uv_min.0, self.uv_max.1),
            (self.uv_max.0, self.uv_max.1),
            (self.uv_max.0, self.uv_min.1),
            (self.uv_min.0, self.uv_min.1),
        ];
        Ok((corners, uvs))
    }

    fn colorize(pixel: Color, tint: Option<Color>) -> Color {
        match tint {
            Some(tint) => Color::rgba(
                ((pixel.r as u16 * tint.r as u16) / 255) as u8,
                ((pixel.g as u16 * tint.g as u16) / 255) as u8,
                ((pixel.b as u16 * tint.b as u16) / 255) as u8,
                pixel.a,
            ),
            None => pixel,
        }
    }

    /// Samples a 3D position and UV coordinate for normalised `(s, t)` in `0..=1`.
    fn sample_point(
        corners: &[Vec3; 4],
        uvs: &[(f64, f64); 4],
        s: f32,
        t: f32,
    ) -> (Vec3, (f64, f64)) {
        let top = corners[0].add(corners[1].sub(corners[0]).scale(s));
        let bottom = corners[3].add(corners[2].sub(corners[3]).scale(s));
        let position = top.add(bottom.sub(top).scale(t));
        let uv_top = (
            uvs[0].0 + (uvs[1].0 - uvs[0].0) * s as f64,
            uvs[0].1 + (uvs[1].1 - uvs[0].1) * s as f64,
        );
        let uv_bottom = (
            uvs[3].0 + (uvs[2].0 - uvs[3].0) * s as f64,
            uvs[3].1 + (uvs[2].1 - uvs[3].1) * s as f64,
        );
        let uv = (
            uv_top.0 + (uv_bottom.0 - uv_top.0) * t as f64,
            uv_top.1 + (uv_bottom.1 - uv_top.1) * t as f64,
        );
        (position, uv)
    }

    /// Tessellates the image into a coloured mesh.
    ///
    /// Each grid vertex samples the image at its interpolated UV coordinate and
    /// applies the item tint. The generated mesh has `2 * columns * rows`
    /// triangles and `(columns + 1) * (rows + 1)` vertices.
    pub fn tessellate(&self) -> Result<Mesh3D, ImageItem3DError> {
        let image = self.image.as_ref().ok_or(ImageItem3DError::EmptyImage)?;
        let (columns, rows) = self.resolution;
        if columns == 0 || rows == 0 {
            return Err(ImageItem3DError::InvalidResolution { columns, rows });
        }
        let (corners, uvs) = self.corners()?;
        let mut vertices = Vec::with_capacity((columns + 1) * (rows + 1));
        for row in 0..=rows {
            let t = row as f32 / rows as f32;
            for column in 0..=columns {
                let s = column as f32 / columns as f32;
                let (position, uv) = Self::sample_point(&corners, &uvs, s, t);
                let pixel = image.sample_uv(uv.0, uv.1);
                vertices.push(Vertex3D::new(position, Self::colorize(pixel, self.tint)));
            }
        }
        let stride = (columns + 1) as u32;
        let mut indices = Vec::with_capacity(columns * rows * 6);
        for row in 0..rows as u32 {
            for column in 0..columns as u32 {
                let top_left = row * stride + column;
                let top_right = top_left + 1;
                let bottom_left = top_left + stride;
                let bottom_right = bottom_left + 1;
                indices.extend_from_slice(&[top_left, top_right, bottom_right]);
                indices.extend_from_slice(&[top_left, bottom_right, bottom_left]);
            }
        }
        Mesh3D::new(vertices, indices).map_err(ImageItem3DError::Mesh)
    }

    /// Converts into a [`Chart3DItem`] carrying the item's model transform.
    pub fn to_chart_item(&self) -> Result<Chart3DItem, ImageItem3DError> {
        let mesh = self.tessellate()?;
        Ok(Chart3DItem::new(self.name.clone(), mesh)
            .with_model(self.model)
            .with_visible(self.visible))
    }
}

fn default_resolution(image: &Image3D) -> (usize, usize) {
    let columns = image.width().clamp(1, DEFAULT_RESOLUTION);
    let rows = image.height().clamp(1, DEFAULT_RESOLUTION);
    (columns, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_image() -> Image3D {
        Image3D::new(
            2,
            2,
            vec![
                Color::rgb(255, 0, 0),
                Color::rgb(0, 255, 0),
                Color::rgb(0, 0, 255),
                Color::rgb(255, 255, 0),
            ],
        )
        .unwrap()
    }

    #[test]
    fn image_data_validates_dimensions_and_samples_uv() {
        assert!(Image3D::new(0, 2, vec![]).is_none());
        assert!(Image3D::new(2, 2, vec![Color::RED; 3]).is_none());
        let image = sample_image();
        assert_eq!(image.width(), 2);
        assert_eq!(image.height(), 2);
        assert_eq!(image.pixel(0, 0), Some(Color::rgb(255, 0, 0)));
        assert_eq!(image.pixel(2, 0), None);
        assert_eq!(image.sample_uv(0.0, 0.0), Color::rgb(255, 0, 0));
        assert_eq!(image.sample_uv(1.0, 0.0), Color::rgb(0, 255, 0));
        assert_eq!(image.sample_uv(0.0, 1.0), Color::rgb(0, 0, 255));
        assert_eq!(image.sample_uv(1.0, 1.0), Color::rgb(255, 255, 0));
        assert_eq!(image.sample_uv(0.5, 0.5), Color::rgb(255, 255, 0));
        assert_eq!(image.sample_uv(f64::NAN, -5.0), Color::rgb(255, 0, 0));
        assert_eq!(image.sample_uv(99.0, 99.0), Color::rgb(255, 255, 0));
    }

    #[test]
    fn rectangle_and_quad_tessellation_produce_the_expected_mesh() {
        let item = ImageItem3D::new(
            "texture",
            sample_image(),
            Vec3::new(0.0, 0.0, -4.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .with_resolution(2, 1)
        .with_tint(Some(Color::rgb(128, 255, 255)));
        let mesh = item.tessellate().unwrap();
        assert_eq!(mesh.vertex_count(), 6);
        assert_eq!(mesh.triangle_count(), 4);
        let vertices = mesh.vertices();
        assert_eq!(vertices[0].position, Vec3::new(-1.0, -1.0, -4.0));
        assert_eq!(vertices[2].position, Vec3::new(1.0, -1.0, -4.0));
        assert_eq!(vertices[3].position, Vec3::new(-1.0, 1.0, -4.0));
        // tint multiplies RGB, alpha stays from the pixel.
        assert_eq!(vertices[0].color, Color::rgba(0, 0, 255, 255));
        assert_eq!(vertices[2].color, Color::rgba(128, 255, 0, 255));
        assert_eq!(vertices[3].color, Color::rgba(128, 0, 0, 255));
        assert_eq!(vertices[5].color, Color::rgba(0, 255, 0, 255));

        let quad = ImageItem3D::new("quad", sample_image(), Vec3::ZERO, Vec3::X, Vec3::Y)
            .with_quad(
                [
                    Vec3::new(0.0, 0.0, -3.0),
                    Vec3::new(1.0, 0.0, -3.0),
                    Vec3::new(1.0, 1.0, -3.0),
                    Vec3::new(0.0, 1.0, -3.0),
                ],
                [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
            )
            .with_resolution(1, 1);
        assert!(quad.quad_mode());
        assert_eq!(quad.quad_corners().unwrap()[2], Vec3::new(1.0, 1.0, -3.0));
        let quad_mesh = quad.tessellate().unwrap();
        assert_eq!(quad_mesh.triangle_count(), 2);
        assert_eq!(quad_mesh.vertices()[0].position, Vec3::new(0.0, 0.0, -3.0));
        assert_eq!(quad_mesh.vertices()[3].position, Vec3::new(1.0, 1.0, -3.0));

        let chart_item =
            item.clone().with_model(Mat4::translation(1.0, 2.0, 3.0)).to_chart_item().unwrap();
        assert_eq!(chart_item.model, Mat4::translation(1.0, 2.0, 3.0));
        assert_eq!(chart_item.mesh.triangle_count(), 4);

        let uv = item.clone().with_uv(0.75, 0.75, 0.25, 0.25).uv();
        assert_eq!(uv, ((0.25, 0.25), (0.75, 0.75)));
        let _ = item.with_tint(None);
    }

    #[test]
    fn degenerate_inputs_report_honest_errors() {
        assert_eq!(ImageItem3D::empty("none").tessellate(), Err(ImageItem3DError::EmptyImage));
        let bad_center = ImageItem3D::new(
            "bad",
            sample_image(),
            Vec3::new(f32::NAN, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
        );
        assert!(matches!(
            bad_center.tessellate(),
            Err(ImageItem3DError::NonFiniteCoordinate { field: "center" })
        ));
        let bad_quad = ImageItem3D::new("q", sample_image(), Vec3::ZERO, Vec3::X, Vec3::Y)
            .with_quad([Vec3::ZERO; 4], [(f64::NAN, 0.0); 4]);
        assert_eq!(bad_quad.tessellate(), Err(ImageItem3DError::NonFiniteUv));
        let bad_quad_pos = ImageItem3D::new("q", sample_image(), Vec3::ZERO, Vec3::X, Vec3::Y)
            .with_quad([Vec3::new(0.0, f32::INFINITY, 0.0); 4], [(0.0, 0.0); 4]);
        assert!(matches!(
            bad_quad_pos.tessellate(),
            Err(ImageItem3DError::NonFiniteCoordinate { field: "corner" })
        ));
        let mut bad_res = ImageItem3D::new("r", sample_image(), Vec3::ZERO, Vec3::X, Vec3::Y);
        bad_res.resolution = (0, 2);
        assert_eq!(
            bad_res.tessellate(),
            Err(ImageItem3DError::InvalidResolution { columns: 0, rows: 2 })
        );
        let zero = ImageItem3D::new("z", sample_image(), Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        let mesh = zero.tessellate().unwrap();
        assert_eq!(mesh.triangle_count(), zero.resolution().0 * zero.resolution().1 * 2);
    }
}
