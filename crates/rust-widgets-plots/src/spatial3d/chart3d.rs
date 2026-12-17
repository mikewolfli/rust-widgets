// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The 3D chart container: view, lighting, item list and frame loop.
//!
//! # What this container owns — and what it does not
//!
//! [`Chart3D`] owns the scene description (camera, model transform, viewport,
//! lighting and a list of prebuilt mesh items). It **does not** own raw data
//! tables: callers build a [`crate::spatial3d::surface::Surface3D`],
//! [`crate::spatial3d::bars::Bar3D`] or similar and submit the resulting mesh.
//!
//! # Rendering and the GPU tier (decision D3)
//!
//! `spatial3d` enables the parent crate's `gpu` and `3d` features, and this
//! module reads the parent GPU selection through
//! [`rust_widgets::gpu::shared_selection`] / [`rust_widgets::gpu::ladder_for_target`].
//! [`Chart3D::render_frame`] performs geometry projection and frame-loop
//! bookkeeping only. [`Chart3D::rasterize_frame`] draws the combined scene mesh
//! through the parent `wgpu_backend::WgpuRenderer` depth-tested mesh pass and
//! overlays projected scatter points and line segments in 2D. There is still
//! no CPU 3D rasterizer: when the GPU renderer cannot be initialized it returns
//! [`Chart3DRenderError::RasterizerUnavailable`] honestly instead of a blank
//! image.

use super::geom::{project_mesh, shade, Camera, Mat4, Mesh3D, ProjectedTriangle, Vec3};
use super::image_item::{ImageItem3D, ImageItem3DError};
use super::io::BitmapWriter;
use super::lines::{Label3D, Line3D, ProjectedLabel3D, ProjectedLineSegment3D};
use super::scatter::{ProjectedScatterPoint, Scatter3D};
use core::cell::RefCell;
use core::fmt;
use core::ops::Deref;
use rust_widgets::compat::Arc;
use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::gpu::GpuBackendTier;

fn finite_non_negative(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

/// Lighting parameters for a 3D scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lighting3D {
    /// Ambient coefficient applied to every face.
    pub ambient: f32,
    /// Diffuse (Lambert) coefficient.
    pub diffuse: f32,
    /// Specular coefficient used by [`Self::shade_with_view`].
    pub specular: f32,
    /// Direction toward the light in model space.
    pub direction: Vec3,
}

impl Default for Lighting3D {
    fn default() -> Self {
        Self { ambient: 0.20, diffuse: 0.80, specular: 0.10, direction: Vec3::new(0.3, 0.5, 0.8) }
    }
}

impl Lighting3D {
    /// Creates lighting parameters, sanitising negative/non-finite coefficients.
    pub fn new(ambient: f32, diffuse: f32, specular: f32, direction: Vec3) -> Self {
        Self {
            ambient: finite_non_negative(ambient, 0.20),
            diffuse: finite_non_negative(diffuse, 0.80),
            specular: finite_non_negative(specular, 0.10),
            direction,
        }
    }

    fn sanitised_coefficients(&self) -> (f32, f32, f32) {
        (
            finite_non_negative(self.ambient, 0.20),
            finite_non_negative(self.diffuse, 0.80),
            finite_non_negative(self.specular, 0.10),
        )
    }

    /// Lambert intensity in `0.0..=1.5` for a surface normal.
    pub fn intensity(&self, normal: Vec3) -> f32 {
        let (ambient, diffuse, _) = self.sanitised_coefficients();
        let lambert = match (normal.normalized(), self.direction.normalized()) {
            (Some(n), Some(light)) => n.dot(light).max(0.0),
            _ => 0.0,
        };
        (ambient + diffuse * lambert).clamp(0.0, 1.5)
    }

    /// Shades a colour with ambient and diffuse light.
    pub fn shade(&self, color: Color, normal: Vec3) -> Color {
        shade(color, self.intensity(normal))
    }

    /// Shades a colour with ambient, diffuse and view-dependent specular light.
    pub fn shade_with_view(&self, color: Color, normal: Vec3, view_direction: Vec3) -> Color {
        let (ambient, diffuse, specular) = self.sanitised_coefficients();
        let Some(n) = normal.normalized() else {
            return shade(color, ambient.clamp(0.0, 1.5));
        };
        let Some(light) = self.direction.normalized() else {
            return shade(color, ambient.clamp(0.0, 1.5));
        };
        let lambert = n.dot(light).max(0.0);
        let highlight = match (light.add_vector(view_direction)).normalized() {
            Some(half) => n.dot(half).max(0.0).powf(32.0),
            None => 0.0,
        };
        let factor = (ambient + diffuse * lambert + specular * highlight).clamp(0.0, 1.75);
        shade(color, factor)
    }
}

trait Vec3Ext {
    fn add_vector(self, other: Vec3) -> Vec3;
}

impl Vec3Ext for Vec3 {
    fn add_vector(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

/// One prebuilt mesh submitted to a [`Chart3D`].
#[derive(Debug, Clone, PartialEq)]
pub struct Chart3DItem {
    /// Identifying name (also used for removal).
    pub name: String,
    /// Geometry in the item's local space.
    pub mesh: Mesh3D,
    /// Per-item model transform applied before the chart's model transform.
    pub model: Mat4,
    /// Whether the item participates in frames.
    pub visible: bool,
    /// Optional flat colour replacing every triangle's mean vertex colour.
    pub color_override: Option<Color>,
}

impl Chart3DItem {
    /// Creates a visible item with an identity model transform.
    pub fn new(name: impl Into<String>, mesh: Mesh3D) -> Self {
        Self { name: name.into(), mesh, model: Mat4::IDENTITY, visible: true, color_override: None }
    }

    /// Sets the item's model transform.
    pub fn with_model(mut self, model: Mat4) -> Self {
        self.model = model;
        self
    }

    /// Sets visibility.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Sets a flat colour override.
    pub fn with_color_override(mut self, color: Color) -> Self {
        self.color_override = Some(color);
        self
    }
}

/// One scatter item submitted to a [`Chart3D`].
#[derive(Debug, Clone, PartialEq)]
pub struct Chart3DScatterItem {
    /// Identifying name (also used for removal).
    pub name: String,
    /// Point cloud geometry.
    pub scatter: Scatter3D,
    /// Per-item model transform applied before the chart's model transform.
    pub model: Mat4,
    /// Whether the item participates in frames.
    pub visible: bool,
}

impl Chart3DScatterItem {
    /// Creates a visible scatter item with an identity model transform.
    pub fn new(name: impl Into<String>, scatter: Scatter3D) -> Self {
        Self { name: name.into(), scatter, model: Mat4::IDENTITY, visible: true }
    }

    /// Sets the item's model transform.
    pub fn with_model(mut self, model: Mat4) -> Self {
        self.model = model;
        self
    }

    /// Sets visibility.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// One 3D polyline item submitted to a [`Chart3D`].
#[derive(Debug, Clone, PartialEq)]
pub struct Chart3DLineItem {
    /// Identifying name (also used for removal).
    pub name: String,
    /// Polyline geometry.
    pub line: Line3D,
    /// Per-item model transform applied before the chart's model transform.
    pub model: Mat4,
    /// Whether the item participates in frames.
    pub visible: bool,
}

impl Chart3DLineItem {
    /// Creates a visible line item with an identity model transform.
    pub fn new(name: impl Into<String>, line: Line3D) -> Self {
        Self { name: name.into(), line, model: Mat4::IDENTITY, visible: true }
    }

    /// Sets the item's model transform.
    pub fn with_model(mut self, model: Mat4) -> Self {
        self.model = model;
        self
    }

    /// Sets visibility.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// One screen-anchored text label item submitted to a [`Chart3D`].
#[derive(Debug, Clone, PartialEq)]
pub struct Chart3DLabelItem {
    /// Identifying name (also used for removal).
    pub name: String,
    /// Label text and anchoring.
    pub label: Label3D,
    /// Per-item model transform applied before the chart's model transform.
    pub model: Mat4,
    /// Whether the item participates in frames.
    pub visible: bool,
}

impl Chart3DLabelItem {
    /// Creates a visible label item with an identity model transform.
    pub fn new(name: impl Into<String>, label: Label3D) -> Self {
        Self { name: name.into(), label, model: Mat4::IDENTITY, visible: true }
    }

    /// Sets the item's model transform.
    pub fn with_model(mut self, model: Mat4) -> Self {
        self.model = model;
        self
    }

    /// Sets visibility.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// A shared, immutable list of projected frame primitives.
///
/// A cache hit hands each frame the same reference-counted projection instead of copying every
/// vertex, colour and segment. The wrapper dereferences to a slice, so readers keep the same
/// indexing, iteration and length behaviour the previous `Vec` fields had.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectedList<T>(Arc<[T]>);

impl<T> ProjectedList<T> {
    /// Builds a shared list from an owned vector without copying its items.
    pub fn from_vec(values: Vec<T>) -> Self {
        Self(Arc::<[T]>::from(values))
    }

    /// The projected items as a borrowed slice.
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }

    /// Whether both lists share the same backing allocation.
    #[cfg(test)]
    fn shares_storage(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Deref for ProjectedList<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<'a, T> IntoIterator for &'a ProjectedList<T> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Snapshot of one projected frame produced by [`Chart3D::render_frame`].
#[derive(Debug, Clone, PartialEq)]
pub struct Chart3DFrame {
    /// 1-based frame counter for this chart.
    pub frame_index: u64,
    /// Render target size.
    pub target: Size,
    /// Viewport rectangle used for projection.
    pub viewport: Rect,
    /// Camera used for the frame.
    pub camera: Camera,
    /// Chart model transform.
    pub model: Mat4,
    /// Lighting parameters for a renderer.
    pub lighting: Lighting3D,
    /// Clear colour.
    pub background: Color,
    /// Projected triangles of all visible items.
    pub triangles: ProjectedList<ProjectedTriangle>,
    /// Projected scatter points of all visible scatter items.
    pub scatter_points: ProjectedList<ProjectedScatterPoint>,
    /// Projected line segments of all visible line items.
    pub line_segments: ProjectedList<ProjectedLineSegment3D>,
    /// Projected labels of all visible label items.
    pub labels: ProjectedList<ProjectedLabel3D>,
    /// Parent GPU tier observed through `rust_widgets::gpu::shared_selection`.
    pub gpu_tier: Option<GpuBackendTier>,
    /// Always `false`: this crate performs projection, not pixel rasterization.
    pub rasterized: bool,
}

/// The parent GPU selection status as observed by [`Chart3D`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuStatus3D {
    /// A selection has been published by the parent GPU manager.
    Selected {
        /// Backend ladder tier of the selected adapter.
        tier: GpuBackendTier,
        /// Whether the tier is below primary.
        degraded: bool,
    },
    /// No process-wide selection exists yet; the host must select an adapter
    /// through the parent GPU manager before a GPU render path can be used.
    NoSelection,
}

/// Why a 3D chart could not render or rasterize a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chart3DRenderError {
    /// The render target had a zero dimension.
    InvalidTarget {
        /// Target width.
        width: u32,
        /// Target height.
        height: u32,
    },
    /// The chart viewport had a zero dimension.
    InvalidViewport {
        /// Viewport width.
        width: u32,
        /// Viewport height.
        height: u32,
    },
    /// Pixels cannot be produced through the GPU path and no CPU 3D rasterizer
    /// exists (decision D3). The parent `gpu` feature is enabled, but the GPU
    /// renderer could not be initialized on this host.
    RasterizerUnavailable {
        /// The parent GPU tier if one was selected, otherwise `None`.
        tier: Option<GpuBackendTier>,
    },
    /// The GPU mesh pass was initialized but failed to render or read back.
    GpuRenderFailed {
        /// Underlying renderer error text.
        message: String,
    },
}

impl fmt::Display for Chart3DRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTarget { width, height } => {
                write!(f, "render target must be non-zero, got {width}x{height}")
            }
            Self::InvalidViewport { width, height } => {
                write!(f, "viewport must be non-zero, got {width}x{height}")
            }
            Self::RasterizerUnavailable { tier } => match tier {
                Some(tier) => write!(
                    f,
                    "a GPU tier is selected ({}) but the GPU rasterizer could not be initialized and this crate has no CPU 3D rasterizer",
                    tier.label()
                ),
                None => write!(
                    f,
                    "no usable GPU adapter could be initialized and this crate has no CPU 3D rasterizer"
                ),
            },
            Self::GpuRenderFailed { message } => {
                write!(f, "the GPU 3D rasterizer failed: {message}")
            }
        }
    }
}

impl core::error::Error for Chart3DRenderError {}

/// The three ladder tiers available on this target, best first.
pub fn backend_ladder_tiers() -> Vec<GpuBackendTier> {
    rust_widgets::gpu::ladder_for_target().iter().map(|(tier, _)| *tier).collect()
}

/// The scene inputs that decide a projected frame's geometry.
///
/// Anything that changes a projected vertex, colour, or screen position belongs
/// in this key; the item revision is bumped by every mutation entry point so
/// editing a mesh, transform, colour override or visibility invalidates it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ProjectionKey {
    camera: Camera,
    model: Mat4,
    viewport: Rect,
    target: Size,
    lighting: Lighting3D,
    revision: u64,
}

/// Projected geometry cached for one [`ProjectionKey`].
#[derive(Debug, Clone, PartialEq)]
struct ProjectionCache {
    key: ProjectionKey,
    triangles: ProjectedList<ProjectedTriangle>,
    scatter_points: ProjectedList<ProjectedScatterPoint>,
    line_segments: ProjectedList<ProjectedLineSegment3D>,
    labels: ProjectedList<ProjectedLabel3D>,
}

/// 3D chart container: view, lighting, render loop and item list.
///
/// The container holds no raw datasets; items own their already-built meshes.
#[derive(Debug, Clone, PartialEq)]
pub struct Chart3D {
    camera: Camera,
    model: Mat4,
    viewport: Rect,
    lighting: Lighting3D,
    background: Color,
    items: Vec<Chart3DItem>,
    scatters: Vec<Chart3DScatterItem>,
    lines: Vec<Chart3DLineItem>,
    labels: Vec<Chart3DLabelItem>,
    frame_count: u64,
    /// Bumped by every item-list mutation so the projection cache invalidates.
    revision: u64,
    /// The last projected frame geometry, reused while the scene is unchanged.
    projection_cache: RefCell<Option<ProjectionCache>>,
}

impl Default for Chart3D {
    fn default() -> Self {
        Self {
            camera: Camera::new(Vec3::new(4.0, 3.0, 6.0), Vec3::ZERO, Vec3::Y),
            model: Mat4::IDENTITY,
            viewport: Rect::new(0, 0, 640, 480),
            lighting: Lighting3D::default(),
            background: Color::rgb(16, 18, 24),
            items: Vec::new(),
            scatters: Vec::new(),
            lines: Vec::new(),
            labels: Vec::new(),
            frame_count: 0,
            revision: 0,
            projection_cache: RefCell::new(None),
        }
    }
}

impl Chart3D {
    /// Creates a chart with a default orbit camera, 640x480 viewport and dark
    /// background.
    pub fn new() -> Self {
        Self::default()
    }

    /// The active camera.
    pub fn camera(&self) -> Camera {
        self.camera
    }

    /// Replaces the camera.
    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }

    /// Builder form of [`Self::set_camera`].
    pub fn with_camera(mut self, camera: Camera) -> Self {
        self.camera = camera;
        self
    }

    /// The chart model transform.
    pub fn model(&self) -> Mat4 {
        self.model
    }

    /// Replaces the chart model transform.
    pub fn set_model(&mut self, model: Mat4) {
        self.model = model;
    }

    /// Builder form of [`Self::set_model`].
    pub fn with_model(mut self, model: Mat4) -> Self {
        self.model = model;
        self
    }

    /// The viewport rectangle.
    pub fn viewport(&self) -> Rect {
        self.viewport
    }

    /// Replaces the viewport rectangle.
    pub fn set_viewport(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }

    /// Builder form of [`Self::set_viewport`].
    pub fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = viewport;
        self
    }

    /// The lighting parameters.
    pub fn lighting(&self) -> Lighting3D {
        self.lighting
    }

    /// Replaces the lighting parameters.
    pub fn set_lighting(&mut self, lighting: Lighting3D) {
        self.lighting = lighting;
    }

    /// Builder form of [`Self::set_lighting`].
    pub fn with_lighting(mut self, lighting: Lighting3D) -> Self {
        self.lighting = lighting;
        self
    }

    /// The background clear colour.
    pub fn background(&self) -> Color {
        self.background
    }

    /// Replaces the background clear colour.
    pub fn set_background(&mut self, background: Color) {
        self.background = background;
    }

    /// Builder form of [`Self::set_background`].
    pub fn with_background(mut self, background: Color) -> Self {
        self.background = background;
        self
    }

    /// The world-to-eye view matrix of the active camera.
    pub fn view(&self) -> Mat4 {
        self.camera.view()
    }

    /// The eye-to-clip projection matrix for the viewport aspect ratio.
    pub fn projection(&self) -> Mat4 {
        let aspect = if self.viewport.height == 0 {
            1.0
        } else {
            self.viewport.width as f32 / self.viewport.height as f32
        };
        self.camera.projection(aspect)
    }

    /// The composed view-projection matrix.
    pub fn view_projection(&self) -> Mat4 {
        self.camera.view_projection(if self.viewport.height == 0 {
            1.0
        } else {
            self.viewport.width as f32 / self.viewport.height as f32
        })
    }

    /// Appends a mesh item with an identity model transform, returning its index.
    pub fn add_mesh(&mut self, name: impl Into<String>, mesh: Mesh3D) -> usize {
        self.add_item(Chart3DItem::new(name, mesh))
    }

    /// Appends an item, returning its index in the item list.
    pub fn add_item(&mut self, item: Chart3DItem) -> usize {
        let index = self.items.len();
        self.items.push(item);
        self.revision = self.revision.wrapping_add(1);
        index
    }

    /// Removes the first item with `name`.
    pub fn remove_item(&mut self, name: &str) -> Option<Chart3DItem> {
        let index = self.items.iter().position(|item| item.name == name)?;
        self.revision = self.revision.wrapping_add(1);
        Some(self.items.remove(index))
    }

    /// Removes every item.
    pub fn clear_items(&mut self) {
        self.items.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    /// All items in draw order.
    pub fn items(&self) -> &[Chart3DItem] {
        &self.items
    }

    /// Mutable access to all items.
    ///
    /// Returning the slice means the caller may mutate any field, so the
    /// projection revision is bumped eagerly before handing it out.
    pub fn items_mut(&mut self) -> &mut [Chart3DItem] {
        self.revision = self.revision.wrapping_add(1);
        &mut self.items
    }

    /// Number of registered items.
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// Appends a scatter item, returning its index in the scatter list.
    pub fn add_scatter(&mut self, name: impl Into<String>, scatter: Scatter3D) -> usize {
        let index = self.scatters.len();
        self.scatters.push(Chart3DScatterItem::new(name, scatter));
        self.revision = self.revision.wrapping_add(1);
        index
    }

    /// Appends a prepared scatter item, returning its index.
    pub fn add_scatter_item(&mut self, item: Chart3DScatterItem) -> usize {
        let index = self.scatters.len();
        self.scatters.push(item);
        self.revision = self.revision.wrapping_add(1);
        index
    }

    /// Removes the first scatter item with `name`.
    pub fn remove_scatter(&mut self, name: &str) -> Option<Chart3DScatterItem> {
        let index = self.scatters.iter().position(|item| item.name == name)?;
        self.revision = self.revision.wrapping_add(1);
        Some(self.scatters.remove(index))
    }

    /// All scatter items in draw order.
    pub fn scatter_items(&self) -> &[Chart3DScatterItem] {
        &self.scatters
    }

    /// Mutable access to all scatter items.
    pub fn scatter_items_mut(&mut self) -> &mut [Chart3DScatterItem] {
        self.revision = self.revision.wrapping_add(1);
        &mut self.scatters
    }

    /// Number of registered scatter items.
    pub fn scatter_count(&self) -> usize {
        self.scatters.len()
    }

    /// Registers a tessellated [`ImageItem3D`], returning its item index.
    pub fn add_image(&mut self, image: &ImageItem3D) -> Result<usize, ImageItem3DError> {
        let item = image.to_chart_item()?;
        Ok(self.add_item(item))
    }

    /// Appends a line item with an identity model transform, returning its index.
    pub fn add_line(&mut self, name: impl Into<String>, line: Line3D) -> usize {
        self.add_line_item(Chart3DLineItem::new(name, line))
    }

    /// Appends a prepared line item, returning its index.
    pub fn add_line_item(&mut self, item: Chart3DLineItem) -> usize {
        let index = self.lines.len();
        self.lines.push(item);
        self.revision = self.revision.wrapping_add(1);
        index
    }

    /// Removes the first line item with `name`.
    pub fn remove_line(&mut self, name: &str) -> Option<Chart3DLineItem> {
        let index = self.lines.iter().position(|item| item.name == name)?;
        self.revision = self.revision.wrapping_add(1);
        Some(self.lines.remove(index))
    }

    /// All line items in draw order.
    pub fn lines(&self) -> &[Chart3DLineItem] {
        &self.lines
    }

    /// Mutable access to all line items.
    pub fn lines_mut(&mut self) -> &mut [Chart3DLineItem] {
        self.revision = self.revision.wrapping_add(1);
        &mut self.lines
    }

    /// Number of registered line items.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Appends a label item with an identity model transform, returning its index.
    pub fn add_label(&mut self, name: impl Into<String>, label: Label3D) -> usize {
        self.add_label_item(Chart3DLabelItem::new(name, label))
    }

    /// Appends a prepared label item, returning its index.
    pub fn add_label_item(&mut self, item: Chart3DLabelItem) -> usize {
        let index = self.labels.len();
        self.labels.push(item);
        self.revision = self.revision.wrapping_add(1);
        index
    }

    /// Removes the first label item with `name`.
    pub fn remove_label(&mut self, name: &str) -> Option<Chart3DLabelItem> {
        let index = self.labels.iter().position(|item| item.name == name)?;
        self.revision = self.revision.wrapping_add(1);
        Some(self.labels.remove(index))
    }

    /// All label items in draw order.
    pub fn labels(&self) -> &[Chart3DLabelItem] {
        &self.labels
    }

    /// Mutable access to all label items.
    pub fn labels_mut(&mut self) -> &mut [Chart3DLabelItem] {
        self.revision = self.revision.wrapping_add(1);
        &mut self.labels
    }

    /// Number of registered label items.
    pub fn label_count(&self) -> usize {
        self.labels.len()
    }

    /// Number of frames produced by [`Self::render_frame`].
    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }

    /// The parent GPU selection status.
    pub fn gpu_status(&self) -> GpuStatus3D {
        match rust_widgets::gpu::shared_selection() {
            Some(selection) => {
                GpuStatus3D::Selected { tier: selection.tier, degraded: selection.is_degraded() }
            }
            None => GpuStatus3D::NoSelection,
        }
    }

    /// The selected parent GPU tier, or `None` when nothing has been selected.
    pub fn gpu_tier(&self) -> Option<GpuBackendTier> {
        rust_widgets::gpu::shared_selection().map(|selection| selection.tier)
    }

    fn validate_sizes(&self, target: Size) -> Result<(), Chart3DRenderError> {
        if target.width == 0 || target.height == 0 {
            return Err(Chart3DRenderError::InvalidTarget {
                width: target.width,
                height: target.height,
            });
        }
        if self.viewport.width == 0 || self.viewport.height == 0 {
            return Err(Chart3DRenderError::InvalidViewport {
                width: self.viewport.width,
                height: self.viewport.height,
            });
        }
        Ok(())
    }

    /// Advances the frame loop and projects every visible item into a frame.
    ///
    /// This performs geometry projection and frame bookkeeping. It deliberately
    /// reports `rasterized: false`; use [`Self::rasterize_frame`] for pixels.
    pub fn render_frame(&mut self, target: Size) -> Result<Chart3DFrame, Chart3DRenderError> {
        self.validate_sizes(target)?;
        self.frame_count = self.frame_count.saturating_add(1);
        self.build_frame(target, self.frame_count)
    }

    fn build_frame(
        &self,
        target: Size,
        frame_index: u64,
    ) -> Result<Chart3DFrame, Chart3DRenderError> {
        self.validate_sizes(target)?;

        let key = ProjectionKey {
            camera: self.camera,
            model: self.model,
            viewport: self.viewport,
            target,
            lighting: self.lighting,
            revision: self.revision,
        };
        let cached = {
            let cache = self.projection_cache.borrow();
            cache.as_ref().filter(|cached| cached.key == key).map(|cached| {
                (
                    cached.triangles.clone(),
                    cached.scatter_points.clone(),
                    cached.line_segments.clone(),
                    cached.labels.clone(),
                )
            })
        };
        if let Some((triangles, scatter_points, line_segments, labels)) = cached {
            return Ok(Chart3DFrame {
                frame_index,
                target,
                viewport: self.viewport,
                camera: self.camera,
                model: self.model,
                lighting: self.lighting,
                background: self.background,
                triangles,
                scatter_points,
                line_segments,
                labels,
                gpu_tier: self.gpu_tier(),
                rasterized: false,
            });
        }

        let mut triangles = Vec::new();
        for item in &self.items {
            if !item.visible {
                continue;
            }
            let model = item.model.then(&self.model);
            let mut projected =
                project_mesh(&item.mesh, &model, &self.camera, self.viewport, target);
            if let Some(color) = item.color_override {
                for triangle in &mut projected {
                    triangle.color = color;
                }
            }
            triangles.extend(projected);
        }

        let mut scatter_points = Vec::new();
        for item in &self.scatters {
            if !item.visible {
                continue;
            }
            let model = item.model.then(&self.model);
            scatter_points.extend(item.scatter.project(
                &model,
                &self.camera,
                self.viewport,
                target,
            ));
        }

        let mut line_segments = Vec::new();
        for item in &self.lines {
            if !item.visible {
                continue;
            }
            let model = item.model.then(&self.model);
            line_segments.extend(item.line.projected_segment_details(
                &model,
                &self.camera,
                self.viewport,
                target,
            ));
        }

        let mut labels = Vec::new();
        for item in &self.labels {
            if !item.visible {
                continue;
            }
            let model = item.model.then(&self.model);
            if let Some(label) = item.label.project(&model, &self.camera, self.viewport, target) {
                labels.push(label);
            }
        }

        let triangles = ProjectedList::from_vec(triangles);
        let scatter_points = ProjectedList::from_vec(scatter_points);
        let line_segments = ProjectedList::from_vec(line_segments);
        let labels = ProjectedList::from_vec(labels);
        *self.projection_cache.borrow_mut() = Some(ProjectionCache {
            key,
            triangles: triangles.clone(),
            scatter_points: scatter_points.clone(),
            line_segments: line_segments.clone(),
            labels: labels.clone(),
        });
        Ok(Chart3DFrame {
            frame_index,
            target,
            viewport: self.viewport,
            camera: self.camera,
            model: self.model,
            lighting: self.lighting,
            background: self.background,
            triangles,
            scatter_points,
            line_segments,
            labels,
            gpu_tier: self.gpu_tier(),
            rasterized: false,
        })
    }

    /// Rasterizes the current scene into a bitmap through the parent crate's
    /// wgpu mesh pipeline.
    ///
    /// The scene's projected frame is built without advancing the frame loop
    /// counter, then the parent `wgpu_backend::WgpuRenderer` draws the combined
    /// mesh with depth testing. Scatter points and line segments are overlaid
    /// in 2D; labels stay in the projected frame for the caller's text renderer.
    /// When no GPU adapter can be initialized this returns
    /// [`Chart3DRenderError::RasterizerUnavailable`] honestly — there is still
    /// no CPU 3D rasterizer.
    pub fn rasterize_frame(&mut self, target: Size) -> Result<BitmapWriter, Chart3DRenderError> {
        let frame = self.build_frame(target, self.frame_count)?;
        super::gpu_raster::rasterize(self, &frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube_mesh() -> Mesh3D {
        Mesh3D::cube(Vec3::ZERO, 2.0, [Color::RED; 6])
    }

    fn assert_close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "expected {b}, got {a}");
    }

    #[test]
    fn chart3d_smoke_projects_items_and_defers_rasterization() {
        let mut chart = Chart3D::new()
            .with_viewport(Rect::new(0, 0, 200, 150))
            .with_background(Color::rgb(5, 6, 7))
            .with_lighting(Lighting3D::new(0.4, 0.5, 0.2, Vec3::Y));
        assert_eq!(chart.background(), Color::rgb(5, 6, 7));
        assert_eq!(chart.lighting().ambient, 0.4);
        assert_eq!(chart.model(), Mat4::IDENTITY);
        assert_eq!(chart.view(), chart.camera().view());
        assert_eq!(chart.projection(), chart.camera().projection(200.0 / 150.0));
        assert_eq!(chart.view_projection(), chart.camera().view_projection(200.0 / 150.0));

        let index = chart.add_mesh("cube", cube_mesh());
        assert_eq!(index, 0);
        assert_eq!(chart.item_count(), 1);
        assert_eq!(chart.items()[0].name, "cube");
        assert_eq!(chart.frame_count(), 0);

        let target = Size::new(200, 150);
        let frame = chart.render_frame(target).unwrap();
        assert_eq!(frame.frame_index, 1);
        assert_eq!(frame.target, target);
        assert_eq!(frame.viewport, Rect::new(0, 0, 200, 150));
        assert_eq!(frame.lighting, chart.lighting());
        assert_eq!(frame.background, Color::rgb(5, 6, 7));
        assert_eq!(frame.triangles.len(), 12);
        assert!(!frame.rasterized);
        assert_eq!(frame.gpu_tier, chart.gpu_tier());
        for triangle in &frame.triangles {
            for vertex in triangle.vertices {
                assert!(vertex.x >= -1.0 && vertex.x <= 201.0);
                assert!(vertex.y >= -1.0 && vertex.y <= 151.0);
                assert!(vertex.depth >= 0.0 && vertex.depth <= 1.0);
            }
        }

        let second = chart.render_frame(target).unwrap();
        assert_eq!(second.frame_index, 2);
        assert_eq!(chart.frame_count(), 2);

        let frames_before = chart.frame_count();
        match chart.rasterize_frame(target) {
            Ok(bitmap) => {
                assert_eq!(bitmap.dimensions(), (200, 150));
                assert_eq!(bitmap.pixels().len(), 200 * 150 * 4);
            }
            Err(error @ Chart3DRenderError::RasterizerUnavailable { tier }) => {
                assert_eq!(tier, chart.gpu_tier());
                assert!(error.to_string().contains("rasterizer"));
            }
            Err(error @ Chart3DRenderError::GpuRenderFailed { .. }) => {
                assert!(error.to_string().contains("rasterizer"));
            }
            Err(other) => panic!("unexpected rasterize error: {other:?}"),
        }
        assert_eq!(chart.frame_count(), frames_before, "rasterize does not advance frames");

        assert_eq!(
            chart.render_frame(Size::new(0, 10)),
            Err(Chart3DRenderError::InvalidTarget { width: 0, height: 10 })
        );
        assert_eq!(
            chart.rasterize_frame(Size::new(10, 0)),
            Err(Chart3DRenderError::InvalidTarget { width: 10, height: 0 })
        );
        let mut zero_viewport = Chart3D::new().with_viewport(Rect::new(0, 0, 0, 10));
        assert_eq!(
            zero_viewport.render_frame(Size::new(10, 10)),
            Err(Chart3DRenderError::InvalidViewport { width: 0, height: 10 })
        );
    }

    #[test]
    fn line_label_and_image_items_project_into_frames_and_rasterize() {
        use super::super::image_item::Image3D;
        use super::super::lines::{Label3D, Line3D};
        use crate::base::Point3;

        let mut chart = Chart3D::new().with_viewport(Rect::new(0, 0, 120, 90));
        let line = Line3D::new(vec![Point3::new(-1.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)])
            .with_color(Color::GREEN)
            .with_width(2.0);
        assert_eq!(chart.add_line("axis", line), 0);
        assert_eq!(chart.line_count(), 1);
        let label = Label3D::new("origin", Point3::zero());
        assert_eq!(chart.add_label("origin-label", label), 0);
        assert_eq!(chart.label_count(), 1);
        let image =
            Image3D::new(2, 2, vec![Color::RED, Color::GREEN, Color::BLUE, Color::WHITE]).unwrap();
        let item = super::super::image_item::ImageItem3D::new(
            "texture",
            image,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.5, 0.0, 0.0),
            Vec3::new(0.0, 0.5, 0.0),
        )
        .with_resolution(2, 2);
        assert_eq!(chart.add_image(&item).unwrap(), 0);
        assert_eq!(chart.item_count(), 1);

        let frame = chart.render_frame(Size::new(120, 90)).unwrap();
        assert!(!frame.line_segments.is_empty());
        assert!(frame.line_segments.iter().all(|segment| segment.color == Color::GREEN));
        assert!(frame.line_segments.iter().all(|segment| (segment.width - 2.0).abs() < 1e-6));
        assert_eq!(frame.labels.len(), 1);
        assert_eq!(frame.labels[0].text, "origin");
        assert_eq!(frame.triangles.len(), 2 * 2 * 2);

        let removed_line = chart.remove_line("axis").expect("line exists");
        assert_eq!(removed_line.name, "axis");
        assert!(chart.remove_line("missing").is_none());
        let removed_label = chart.remove_label("origin-label").expect("label exists");
        assert_eq!(removed_label.name, "origin-label");
        assert!(chart.remove_label("missing").is_none());
        assert_eq!(chart.lines().len(), 0);
        assert_eq!(chart.labels().len(), 0);
        chart.lines_mut();
        chart.labels_mut();

        let empty_image = super::super::image_item::ImageItem3D::empty("none");
        assert!(chart.add_image(&empty_image).is_err());
    }

    #[test]
    fn chart3d_items_handle_visibility_override_transform_and_removal() {
        let mut chart = Chart3D::new().with_viewport(Rect::new(0, 0, 100, 100));
        let hidden = Chart3DItem::new("hidden", cube_mesh()).with_visible(false);
        chart.add_item(hidden);
        let visible = Chart3DItem::new("visible", cube_mesh())
            .with_model(Mat4::translation(1.0, 0.0, 0.0))
            .with_color_override(Color::GREEN);
        chart.add_item(visible);
        assert_eq!(chart.item_count(), 2);

        let frame = chart.render_frame(Size::new(100, 100)).unwrap();
        assert_eq!(frame.triangles.len(), 12);
        assert!(frame.triangles.iter().all(|t| t.color == Color::GREEN));

        chart.items_mut()[0].visible = true;
        let frame = chart.render_frame(Size::new(100, 100)).unwrap();
        assert_eq!(frame.triangles.len(), 24);

        let removed = chart.remove_item("visible").expect("item exists");
        assert_eq!(removed.name, "visible");
        assert!(chart.remove_item("missing").is_none());
        assert_eq!(chart.item_count(), 1);
        chart.clear_items();
        assert_eq!(chart.item_count(), 0);
        let empty = chart.render_frame(Size::new(100, 100)).unwrap();
        assert!(empty.triangles.is_empty());
    }

    #[test]
    fn lighting_shading_and_gpu_tier_reporting() {
        let lighting = Lighting3D::default();
        let aligned = lighting.shade(Color::rgb(100, 100, 100), Vec3::new(0.3, 0.5, 0.8));
        let opposite = lighting.shade(Color::rgb(100, 100, 100), Vec3::new(-0.3, -0.5, -0.8));
        assert!(aligned.r > opposite.r);
        assert_close(lighting.intensity(Vec3::ZERO), 0.20);
        assert_eq!(lighting.shade(Color::WHITE, Vec3::ZERO), shade(Color::WHITE, 0.20));

        let no_spec = Lighting3D::new(0.2, 0.4, 0.0, Vec3::Z);
        let with_spec = Lighting3D::new(0.2, 0.4, 1.0, Vec3::Z);
        let normal = Vec3::Z;
        let view = Vec3::Z;
        assert!(
            with_spec.shade_with_view(Color::rgb(100, 100, 100), normal, view).r
                > no_spec.shade_with_view(Color::rgb(100, 100, 100), normal, view).r
        );
        assert_eq!(
            Lighting3D::new(f32::NAN, -1.0, f32::INFINITY, Vec3::Z),
            Lighting3D::new(0.20, 0.80, 0.10, Vec3::Z)
        );

        let chart = Chart3D::new();
        match chart.gpu_status() {
            GpuStatus3D::Selected { tier, degraded } => {
                assert_eq!(Some(tier), chart.gpu_tier());
                assert_eq!(degraded, tier.is_degraded());
            }
            GpuStatus3D::NoSelection => assert_eq!(chart.gpu_tier(), None),
        }
        let tiers = backend_ladder_tiers();
        assert!(!tiers.is_empty());
        assert_eq!(tiers[0], GpuBackendTier::Primary);
        assert!(!GpuBackendTier::Primary.is_degraded());
        assert!(GpuBackendTier::Software.is_degraded());
    }

    #[test]
    fn repeated_frames_share_the_cached_projection_storage() {
        let mut chart = Chart3D::new().with_viewport(Rect::new(0, 0, 100, 100));
        chart.add_mesh("cube", cube_mesh());
        let target = Size::new(100, 100);

        let first = chart.render_frame(target).unwrap();
        let second = chart.render_frame(target).unwrap();
        assert_eq!(second.frame_index, 2);
        assert!(first.triangles.shares_storage(&second.triangles));
        assert!(first.scatter_points.shares_storage(&second.scatter_points));
        assert!(first.line_segments.shares_storage(&second.line_segments));
        assert!(first.labels.shares_storage(&second.labels));
        assert_eq!(first.triangles.as_slice(), second.triangles.as_slice());

        chart.items_mut()[0].visible = false;
        let rebuilt = chart.render_frame(target).unwrap();
        assert!(!first.triangles.shares_storage(&rebuilt.triangles));
        assert!(rebuilt.triangles.is_empty(), "a hidden item projects no triangles");
    }
}
