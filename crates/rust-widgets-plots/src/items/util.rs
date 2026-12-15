// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared helpers for 2D plot items: dirty tracking, numeric formatting, bounds,
//! pixel conversion and low-level context drawing.

use std::cell::Cell;

use rust_widgets::core::{Color, Point, Rect};

use crate::base::Interval;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

/// Tracks whether an item has pending changes that should notify a redraw.
pub(crate) struct DirtyFlag {
    dirty: Cell<bool>,
}

impl DirtyFlag {
    /// Creates a flag in the dirty state, so a freshly added item is drawn once.
    pub(crate) fn new() -> Self {
        Self { dirty: Cell::new(true) }
    }

    /// Marks the item as dirty.
    pub(crate) fn mark(&mut self) {
        self.dirty.set(true);
    }

    /// Whether the item is currently dirty.
    pub(crate) fn get(&self) -> bool {
        self.dirty.get()
    }

    /// Clears the dirty state after a draw pass.
    pub(crate) fn clear(&self) {
        self.dirty.set(false);
    }
}

impl Default for DirtyFlag {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for DirtyFlag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DirtyFlag").field(&self.get()).finish()
    }
}

/// Returns `true` when both coordinates are finite.
pub(crate) fn is_finite_point(point: (f64, f64)) -> bool {
    point.0.is_finite() && point.1.is_finite()
}

/// Collects finite points in order.
pub(crate) fn finite_points(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    points.iter().copied().filter(|p| is_finite_point(*p)).collect()
}

/// Data-space bounding rectangle `(x, y, width, height)` over finite points.
pub(crate) fn bounds_from_points(points: &[(f64, f64)]) -> Option<(f64, f64, f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    for (x, y) in points {
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        any = true;
        min_x = min_x.min(*x);
        min_y = min_y.min(*y);
        max_x = max_x.max(*x);
        max_y = max_y.max(*y);
    }
    if any {
        Some((min_x, min_y, max_x - min_x, max_y - min_y))
    } else {
        None
    }
}

/// Accumulates data-space extents, ignoring non-finite values.
pub(crate) struct BoundsAccumulator {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    any: bool,
}

impl BoundsAccumulator {
    /// Creates an empty accumulator.
    pub(crate) fn new() -> Self {
        Self {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
            any: false,
        }
    }

    /// Includes a point when both coordinates are finite.
    pub(crate) fn add_point(&mut self, x: f64, y: f64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        self.any = true;
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y);
    }

    /// Includes a rectangle extent.
    pub(crate) fn add_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
            return;
        }
        self.add_point(x, y);
        self.add_point(x + width, y + height);
    }

    /// Returns the accumulated rectangle, or `None` when nothing finite was added.
    pub(crate) fn finish(self) -> Option<(f64, f64, f64, f64)> {
        if self.any {
            Some((self.min_x, self.min_y, self.max_x - self.min_x, self.max_y - self.min_y))
        } else {
            None
        }
    }
}

/// Formats a coordinate/value with at most two decimals and no trailing zeros.
pub(crate) fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return "NaN".to_string();
    }
    let mut text = format!("{:.2}", value);
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" {
        "0".to_string()
    } else {
        text
    }
}

/// Returns a copy of `color` with the given alpha byte.
pub(crate) fn with_alpha(color: Color, alpha: u8) -> Color {
    Color::rgba(color.r, color.g, color.b, alpha)
}

/// Whether a pixel coordinate lies inside the mapper canvas (edges included).
pub(crate) fn point_in_canvas(canvas: Rect, point: (f32, f32)) -> bool {
    let left = canvas.x as f32;
    let top = canvas.y as f32;
    let right = left + canvas.width as f32;
    let bottom = top + canvas.height as f32;
    point.0.is_finite()
        && point.1.is_finite()
        && point.0 >= left
        && point.0 <= right
        && point.1 >= top
        && point.1 <= bottom
}

/// Maps a data point and keeps it only when the mapped pixel is inside the canvas.
pub(crate) fn map_inside(mapper: &PointMapper, x: f64, y: f64) -> Option<(f32, f32)> {
    let mapped = mapper.map(x, y)?;
    if point_in_canvas(mapper.canvas(), mapped) {
        Some(mapped)
    } else {
        None
    }
}

/// Builds a clamped pixel rectangle from two mapped corners.
pub(crate) fn pixel_rect(canvas: Rect, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Rect> {
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
        return None;
    }
    let canvas_left = canvas.x as f32;
    let canvas_top = canvas.y as f32;
    let canvas_right = canvas_left + canvas.width as f32;
    let canvas_bottom = canvas_top + canvas.height as f32;
    let left = x0.min(x1).max(canvas_left);
    let right = x0.max(x1).min(canvas_right);
    let top = y0.min(y1).max(canvas_top);
    let bottom = y0.max(y1).min(canvas_bottom);
    if right <= left || bottom <= top {
        return None;
    }
    let rx = left.floor();
    let ry = top.floor();
    let rw = (right.ceil() - rx).max(1.0);
    let rh = (bottom.ceil() - ry).max(1.0);
    Some(Rect::new(rx as i32, ry as i32, rw as u32, rh as u32))
}

/// Draws a polyline in pixel space.
pub(crate) fn draw_pixel_polyline(
    ctx: &mut dyn ChartContext,
    points: &[(f32, f32)],
    width: f32,
    color: Color,
) {
    if points.len() < 2 {
        return;
    }
    let converted: Vec<Point> = points.iter().map(|point| to_core_point(*point)).collect();
    ctx.draw_path(&converted, width, color);
}

/// Draws a closed polyline outline in pixel space.
pub(crate) fn draw_closed_polyline(
    ctx: &mut dyn ChartContext,
    points: &[(f32, f32)],
    width: f32,
    color: Color,
) {
    if points.len() < 2 {
        return;
    }
    let mut ring: Vec<Point> = points.iter().map(|point| to_core_point(*point)).collect();
    ring.push(to_core_point(points[0]));
    ctx.draw_path(&ring, width, color);
}

/// Draws a filled polygon in pixel space.
pub(crate) fn draw_filled_polygon(ctx: &mut dyn ChartContext, points: &[(f32, f32)], color: Color) {
    if points.len() < 3 {
        return;
    }
    let converted: Vec<Point> = points.iter().map(|point| to_core_point(*point)).collect();
    ctx.draw_polygon(&converted, color);
}

/// Finds the nearest finite point to `(x, y)` and returns its index and distance.
pub(crate) fn nearest_point(points: &[(f64, f64)], x: f64, y: f64) -> Option<(usize, f64)> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for (index, (px, py)) in points.iter().enumerate() {
        if !px.is_finite() || !py.is_finite() {
            continue;
        }
        let distance = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
        if best.is_none_or(|(_, current)| distance < current) {
            best = Some((index, distance));
        }
    }
    best
}

/// Builds a tooltip for the nearest point within a relative tolerance of the bounds.
pub(crate) fn point_tooltip(name: &str, points: &[(f64, f64)], x: f64, y: f64) -> Option<String> {
    let (index, distance) = nearest_point(points, x, y)?;
    let bounds = bounds_from_points(points)?;
    let span = bounds.2.abs().max(bounds.3.abs()).max(1.0);
    let tolerance = span * 0.05;
    if distance > tolerance {
        return None;
    }
    let (px, py) = points[index];
    if name.is_empty() {
        Some(format!("({}, {})", format_number(px), format_number(py)))
    } else {
        Some(format!("{}: ({}, {})", name, format_number(px), format_number(py)))
    }
}

/// Clamps a pixel point to the mapper canvas rectangle.
pub(crate) fn clamp_to_canvas(canvas: Rect, point: (f32, f32)) -> Option<(f32, f32)> {
    if !point.0.is_finite() || !point.1.is_finite() {
        return None;
    }
    let left = canvas.x as f32;
    let top = canvas.y as f32;
    let right = left + canvas.width as f32;
    let bottom = top + canvas.height as f32;
    let (lo_x, hi_x) = if left <= right { (left, right) } else { (right, left) };
    let (lo_y, hi_y) = if top <= bottom { (top, bottom) } else { (bottom, top) };
    Some((point.0.clamp(lo_x, hi_x), point.1.clamp(lo_y, hi_y)))
}

/// The data-space x interval currently visible in the mapper canvas.
pub(crate) fn data_x_interval(mapper: &PointMapper) -> Option<Interval> {
    let canvas = mapper.canvas();
    if canvas.width == 0 || canvas.height == 0 {
        return None;
    }
    let left = canvas.x as f32;
    let right = (canvas.x as f64 + canvas.width as f64) as f32;
    let y = canvas.y as f32;
    let (x0, _) = mapper.inv_map(left, y)?;
    let (x1, _) = mapper.inv_map(right, y)?;
    let interval = Interval::new(x0, x1);
    (interval.min < interval.max).then_some(interval)
}

/// The data-space y interval currently visible in the mapper canvas.
pub(crate) fn data_y_interval(mapper: &PointMapper) -> Option<Interval> {
    let canvas = mapper.canvas();
    if canvas.width == 0 || canvas.height == 0 {
        return None;
    }
    let x = canvas.x as f32;
    let top = canvas.y as f32;
    let bottom = (canvas.y as f64 + canvas.height as f64) as f32;
    let (_, y0) = mapper.inv_map(x, bottom)?;
    let (_, y1) = mapper.inv_map(x, top)?;
    let interval = Interval::new(y0, y1);
    (interval.min < interval.max).then_some(interval)
}

/// Smallest positive distance between distinct sorted finite values.
pub(crate) fn min_positive_spacing(values: &[f64]) -> Option<f64> {
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.len() < 2 {
        return None;
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mut best: Option<f64> = None;
    for pair in sorted.windows(2) {
        let diff = pair[1] - pair[0];
        if diff > f64::EPSILON && best.is_none_or(|current| diff < current) {
            best = Some(diff);
        }
    }
    best
}

/// Half of a category band around each position, from the smallest spacing.
pub(crate) fn category_half_width(positions: &[f64], fraction: f64) -> f64 {
    let spacing = min_positive_spacing(positions).unwrap_or(1.0);
    let fraction = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.7 };
    spacing * fraction * 0.5
}
