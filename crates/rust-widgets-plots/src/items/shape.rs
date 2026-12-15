// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shape item: polygons, circles, rectangles and paths with independent fill and
//! stroke styling.

use rust_widgets::core::Color;

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::util::{
    bounds_from_points, draw_filled_polygon, draw_pixel_polyline, is_finite_point, with_alpha,
    DirtyFlag,
};

/// Geometry of a [`ShapeItem`] in data space.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeKind {
    /// Closed polygon ring.
    Polygon(Vec<(f64, f64)>),
    /// Circle with a centre and radius in data units.
    Circle {
        /// Centre coordinate.
        center: (f64, f64),
        /// Radius in data units.
        radius: f64,
    },
    /// Axis-aligned rectangle defined by its lower-left corner and size.
    Rect {
        /// Lower-left x.
        x: f64,
        /// Lower-left y.
        y: f64,
        /// Rectangle width.
        width: f64,
        /// Rectangle height.
        height: f64,
    },
    /// Open polyline path; it is filled only when a fill colour is set.
    Path(Vec<(f64, f64)>),
}

/// A shape item drawn in data space through the mapper.
pub struct ShapeItem {
    title: String,
    visible: bool,
    shape: ShapeKind,
    fill_color: Option<Color>,
    stroke_color: Option<Color>,
    stroke_width: f32,
    dirty: DirtyFlag,
}

impl ShapeItem {
    /// Creates a shape item with default translucent fill and solid stroke.
    pub fn new(title: impl Into<String>, shape: ShapeKind) -> Self {
        let color = Color::rgb(31, 119, 180);
        Self {
            title: title.into(),
            visible: true,
            shape,
            fill_color: Some(with_alpha(color, 80)),
            stroke_color: Some(color),
            stroke_width: 1.5,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates a polygon shape.
    pub fn polygon(title: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self::new(title, ShapeKind::Polygon(points))
    }

    /// Creates a circle shape.
    pub fn circle(title: impl Into<String>, center: (f64, f64), radius: f64) -> Self {
        Self::new(title, ShapeKind::Circle { center, radius })
    }

    /// Creates a rectangle shape.
    pub fn rect(title: impl Into<String>, x: f64, y: f64, width: f64, height: f64) -> Self {
        Self::new(title, ShapeKind::Rect { x, y, width, height })
    }

    /// Creates an open path shape.
    pub fn path(title: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self::new(title, ShapeKind::Path(points))
    }

    /// Replaces the shape geometry.
    pub fn set_shape(&mut self, shape: ShapeKind) {
        self.shape = shape;
        self.dirty.mark();
    }

    /// The shape geometry.
    pub fn shape(&self) -> &ShapeKind {
        &self.shape
    }

    /// Sets or clears the fill colour.
    pub fn set_fill_color(&mut self, color: Option<Color>) {
        self.fill_color = color;
        self.dirty.mark();
    }

    /// Builder helper for the fill colour.
    pub fn with_fill_color(mut self, color: Option<Color>) -> Self {
        self.set_fill_color(color);
        self
    }

    /// Sets or clears the stroke colour.
    pub fn set_stroke_color(&mut self, color: Option<Color>) {
        self.stroke_color = color;
        self.dirty.mark();
    }

    /// Builder helper for the stroke colour.
    pub fn with_stroke_color(mut self, color: Option<Color>) -> Self {
        self.set_stroke_color(color);
        self
    }

    /// Sets the stroke width in pixels.
    pub fn set_stroke_width(&mut self, width: f32) {
        self.stroke_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    fn draw_ring(
        &self,
        points: &[(f64, f64)],
        closed: bool,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        if points.len() < 2 {
            return;
        }
        if let Some(fill) = self.fill_color {
            if points.len() >= 3 {
                let clipped = mapper.clip_polygon(points);
                if clipped.len() >= 3 {
                    draw_filled_polygon(ctx, &clipped, fill);
                }
            }
        }
        if let Some(stroke) = self.stroke_color {
            if self.stroke_width > 0.0 {
                let mut ring: Vec<(f64, f64)> = points.to_vec();
                if closed {
                    if let Some(first) = points.first().copied() {
                        ring.push(first);
                    }
                }
                for run in mapper.split_polyline(&ring) {
                    draw_pixel_polyline(ctx, &run, self.stroke_width, stroke);
                }
            }
        }
    }

    fn circle_points(center: (f64, f64), radius: f64) -> Vec<(f64, f64)> {
        let steps = 64usize;
        let mut points = Vec::with_capacity(steps);
        for index in 0..steps {
            let angle = std::f64::consts::TAU * index as f64 / steps as f64;
            points.push((center.0 + radius * angle.cos(), center.1 + radius * angle.sin()));
        }
        points
    }
}

impl PlotItem for ShapeItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.dirty.mark();
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        match &self.shape {
            ShapeKind::Polygon(points) | ShapeKind::Path(points) => bounds_from_points(points),
            ShapeKind::Circle { center, radius } => {
                if !center.0.is_finite() || !center.1.is_finite() || !radius.is_finite() {
                    return None;
                }
                let r = radius.abs();
                Some((center.0 - r, center.1 - r, r * 2.0, r * 2.0))
            }
            ShapeKind::Rect { x, y, width, height } => {
                if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
                    return None;
                }
                let left = x.min(x + width);
                let right = x.max(x + width);
                let bottom = y.min(y + height);
                let top = y.max(y + height);
                Some((left, bottom, right - left, top - bottom))
            }
        }
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        match &self.shape {
            ShapeKind::Polygon(points) => {
                let finite: Vec<(f64, f64)> =
                    points.iter().copied().filter(|p| is_finite_point(*p)).collect();
                self.draw_ring(&finite, true, mapper, ctx);
            }
            ShapeKind::Path(points) => {
                let finite: Vec<(f64, f64)> =
                    points.iter().copied().filter(|p| is_finite_point(*p)).collect();
                self.draw_ring(&finite, false, mapper, ctx);
            }
            ShapeKind::Circle { center, radius } => {
                if !center.0.is_finite()
                    || !center.1.is_finite()
                    || !radius.is_finite()
                    || radius.abs() <= 0.0
                {
                    return;
                }
                let points = Self::circle_points(*center, radius.abs());
                self.draw_ring(&points, true, mapper, ctx);
            }
            ShapeKind::Rect { x, y, width, height } => {
                if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
                    return;
                }
                let left = x.min(x + width);
                let right = x.max(x + width);
                let bottom = y.min(y + height);
                let top = y.max(y + height);
                if right <= left && top <= bottom {
                    return;
                }
                let points = [(left, bottom), (right, bottom), (right, top), (left, top)];
                self.draw_ring(&points, true, mapper, ctx);
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for ShapeItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShapeItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("shape", &self.shape)
            .field("fill_color", &self.fill_color)
            .field("stroke_color", &self.stroke_color)
            .field("stroke_width", &self.stroke_width)
            .field("dirty", &self.dirty)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &ShapeItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty_polygon = ShapeItem::polygon("empty", Vec::new());
        assert!(commands(&empty_polygon).is_empty());
        assert!(empty_polygon.bounding_rect().is_none());

        let empty_path = ShapeItem::path("path", Vec::new());
        assert!(commands(&empty_path).is_empty());

        let single = ShapeItem::polygon("single", vec![(5.0, 5.0)]);
        assert!(commands(&single).is_empty());
        assert!(single.bounding_rect().is_some());

        let zero_circle = ShapeItem::circle("circle", (5.0, 5.0), 0.0);
        assert!(commands(&zero_circle).is_empty());

        let out = ShapeItem::polygon("out", vec![(100.0, 100.0), (110.0, 100.0), (110.0, 110.0)]);
        assert!(commands(&out).is_empty());
        let out_rect = ShapeItem::rect("out", 100.0, 100.0, 5.0, 5.0);
        assert!(commands(&out_rect).is_empty());
    }

    #[test]
    fn all_shape_kinds_draw_fill_and_stroke() {
        let shapes = [
            ShapeItem::polygon("poly", vec![(2.0, 2.0), (8.0, 2.0), (5.0, 8.0)]),
            ShapeItem::circle("circle", (5.0, 5.0), 3.0),
            ShapeItem::rect("rect", 2.0, 3.0, 4.0, 5.0),
            ShapeItem::path("path", vec![(1.0, 1.0), (4.0, 8.0), (8.0, 2.0)]),
        ];
        for item in shapes {
            let cmds = commands(&item);
            assert!(cmds.iter().any(|c| c.starts_with("polygon:")), "{} should fill", item.title());
            assert!(cmds.iter().any(|c| c.starts_with("path:")), "{} should stroke", item.title());
        }
    }

    #[test]
    fn fill_and_stroke_toggles_and_bounding() {
        let mut item = ShapeItem::rect("r", 1.0, 2.0, 4.0, 3.0)
            .with_fill_color(None)
            .with_stroke_color(Some(Color::rgb(9, 8, 7)));
        item.set_stroke_width(2.0);
        let cmds = commands(&item);
        assert!(!cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(cmds.iter().any(|c| c.starts_with("path:")));
        assert_eq!(item.bounding_rect(), Some((1.0, 2.0, 4.0, 3.0)));

        item.set_fill_color(Some(Color::BLACK));
        item.set_stroke_color(None);
        let cmds = commands(&item);
        assert!(cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(!cmds.iter().any(|c| c.starts_with("path:")));

        let circle = ShapeItem::circle("c", (5.0, 5.0), 2.0);
        assert_eq!(circle.bounding_rect(), Some((3.0, 3.0, 4.0, 4.0)));
        let path = ShapeItem::path("p", vec![(1.0, 2.0), (3.0, 6.0)]);
        assert_eq!(path.shape(), &ShapeKind::Path(vec![(1.0, 2.0), (3.0, 6.0)]));
        assert_eq!(path.bounding_rect(), Some((1.0, 2.0, 2.0, 4.0)));
        let mut item = ShapeItem::circle("c", (f64::NAN, 0.0), 1.0);
        assert!(item.bounding_rect().is_none());
        item.set_shape(ShapeKind::Rect { x: 1.0, y: 1.0, width: 2.0, height: 2.0 });
        assert!(item.bounding_rect().is_some());
    }
}
