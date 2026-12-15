// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Unified symbol definitions shared by the 2D plot items: point markers, bar shapes,
//! interval symbols and vector glyphs.

use rust_widgets::core::{Color, Point, Rect};

use crate::engine::mapper::to_core_point;
use crate::engine::types::ChartContext;

/// Point marker symbol used by curves, spectro curves and marker items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerSymbol {
    /// Filled circle.
    #[default]
    Circle,
    /// Filled square.
    Square,
    /// Filled diamond.
    Diamond,
    /// Filled upward triangle.
    Triangle,
    /// Filled downward triangle.
    TriangleInverted,
    /// Diagonal cross.
    Cross,
    /// Axis-aligned plus.
    Plus,
    /// Five-pointed star.
    Star,
    /// No glyph is drawn.
    None,
}

impl MarkerSymbol {
    /// Draws the marker centred on `center` with a nominal diameter of `size` pixels.
    pub fn draw(&self, ctx: &mut dyn ChartContext, center: (f32, f32), size: f32, color: Color) {
        if matches!(self, Self::None)
            || !center.0.is_finite()
            || !center.1.is_finite()
            || !size.is_finite()
        {
            return;
        }
        let size = size.max(1.0);
        let half = size * 0.5;
        let (cx, cy) = center;
        match self {
            Self::None => {}
            Self::Circle => {
                ctx.draw_circle(to_core_point(center), half, color);
            }
            Self::Square => {
                let points = [
                    (cx - half, cy - half),
                    (cx + half, cy - half),
                    (cx + half, cy + half),
                    (cx - half, cy + half),
                ];
                fill_polygon(ctx, &points, color);
            }
            Self::Diamond => {
                let points = [(cx, cy - half), (cx + half, cy), (cx, cy + half), (cx - half, cy)];
                fill_polygon(ctx, &points, color);
            }
            Self::Triangle => {
                let points = [(cx, cy - half), (cx + half, cy + half), (cx - half, cy + half)];
                fill_polygon(ctx, &points, color);
            }
            Self::TriangleInverted => {
                let points = [(cx - half, cy - half), (cx + half, cy - half), (cx, cy + half)];
                fill_polygon(ctx, &points, color);
            }
            Self::Cross => {
                let stroke = (size * 0.15).max(1.0);
                ctx.draw_line(
                    to_core_point((cx - half, cy - half)),
                    to_core_point((cx + half, cy + half)),
                    stroke,
                    color,
                );
                ctx.draw_line(
                    to_core_point((cx - half, cy + half)),
                    to_core_point((cx + half, cy - half)),
                    stroke,
                    color,
                );
            }
            Self::Plus => {
                let stroke = (size * 0.15).max(1.0);
                ctx.draw_line(
                    to_core_point((cx - half, cy)),
                    to_core_point((cx + half, cy)),
                    stroke,
                    color,
                );
                ctx.draw_line(
                    to_core_point((cx, cy - half)),
                    to_core_point((cx, cy + half)),
                    stroke,
                    color,
                );
            }
            Self::Star => {
                let mut points = Vec::with_capacity(10);
                let inner = half * 0.45;
                for index in 0..10 {
                    let radius = if index % 2 == 0 { half } else { inner };
                    let angle =
                        -std::f32::consts::FRAC_PI_2 + index as f32 * std::f32::consts::PI / 5.0;
                    points.push((cx + angle.cos() * radius, cy + angle.sin() * radius));
                }
                fill_polygon(ctx, &points, color);
            }
        }
    }
}

/// Bar shape used by bar and histogram items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarSymbol {
    /// Axis-aligned rectangle.
    #[default]
    Rect,
    /// Rectangle with chamfered corners.
    RoundRect,
    /// Upward-pointing triangle spanning the bar box.
    Triangle,
    /// Diamond spanning the bar box.
    Diamond,
    /// Vertical line at the centre of the bar box.
    Line,
}

impl BarSymbol {
    /// Draws the bar within pixel corners `(x0, y0)` and `(x1, y1)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        ctx: &mut dyn ChartContext,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        color: Color,
    ) {
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return;
        }
        let left = x0.min(x1);
        let right = x0.max(x1);
        let top = y0.min(y1);
        let bottom = y0.max(y1);
        let width = right - left;
        let height = bottom - top;
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        match self {
            Self::Rect => {
                let rect = pixel_box(left, top, right, bottom);
                ctx.draw_rect(rect, color);
            }
            Self::RoundRect => {
                let chamfer = (width.min(height) * 0.18).min(6.0);
                let points = [
                    (left + chamfer, top),
                    (right - chamfer, top),
                    (right, top + chamfer),
                    (right, bottom - chamfer),
                    (right - chamfer, bottom),
                    (left + chamfer, bottom),
                    (left, bottom - chamfer),
                    (left, top + chamfer),
                ];
                fill_polygon(ctx, &points, color);
            }
            Self::Triangle => {
                let points = [(left, bottom), (right, bottom), ((left + right) * 0.5, top)];
                fill_polygon(ctx, &points, color);
            }
            Self::Diamond => {
                let mid_x = (left + right) * 0.5;
                let mid_y = (top + bottom) * 0.5;
                let points = [(mid_x, top), (right, mid_y), (mid_x, bottom), (left, mid_y)];
                fill_polygon(ctx, &points, color);
            }
            Self::Line => {
                let mid_x = (left + right) * 0.5;
                let stroke = width.clamp(1.0, 2.0);
                ctx.draw_line(
                    to_core_point((mid_x, top)),
                    to_core_point((mid_x, bottom)),
                    stroke,
                    color,
                );
            }
        }
    }
}

/// Interval symbol used for interval bars in interval curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IntervalBar {
    /// Filled rectangle spanning the interval box.
    Bar,
    /// Outlined rectangle spanning the interval box.
    Box,
    /// Horizontal beam with vertical end caps.
    #[default]
    HLine,
}

impl IntervalBar {
    /// Draws the interval symbol within pixel corners `(x0, y0)` and `(x1, y1)`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        ctx: &mut dyn ChartContext,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        color: Color,
    ) {
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return;
        }
        let left = x0.min(x1);
        let right = x0.max(x1);
        let top = y0.min(y1);
        let bottom = y0.max(y1);
        match self {
            Self::Bar => {
                if right > left && bottom > top {
                    ctx.draw_rect(pixel_box(left, top, right, bottom), color);
                }
            }
            Self::Box => {
                if right > left && bottom > top {
                    let rect = pixel_box(left, top, right, bottom);
                    let ring = [
                        Point::new(rect.x, rect.y),
                        Point::new(rect.x + rect.width as i32, rect.y),
                        Point::new(rect.x + rect.width as i32, rect.y + rect.height as i32),
                        Point::new(rect.x, rect.y + rect.height as i32),
                        Point::new(rect.x, rect.y),
                    ];
                    ctx.draw_path(&ring, 1.0, color);
                }
            }
            Self::HLine => {
                let mid_y = (top + bottom) * 0.5;
                let cap_top = if bottom > top { top } else { mid_y - 4.0 };
                let cap_bottom = if bottom > top { bottom } else { mid_y + 4.0 };
                if right > left {
                    ctx.draw_line(
                        to_core_point((left, mid_y)),
                        to_core_point((right, mid_y)),
                        1.5,
                        color,
                    );
                }
                ctx.draw_line(
                    to_core_point((left, cap_top)),
                    to_core_point((left, cap_bottom)),
                    1.5,
                    color,
                );
                ctx.draw_line(
                    to_core_point((right, cap_top)),
                    to_core_point((right, cap_bottom)),
                    1.5,
                    color,
                );
            }
        }
    }
}

/// Vector glyph used by vector field items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorSymbol {
    /// Shaft with a filled arrow head.
    #[default]
    Arrow,
    /// Shaft with an open feather/barb tip.
    Feather,
    /// Filled rectangle spanning the vector endpoints.
    Rectangle,
}

impl VectorSymbol {
    /// Draws the vector glyph from `start` to `end` in pixel space.
    pub fn draw(
        &self,
        ctx: &mut dyn ChartContext,
        start: (f32, f32),
        end: (f32, f32),
        width: f32,
        color: Color,
    ) {
        if !start.0.is_finite() || !start.1.is_finite() || !end.0.is_finite() || !end.1.is_finite()
        {
            return;
        }
        let dx = end.0 - start.0;
        let dy = end.1 - start.1;
        let length = (dx * dx + dy * dy).sqrt();
        let stroke = if width.is_finite() { width.max(1.0) } else { 1.0 };
        if length <= 1e-4 {
            ctx.draw_circle(to_core_point(start), stroke.max(1.5), color);
            return;
        }
        let ux = dx / length;
        let uy = dy / length;
        let nx = -uy;
        let ny = ux;
        let head_len = (length * 0.3).clamp(4.0, 12.0);
        let head_half = head_len * 0.45;
        match self {
            Self::Arrow => {
                ctx.draw_line(to_core_point(start), to_core_point(end), stroke, color);
                let base_x = end.0 - ux * head_len;
                let base_y = end.1 - uy * head_len;
                let points = [
                    end,
                    (base_x + nx * head_half, base_y + ny * head_half),
                    (base_x - nx * head_half, base_y - ny * head_half),
                ];
                fill_polygon(ctx, &points, color);
            }
            Self::Feather => {
                ctx.draw_line(to_core_point(start), to_core_point(end), stroke, color);
                let base_x = end.0 - ux * head_len;
                let base_y = end.1 - uy * head_len;
                ctx.draw_line(
                    to_core_point((base_x + nx * head_half, base_y + ny * head_half)),
                    to_core_point(end),
                    stroke,
                    color,
                );
                ctx.draw_line(
                    to_core_point((base_x - nx * head_half, base_y - ny * head_half)),
                    to_core_point(end),
                    stroke,
                    color,
                );
            }
            Self::Rectangle => {
                let left = start.0.min(end.0);
                let right = start.0.max(end.0);
                let top = start.1.min(end.1);
                let bottom = start.1.max(end.1);
                if right - left > 0.0 && bottom - top > 0.0 {
                    ctx.draw_rect(pixel_box(left, top, right, bottom), color);
                } else {
                    ctx.draw_line(to_core_point(start), to_core_point(end), stroke, color);
                }
            }
        }
    }
}

fn fill_polygon(ctx: &mut dyn ChartContext, points: &[(f32, f32)], color: Color) {
    if points.len() < 3 {
        return;
    }
    let converted: Vec<Point> = points.iter().map(|point| to_core_point(*point)).collect();
    ctx.draw_polygon(&converted, color);
}

fn pixel_box(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    let x = left.round() as i32;
    let y = top.round() as i32;
    let x1 = right.round() as i32;
    let y1 = bottom.round() as i32;
    Rect::new(x, y, (x1 - x).max(1) as u32, (y1 - y).max(1) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;

    #[test]
    fn marker_symbols_draw_or_skip_none() {
        for symbol in [
            MarkerSymbol::Circle,
            MarkerSymbol::Square,
            MarkerSymbol::Diamond,
            MarkerSymbol::Triangle,
            MarkerSymbol::TriangleInverted,
            MarkerSymbol::Cross,
            MarkerSymbol::Plus,
            MarkerSymbol::Star,
        ] {
            let mut ctx = MemoryChartContext::default();
            symbol.draw(&mut ctx, (20.0, 30.0), 8.0, Color::BLACK);
            assert!(!ctx.commands.is_empty(), "{symbol:?} should draw");
        }
        let mut ctx = MemoryChartContext::default();
        MarkerSymbol::None.draw(&mut ctx, (20.0, 30.0), 8.0, Color::BLACK);
        assert!(ctx.commands.is_empty());
        MarkerSymbol::Circle.draw(&mut ctx, (f32::NAN, 0.0), 8.0, Color::BLACK);
        assert!(ctx.commands.is_empty());
    }

    #[test]
    fn bar_and_interval_symbols_draw_and_ignore_degenerate() {
        for symbol in [
            BarSymbol::Rect,
            BarSymbol::RoundRect,
            BarSymbol::Triangle,
            BarSymbol::Diamond,
            BarSymbol::Line,
        ] {
            let mut ctx = MemoryChartContext::default();
            symbol.draw(&mut ctx, 10.0, 10.0, 20.0, 30.0, Color::BLACK);
            assert!(!ctx.commands.is_empty(), "{symbol:?} should draw");
        }
        for symbol in [IntervalBar::Bar, IntervalBar::Box, IntervalBar::HLine] {
            let mut ctx = MemoryChartContext::default();
            symbol.draw(&mut ctx, 10.0, 10.0, 20.0, 30.0, Color::BLACK);
            assert!(!ctx.commands.is_empty(), "{symbol:?} should draw");
        }
        let mut ctx = MemoryChartContext::default();
        BarSymbol::Rect.draw(&mut ctx, 10.0, 10.0, 10.0, 30.0, Color::BLACK);
        IntervalBar::Bar.draw(&mut ctx, f32::NAN, 0.0, 1.0, 1.0, Color::BLACK);
        assert!(ctx.commands.is_empty());
    }

    #[test]
    fn vector_symbols_draw_and_handle_zero_length() {
        for symbol in [VectorSymbol::Arrow, VectorSymbol::Feather, VectorSymbol::Rectangle] {
            let mut ctx = MemoryChartContext::default();
            symbol.draw(&mut ctx, (10.0, 10.0), (40.0, 30.0), 1.5, Color::BLACK);
            assert!(!ctx.commands.is_empty(), "{symbol:?} should draw");
        }
        let mut ctx = MemoryChartContext::default();
        VectorSymbol::Arrow.draw(&mut ctx, (5.0, 5.0), (5.0, 5.0), 1.0, Color::BLACK);
        assert!(ctx.commands.iter().any(|c| c.starts_with("circle:")));
        let mut ctx = MemoryChartContext::default();
        VectorSymbol::Arrow.draw(&mut ctx, (f32::NAN, 0.0), (1.0, 1.0), 1.0, Color::BLACK);
        assert!(ctx.commands.is_empty());
    }
}
