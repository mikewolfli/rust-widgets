// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D polylines and screen-anchored labels.
//!
//! Projection uses the same camera/view/viewport pipeline as
//! [`crate::spatial3d::geom`] (which mirrors the parent `render::mesh3d`
//! contract): right-handed eye space, top-left pixel origin, depth in
//! `0..=1`, and `None` for any point on or behind the view plane.

use super::geom::{project_point, Camera, Mat4, Vec3};
use crate::base::Point3;
use rust_widgets::core::{Color, Rect, Size};

fn to_vec3(point: Point3) -> Vec3 {
    Vec3::new(point.x as f32, point.y as f32, point.z as f32)
}

/// A polyline in 3D model space.
#[derive(Debug, Clone, PartialEq)]
pub struct Line3D {
    /// Ordered vertices of the polyline.
    pub points: Vec<Point3>,
    /// Stroke colour.
    pub color: Color,
    /// Stroke width in logical pixels (used by the drawing backend).
    pub width: f32,
    /// Whether a segment from the last point back to the first is implied.
    pub closed: bool,
}

/// One visible polyline segment projected into surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedLineSegment3D {
    /// Start position `[x, y, depth]` in surface pixels.
    pub start: [f32; 3],
    /// End position `[x, y, depth]` in surface pixels.
    pub end: [f32; 3],
    /// Stroke colour.
    pub color: Color,
    /// Sanitised stroke width in logical pixels.
    pub width: f32,
}

impl Line3D {
    /// Creates an open polyline with a neutral colour and width `1.5`.
    pub fn new(points: Vec<Point3>) -> Self {
        Self { points, color: Color::rgb(230, 230, 230), width: 1.5, closed: false }
    }

    /// Sets the stroke colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Sets the stroke width.
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Marks the polyline as closed.
    pub fn with_closed(mut self, closed: bool) -> Self {
        self.closed = closed;
        self
    }

    /// Number of points.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether the polyline has no points.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Projects every point into surface pixels and normalised depth.
    ///
    /// The returned vector has one entry per input point. `None` marks a point
    /// that cannot be projected (on or behind the view plane, or non-finite).
    pub fn project(
        &self,
        model: &Mat4,
        camera: &Camera,
        viewport: Rect,
        target: Size,
    ) -> Vec<Option<[f32; 3]>> {
        self.points
            .iter()
            .map(|&point| project_point(to_vec3(point), model, camera, viewport, target))
            .collect()
    }

    /// Returns the pairs of adjacent projected points that are both visible.
    ///
    /// When `closed` is true the last-to-first segment is included as well.
    /// A polyline with fewer than two points has no segments.
    pub fn projected_segments(
        &self,
        model: &Mat4,
        camera: &Camera,
        viewport: Rect,
        target: Size,
    ) -> Vec<([f32; 3], [f32; 3])> {
        self.projected_segment_details(model, camera, viewport, target)
            .into_iter()
            .map(|segment| (segment.start, segment.end))
            .collect()
    }

    /// Projects the visible segments with the line's colour and width attached.
    ///
    /// The width is sanitised to a finite positive value (falling back to `1.0`).
    pub fn projected_segment_details(
        &self,
        model: &Mat4,
        camera: &Camera,
        viewport: Rect,
        target: Size,
    ) -> Vec<ProjectedLineSegment3D> {
        let projected = self.project(model, camera, viewport, target);
        if projected.len() < 2 {
            return Vec::new();
        }
        let width = if self.width.is_finite() && self.width > 0.0 { self.width } else { 1.0 };
        let mut segments = Vec::new();
        for pair in projected.windows(2) {
            if let (Some(start), Some(end)) = (pair[0], pair[1]) {
                segments.push(ProjectedLineSegment3D { start, end, color: self.color, width });
            }
        }
        if self.closed {
            if let (Some(last), Some(first)) = (projected[projected.len() - 1], projected[0]) {
                segments.push(ProjectedLineSegment3D {
                    start: last,
                    end: first,
                    color: self.color,
                    width,
                });
            }
        }
        segments
    }
}

/// Which edge/corner of the text box is placed on the projected anchor point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelAnchor3D {
    /// The label's top-left corner sits on the anchor.
    TopLeft,
    /// The label's top-centre sits on the anchor.
    TopCenter,
    /// The label's top-right corner sits on the anchor.
    TopRight,
    /// The label's centre-left sits on the anchor.
    CenterLeft,
    /// The label is centred on the anchor.
    Center,
    /// The label's centre-right sits on the anchor.
    CenterRight,
    /// The label's bottom-left corner sits on the anchor.
    BottomLeft,
    /// The label's bottom-centre sits on the anchor.
    BottomCenter,
    /// The label's bottom-right corner sits on the anchor.
    BottomRight,
}

impl LabelAnchor3D {
    /// Offset from the anchor point to the text box's top-left corner.
    ///
    /// The returned offset is added to the projected anchor coordinate to get
    /// the top-left origin passed to a text renderer.
    pub fn anchor_offset(&self, width: f32, height: f32) -> (f32, f32) {
        let width = if width.is_finite() { width } else { 0.0 };
        let height = if height.is_finite() { height } else { 0.0 };
        let x = match self {
            Self::TopLeft | Self::CenterLeft | Self::BottomLeft => 0.0,
            Self::TopCenter | Self::Center | Self::BottomCenter => -width * 0.5,
            Self::TopRight | Self::CenterRight | Self::BottomRight => -width,
        };
        let y = match self {
            Self::TopLeft | Self::TopCenter | Self::TopRight => 0.0,
            Self::CenterLeft | Self::Center | Self::CenterRight => -height * 0.5,
            Self::BottomLeft | Self::BottomCenter | Self::BottomRight => -height,
        };
        (x, y)
    }
}

/// A projected label with its resolved top-left draw origin.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectedLabel3D {
    /// Label text.
    pub text: String,
    /// Projected anchor position `[x, y, depth]`.
    pub anchor: [f32; 3],
    /// Resolved top-left corner in surface pixels.
    pub top_left: (f32, f32),
    /// Estimated text box `(width, height)`.
    pub size: (f32, f32),
    /// Text colour.
    pub color: Color,
    /// Sanitised font size.
    pub font_size: f32,
}

/// A text label anchored to a 3D model-space position.
#[derive(Debug, Clone, PartialEq)]
pub struct Label3D {
    /// Label text.
    pub text: String,
    /// Model-space anchor position.
    pub position: Point3,
    /// Text colour.
    pub color: Color,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Which part of the text box sits on the projected anchor.
    pub anchor: LabelAnchor3D,
    /// Extra pixel offset applied after anchoring.
    pub offset: (f32, f32),
}

impl Label3D {
    /// Creates a centred white label with font size `12`.
    pub fn new(text: impl Into<String>, position: Point3) -> Self {
        Self {
            text: text.into(),
            position,
            color: Color::rgb(240, 240, 240),
            font_size: 12.0,
            anchor: LabelAnchor3D::Center,
            offset: (0.0, 0.0),
        }
    }

    /// Sets the text colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Sets the font size in logical pixels.
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Sets the text-box anchor.
    pub fn with_anchor(mut self, anchor: LabelAnchor3D) -> Self {
        self.anchor = anchor;
        self
    }

    /// Sets an extra pixel offset applied to the resolved top-left origin.
    pub fn with_offset(mut self, dx: f32, dy: f32) -> Self {
        self.offset = (dx, dy);
        self
    }

    fn sanitised_font_size(&self) -> f32 {
        if self.font_size.is_finite() && self.font_size > 0.0 {
            self.font_size
        } else {
            12.0
        }
    }

    /// Estimated text box `(width, height)`.
    ///
    /// The `0.6 em` advance width matches the default measurement used by the
    /// crate's chart contexts (`ChartContext::measure_text`), so a label and a
    /// 2D chart annotation agree on the box they claim.
    pub fn text_size(&self) -> (f32, f32) {
        let font = self.sanitised_font_size();
        let width = self.text.chars().count() as f32 * font * 0.6;
        (width, font)
    }

    /// Projects the anchor and resolves the text box's top-left origin.
    ///
    /// Returns `None` when the anchor is on or behind the view plane, or when
    /// the position/model produces a non-finite projection.
    pub fn project(
        &self,
        model: &Mat4,
        camera: &Camera,
        viewport: Rect,
        target: Size,
    ) -> Option<ProjectedLabel3D> {
        let anchor = project_point(to_vec3(self.position), model, camera, viewport, target)?;
        let (width, height) = self.text_size();
        let (dx, dy) = self.anchor.anchor_offset(width, height);
        let offset_x = if self.offset.0.is_finite() { self.offset.0 } else { 0.0 };
        let offset_y = if self.offset.1.is_finite() { self.offset.1 } else { 0.0 };
        let top_left = (anchor[0] + dx + offset_x, anchor[1] + dy + offset_y);
        if !top_left.0.is_finite() || !top_left.1.is_finite() {
            return None;
        }
        Some(ProjectedLabel3D {
            text: self.text.clone(),
            anchor,
            top_left,
            size: (width, height),
            color: self.color,
            font_size: self.sanitised_font_size(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_camera() -> Camera {
        Camera::new(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Vec3::Y)
    }

    fn assert_close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "expected {b}, got {a}");
    }

    #[test]
    fn line_projection_places_points_in_viewport_and_drops_behind_eye() {
        let camera = test_camera();
        let viewport = Rect::new(0, 0, 100, 80);
        let target = Size::new(100, 80);
        let line = Line3D::new(vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 10.0),
        ])
        .with_color(Color::RED)
        .with_width(2.0)
        .with_closed(true);
        assert_eq!(line.len(), 4);
        assert!(!line.is_empty());
        assert!(line.closed);

        let projected = line.project(&Mat4::IDENTITY, &camera, viewport, target);
        assert_eq!(projected.len(), 4);
        let center = projected[0].unwrap();
        assert_close(center[0], 50.0);
        assert_close(center[1], 40.0);
        assert!(center[2] > 0.0 && center[2] < 1.0);
        let right = projected[1].unwrap();
        assert!(right[0] > center[0]);
        assert_close(right[1], center[1]);
        let up = projected[2].unwrap();
        assert_close(up[0], center[0]);
        assert!(up[1] < center[1], "screen y grows downward");
        assert!(projected[3].is_none(), "a point behind the eye cannot project");

        let segments = line.projected_segments(&Mat4::IDENTITY, &camera, viewport, target);
        assert_eq!(segments.len(), 2, "0->1 and 1->2 are visible; closed 2->3 drops");
    }

    #[test]
    fn line_transform_and_degenerate_inputs() {
        let camera = test_camera();
        let viewport = Rect::new(0, 0, 100, 80);
        let target = Size::new(100, 80);

        let empty = Line3D::new(Vec::new());
        assert!(empty.is_empty());
        assert!(empty.project(&Mat4::IDENTITY, &camera, viewport, target).is_empty());
        assert!(empty.projected_segments(&Mat4::IDENTITY, &camera, viewport, target).is_empty());

        let single = Line3D::new(vec![Point3::zero()]);
        let projected = single.project(&Mat4::IDENTITY, &camera, viewport, target);
        assert_eq!(projected.len(), 1);
        assert!(projected[0].is_some());
        assert!(single.projected_segments(&Mat4::IDENTITY, &camera, viewport, target).is_empty());

        let shader = Line3D::new(vec![Point3::zero()]);
        let moved = shader.project(&Mat4::translation(1.0, 0.0, 0.0), &camera, viewport, target);
        assert!(moved[0].unwrap()[0] > 50.0);
        let closer = shader.project(&Mat4::IDENTITY, &camera, viewport, target)[0].unwrap();
        let further = shader.project(&Mat4::translation(0.0, 0.0, -1.0), &camera, viewport, target)
            [0]
        .unwrap();
        assert!(further[2] > closer[2], "moving away from the camera increases depth");
    }

    #[test]
    fn label_anchor_offsets_cover_every_corner_and_center() {
        let (w, h) = (20.0, 10.0);
        assert_eq!(LabelAnchor3D::TopLeft.anchor_offset(w, h), (0.0, 0.0));
        assert_eq!(LabelAnchor3D::TopCenter.anchor_offset(w, h), (-10.0, 0.0));
        assert_eq!(LabelAnchor3D::TopRight.anchor_offset(w, h), (-20.0, 0.0));
        assert_eq!(LabelAnchor3D::CenterLeft.anchor_offset(w, h), (0.0, -5.0));
        assert_eq!(LabelAnchor3D::Center.anchor_offset(w, h), (-10.0, -5.0));
        assert_eq!(LabelAnchor3D::CenterRight.anchor_offset(w, h), (-20.0, -5.0));
        assert_eq!(LabelAnchor3D::BottomLeft.anchor_offset(w, h), (0.0, -10.0));
        assert_eq!(LabelAnchor3D::BottomCenter.anchor_offset(w, h), (-10.0, -10.0));
        assert_eq!(LabelAnchor3D::BottomRight.anchor_offset(w, h), (-20.0, -10.0));
        assert_eq!(LabelAnchor3D::Center.anchor_offset(f32::NAN, f32::INFINITY), (0.0, 0.0));
    }

    #[test]
    fn label_projects_anchor_and_resolves_top_left() {
        let camera = test_camera();
        let viewport = Rect::new(0, 0, 100, 80);
        let target = Size::new(100, 80);
        let base = Label3D::new("Hi", Point3::zero()).with_font_size(10.0);
        // "Hi" at 10px with the 0.6em advance model: 12 x 10.
        assert_eq!(base.text_size(), (12.0, 10.0));

        let centered = base
            .clone()
            .with_anchor(LabelAnchor3D::Center)
            .project(&Mat4::IDENTITY, &camera, viewport, target)
            .unwrap();
        assert_close(centered.anchor[0], 50.0);
        assert_close(centered.anchor[1], 40.0);
        assert_close(centered.top_left.0, 50.0 - 6.0);
        assert_close(centered.top_left.1, 40.0 - 5.0);
        assert_eq!(centered.text, "Hi");
        assert_eq!(centered.color, Color::rgb(240, 240, 240));

        let top_left = base
            .clone()
            .with_anchor(LabelAnchor3D::TopLeft)
            .project(&Mat4::IDENTITY, &camera, viewport, target)
            .unwrap();
        assert_close(top_left.top_left.0, 50.0);
        assert_close(top_left.top_left.1, 40.0);

        let bottom_right = base
            .clone()
            .with_anchor(LabelAnchor3D::BottomRight)
            .with_offset(3.0, -2.0)
            .project(&Mat4::IDENTITY, &camera, viewport, target)
            .unwrap();
        assert_close(bottom_right.top_left.0, 50.0 - 12.0 + 3.0);
        assert_close(bottom_right.top_left.1, 40.0 - 10.0 - 2.0);

        let empty = Label3D::new("", Point3::zero()).with_font_size(f32::NAN);
        assert_eq!(empty.text_size(), (0.0, 12.0));
    }

    #[test]
    fn label_behind_the_camera_is_not_projected() {
        let camera = test_camera();
        let label = Label3D::new("hidden", Point3::new(0.0, 0.0, 10.0));
        assert!(label
            .project(&Mat4::IDENTITY, &camera, Rect::new(0, 0, 100, 80), Size::new(100, 80))
            .is_none());
    }
}
