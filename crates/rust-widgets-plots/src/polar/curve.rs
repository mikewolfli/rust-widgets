// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar curve and marker items.

use rust_widgets::core::{Color, Point};

use crate::base::PolarPoint;
use crate::engine::mapper::to_core_point;
use crate::engine::types::ChartContext;

use super::item::PolarItem;
use super::layout::PolarLayout;

/// A polyline drawn through polar samples.
pub struct PolarCurve {
    title: String,
    visible: bool,
    points: Vec<PolarPoint>,
    color: Color,
    line_width: f32,
    closed: bool,
    legend: Option<String>,
    marker_size: Option<f32>,
    dirty: bool,
}

impl PolarCurve {
    /// Creates a polar curve through `points`.
    pub fn new(title: impl Into<String>, points: Vec<PolarPoint>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            points,
            color: Color::rgb(31, 119, 180),
            line_width: 1.5,
            closed: false,
            legend: None,
            marker_size: None,
            dirty: true,
        }
    }

    /// Builder helper drawing circular sample markers of `size` pixels.
    pub fn with_markers(mut self, size: f32) -> Self {
        self.marker_size = if size.is_finite() && size > 0.0 { Some(size) } else { None };
        self
    }

    /// Sets or clears the circular sample marker radius.
    pub fn set_marker_size(&mut self, size: Option<f32>) {
        self.marker_size = size.filter(|value| value.is_finite() && *value > 0.0);
        self.dirty = true;
    }

    /// The circular sample marker radius, when markers are enabled.
    pub fn marker_size(&self) -> Option<f32> {
        self.marker_size
    }

    /// Sets the stroke colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Sets the stroke width.
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.line_width = if width.is_finite() && width > 0.0 { width } else { 1.0 };
        self
    }

    /// Closes the curve back to its first sample when drawn.
    pub fn with_closed(mut self, closed: bool) -> Self {
        self.closed = closed;
        self
    }

    /// Attaches a legend label.
    pub fn with_legend(mut self, legend: impl Into<String>) -> Self {
        self.legend = Some(legend.into());
        self
    }

    /// The sample points.
    pub fn points(&self) -> &[PolarPoint] {
        &self.points
    }

    /// Replaces the sample points.
    pub fn set_points(&mut self, points: Vec<PolarPoint>) {
        self.points = points;
        self.dirty = true;
    }

    /// Appends a sample.
    pub fn push_point(&mut self, point: PolarPoint) {
        self.points.push(point);
        self.dirty = true;
    }

    /// The stroke colour.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the stroke colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty = true;
    }

    /// Whether the curve closes back to the first point.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Maps the samples into contiguous pixel-space runs.
    ///
    /// Samples that cannot map break the current run. Points across the ±180° boundary
    /// map continuously because the mapping evaluates `cos`/`sin` of the normalised angle.
    pub fn mapped_runs(&self, layout: &PolarLayout) -> Vec<Vec<(f32, f32)>> {
        let mut runs = Vec::new();
        let mut current = Vec::new();
        for point in &self.points {
            match layout.map_polar(*point) {
                Some(pixel) => current.push(pixel),
                None => {
                    if !current.is_empty() {
                        runs.push(std::mem::take(&mut current));
                    }
                }
            }
        }
        if !current.is_empty() {
            runs.push(current);
        }
        runs
    }
}

impl PolarItem for PolarCurve {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn legend_label(&self) -> Option<&str> {
        self.legend.as_deref()
    }

    fn legend_color(&self) -> Option<Color> {
        Some(self.color)
    }

    fn pick_points(&self) -> Vec<PolarPoint> {
        self.points.clone()
    }

    fn draw(&self, layout: &PolarLayout, ctx: &mut dyn ChartContext) {
        let width = self.line_width.max(0.1);
        for run in self.mapped_runs(layout) {
            if run.len() < 2 {
                continue;
            }
            let mut points: Vec<Point> = run.iter().map(|p| to_core_point(*p)).collect();
            if self.closed {
                points.push(points[0]);
            }
            ctx.draw_path(&points, width, self.color);
        }
        if let Some(radius) = self.marker_size {
            for point in &self.points {
                if let Some((px, py)) = layout.map_polar(*point) {
                    ctx.draw_circle(to_core_point((px, py)), radius, self.color);
                }
            }
        }
    }

    fn dirty_notify(&self) -> bool {
        self.dirty
    }
}

/// Marker shape drawn by [`PolarMarker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolarMarkerShape {
    /// Filled circle.
    Circle,
    /// Filled square.
    Square,
    /// Filled upward triangle.
    Triangle,
    /// Two crossed strokes.
    Cross,
}

/// A single polar marker.
pub struct PolarMarker {
    title: String,
    visible: bool,
    point: PolarPoint,
    shape: PolarMarkerShape,
    size: f32,
    color: Color,
    legend: Option<String>,
    dirty: bool,
}

impl PolarMarker {
    /// Creates a circular marker at `point`.
    pub fn new(title: impl Into<String>, point: PolarPoint) -> Self {
        Self {
            title: title.into(),
            visible: true,
            point,
            shape: PolarMarkerShape::Circle,
            size: 5.0,
            color: Color::rgb(214, 39, 40),
            legend: None,
            dirty: true,
        }
    }

    /// Sets the marker shape.
    pub fn with_shape(mut self, shape: PolarMarkerShape) -> Self {
        self.shape = shape;
        self
    }

    /// Sets the marker size in pixels.
    pub fn with_size(mut self, size: f32) -> Self {
        self.size = if size.is_finite() && size > 0.0 { size } else { 1.0 };
        self
    }

    /// Sets the marker colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Attaches a legend label.
    pub fn with_legend(mut self, legend: impl Into<String>) -> Self {
        self.legend = Some(legend.into());
        self
    }

    /// The polar position.
    pub fn point(&self) -> PolarPoint {
        self.point
    }

    /// Moves the marker.
    pub fn set_point(&mut self, point: PolarPoint) {
        self.point = point;
        self.dirty = true;
    }

    /// The marker shape.
    pub fn shape(&self) -> PolarMarkerShape {
        self.shape
    }

    /// Sets the marker shape.
    pub fn set_shape(&mut self, shape: PolarMarkerShape) {
        self.shape = shape;
        self.dirty = true;
    }

    /// The marker size in pixels.
    pub fn size(&self) -> f32 {
        self.size
    }

    /// The marker colour.
    pub fn color(&self) -> Color {
        self.color
    }

    /// The marker's pixel position in `layout`.
    pub fn pixel_position(&self, layout: &PolarLayout) -> Option<(f32, f32)> {
        layout.map_polar(self.point)
    }
}

impl PolarItem for PolarMarker {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn legend_label(&self) -> Option<&str> {
        self.legend.as_deref()
    }

    fn legend_color(&self) -> Option<Color> {
        Some(self.color)
    }

    fn pick_points(&self) -> Vec<PolarPoint> {
        vec![self.point]
    }

    fn draw(&self, layout: &PolarLayout, ctx: &mut dyn ChartContext) {
        let Some((cx, cy)) = layout.map_polar(self.point) else {
            return;
        };
        let size = self.size.max(0.5);
        match self.shape {
            PolarMarkerShape::Circle => {
                ctx.draw_circle(to_core_point((cx, cy)), size, self.color);
            }
            PolarMarkerShape::Square => {
                let points = [
                    to_core_point((cx - size, cy - size)),
                    to_core_point((cx + size, cy - size)),
                    to_core_point((cx + size, cy + size)),
                    to_core_point((cx - size, cy + size)),
                ];
                ctx.draw_polygon(&points, self.color);
            }
            PolarMarkerShape::Triangle => {
                let points = [
                    to_core_point((cx, cy - size)),
                    to_core_point((cx + size, cy + size * 0.8)),
                    to_core_point((cx - size, cy + size * 0.8)),
                ];
                ctx.draw_polygon(&points, self.color);
            }
            PolarMarkerShape::Cross => {
                let width = 2.0_f32.max(size * 0.3);
                ctx.draw_line(
                    to_core_point((cx - size, cy - size)),
                    to_core_point((cx + size, cy + size)),
                    width,
                    self.color,
                );
                ctx.draw_line(
                    to_core_point((cx - size, cy + size)),
                    to_core_point((cx + size, cy - size)),
                    width,
                    self.color,
                );
            }
        }
    }

    fn dirty_notify(&self) -> bool {
        self.dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::Rect;
    use std::f64::consts::PI;

    fn layout() -> PolarLayout {
        PolarLayout::new(
            Rect::new(0, 0, 200, 200),
            0.0,
            Interval::new(0.0, 2.0),
            Interval::new(-PI, PI),
        )
    }

    #[test]
    fn curve_is_continuous_across_plus_minus_180_degrees() {
        let lower = PolarPoint::new(1.0, 170.0_f64.to_radians());
        let upper = PolarPoint::new(1.0, 190.0_f64.to_radians());
        assert!(upper.angle < 0.0, "190 degrees normalises to -170");
        let curve = PolarCurve::new("wrap", vec![lower, upper]);
        let runs = curve.mapped_runs(&layout());
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].len(), 2);
        let (x0, y0) = runs[0][0];
        let (x1, y1) = runs[0][1];
        let distance = ((x0 - x1).powi(2) + (y0 - y1).powi(2)).sqrt();
        // With radial fraction 0.5 the radius is 50 px; a 20 degree span is ~17 px, not a
        // jump across the plot centre (which would be ~100 px).
        assert!(distance < 20.0, "continuity across the seam: {distance}");
        assert!(x0 < 100.0 && x1 < 100.0, "both samples sit left of the centre");
        assert!(y0 < 100.0 && y1 > 100.0);
    }

    #[test]
    fn curve_draws_runs_and_closes_when_requested() {
        let mut curve = PolarCurve::new(
            "curve",
            vec![
                PolarPoint::new(1.0, 0.0),
                PolarPoint::new(1.0, std::f64::consts::FRAC_PI_2),
                PolarPoint::new(1.5, PI),
            ],
        )
        .with_closed(true);
        let mut ctx = MemoryChartContext::default();
        curve.draw(&layout(), &mut ctx);
        assert_eq!(ctx.commands.len(), 1);
        assert!(ctx.commands[0].starts_with("path:"));

        // A single point draws nothing; empty data is safe.
        let single = PolarCurve::new("one", vec![PolarPoint::new(1.0, 0.0)]);
        let mut ctx = MemoryChartContext::default();
        single.draw(&layout(), &mut ctx);
        assert!(ctx.commands.is_empty());

        let empty = PolarCurve::new("none", Vec::new());
        let mut ctx = MemoryChartContext::default();
        empty.draw(&layout(), &mut ctx);
        assert!(ctx.commands.is_empty());

        curve.set_points(vec![PolarPoint::new(1.0, 0.0), PolarPoint::new(1.0, 1.0)]);
        assert_eq!(curve.points().len(), 2);
        curve.push_point(PolarPoint::new(2.0, 2.0));
        assert_eq!(curve.points().len(), 3);
    }

    #[test]
    fn marker_geometry_and_shapes() {
        let all = layout();
        let marker = PolarMarker::new("m", PolarPoint::new(2.0, 0.0));
        assert_eq!(marker.pixel_position(&all), Some((200.0, 100.0)));
        for shape in [
            PolarMarkerShape::Circle,
            PolarMarkerShape::Square,
            PolarMarkerShape::Triangle,
            PolarMarkerShape::Cross,
        ] {
            let marker = PolarMarker::new("m", PolarPoint::new(1.0, 0.0)).with_shape(shape);
            let mut ctx = MemoryChartContext::default();
            marker.draw(&all, &mut ctx);
            assert!(!ctx.commands.is_empty(), "{shape:?} must draw");
            assert_eq!(marker.shape(), shape);
            assert_eq!(marker.pick_points().len(), 1);
        }
        let mut marker = marker.with_size(7.0).with_color(Color::GREEN).with_legend("L");
        assert_eq!(marker.legend_label(), Some("L"));
        marker.set_point(PolarPoint::new(1.0, 0.0));
        assert_eq!(marker.point(), PolarPoint::new(1.0, 0.0));
        marker.set_shape(PolarMarkerShape::Square);
        assert_eq!(marker.shape(), PolarMarkerShape::Square);
    }
}
