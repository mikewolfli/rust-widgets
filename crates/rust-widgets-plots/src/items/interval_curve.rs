// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Interval curve item: an upper/lower bound band and/or interval bars.

use rust_widgets::core::Color;

use crate::base::Interval;
use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

pub use super::symbols::IntervalBar;
use super::util::{
    category_half_width, clamp_to_canvas, draw_pixel_polyline, format_number, is_finite_point,
    with_alpha, BoundsAccumulator, DirtyFlag,
};

/// One interval-curve sample: `x` with a lower and upper bound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntervalPoint {
    /// Horizontal position.
    pub x: f64,
    /// Lower bound of the interval.
    pub lower: f64,
    /// Upper bound of the interval.
    pub upper: f64,
}

impl IntervalPoint {
    /// Creates a sample, ordering `lower` and `upper`.
    pub fn new(x: f64, lower: f64, upper: f64) -> Self {
        let (lower, upper) = if lower <= upper { (lower, upper) } else { (upper, lower) };
        Self { x, lower, upper }
    }

    /// Creates a sample from an x position and a vertical [`Interval`].
    pub fn from_interval(x: f64, interval: Interval) -> Self {
        Self { x, lower: interval.min, upper: interval.max }
    }

    /// Whether all fields are finite.
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.lower.is_finite() && self.upper.is_finite()
    }
}

/// Rendering style of an [`IntervalCurveItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IntervalCurveStyle {
    /// Filled band between the lower and upper bounds, with outlines.
    #[default]
    Band,
    /// One interval bar per sample.
    Bars,
    /// Both the filled band and interval bars.
    Both,
}

/// A curve item that shows an uncertainty band and/or interval bars.
pub struct IntervalCurveItem {
    title: String,
    visible: bool,
    points: Vec<IntervalPoint>,
    style: IntervalCurveStyle,
    line_color: Color,
    fill_color: Color,
    line_width: f32,
    bar_width: f64,
    symbol: IntervalBar,
    dirty: DirtyFlag,
}

impl IntervalCurveItem {
    /// Creates an interval curve from samples.
    pub fn new(title: impl Into<String>, points: Vec<IntervalPoint>) -> Self {
        let line_color = Color::rgb(31, 119, 180);
        Self {
            title: title.into(),
            visible: true,
            points,
            style: IntervalCurveStyle::Band,
            line_color,
            fill_color: with_alpha(line_color, 96),
            line_width: 1.5,
            bar_width: 0.5,
            symbol: IntervalBar::HLine,
            dirty: DirtyFlag::new(),
        }
    }

    /// Sets the sample points.
    pub fn set_points(&mut self, points: Vec<IntervalPoint>) {
        self.points = points;
        self.dirty.mark();
    }

    /// The sample points.
    pub fn points(&self) -> &[IntervalPoint] {
        &self.points
    }

    /// Sets the rendering style.
    pub fn set_style(&mut self, style: IntervalCurveStyle) {
        self.style = style;
        self.dirty.mark();
    }

    /// Builder helper for the rendering style.
    pub fn with_style(mut self, style: IntervalCurveStyle) -> Self {
        self.set_style(style);
        self
    }

    /// Sets the outline/marker colour.
    pub fn set_line_color(&mut self, color: Color) {
        self.line_color = color;
        self.dirty.mark();
    }

    /// Sets the band/bar fill colour.
    pub fn set_fill_color(&mut self, color: Color) {
        self.fill_color = color;
        self.dirty.mark();
    }

    /// Builder helper for the fill colour.
    pub fn with_fill_color(mut self, color: Color) -> Self {
        self.set_fill_color(color);
        self
    }

    /// Sets the outline width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    /// Sets the interval bar width fraction (`0.05..=1.0` of category spacing).
    pub fn set_bar_width(&mut self, fraction: f64) {
        self.bar_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.5 };
        self.dirty.mark();
    }

    /// Sets the interval bar symbol.
    pub fn set_symbol(&mut self, symbol: IntervalBar) {
        self.symbol = symbol;
        self.dirty.mark();
    }

    /// Builder helper for the interval bar symbol.
    pub fn with_symbol(mut self, symbol: IntervalBar) -> Self {
        self.set_symbol(symbol);
        self
    }

    fn finite_points(&self) -> Vec<IntervalPoint> {
        self.points.iter().copied().filter(|p| p.is_finite()).collect()
    }

    fn draw_band(
        &self,
        points: &[IntervalPoint],
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        if points.len() < 2 {
            return;
        }
        let mut polygon: Vec<(f64, f64)> = Vec::with_capacity(points.len() * 2);
        for point in points {
            polygon.push((point.x, point.upper));
        }
        for point in points.iter().rev() {
            polygon.push((point.x, point.lower));
        }
        let clipped = mapper.clip_polygon(&polygon);
        if clipped.len() >= 3 {
            let core: Vec<_> =
                clipped.iter().map(|p| crate::engine::mapper::to_core_point(*p)).collect();
            ctx.draw_polygon(&core, self.fill_color);
        }
        let upper: Vec<(f64, f64)> = points.iter().map(|p| (p.x, p.upper)).collect();
        let lower: Vec<(f64, f64)> = points.iter().map(|p| (p.x, p.lower)).collect();
        for line in [upper, lower] {
            for run in mapper.split_polyline(&line) {
                draw_pixel_polyline(ctx, &run, self.line_width, self.line_color);
            }
        }
    }

    fn draw_bars(
        &self,
        points: &[IntervalPoint],
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let xs: Vec<f64> = points.iter().map(|p| p.x).collect();
        let half = category_half_width(&xs, self.bar_width);
        if !half.is_finite() || half <= 0.0 {
            return;
        }
        let canvas = mapper.canvas();
        for point in points {
            let Some(a) = mapper.map(point.x - half, point.lower) else { continue };
            let Some(b) = mapper.map(point.x + half, point.upper) else { continue };
            let Some(a) = clamp_to_canvas(canvas, a) else { continue };
            let Some(b) = clamp_to_canvas(canvas, b) else { continue };
            self.symbol.draw(ctx, a.0, a.1, b.0, b.1, self.fill_color);
        }
    }
}

impl PlotItem for IntervalCurveItem {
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
        let finite = self.finite_points();
        if finite.is_empty() {
            return None;
        }
        let mut bounds = BoundsAccumulator::new();
        for point in finite {
            bounds.add_point(point.x, point.lower);
            bounds.add_point(point.x, point.upper);
        }
        bounds.finish()
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let finite = self.finite_points();
        if finite.is_empty() {
            return None;
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        for point in &finite {
            min_x = min_x.min(point.x);
            max_x = max_x.max(point.x);
        }
        let tolerance = ((max_x - min_x).abs() * 0.05).max(1e-9);
        let mut best: Option<(IntervalPoint, f64)> = None;
        for point in finite {
            if !is_finite_point((point.x, point.lower)) {
                continue;
            }
            let distance = (point.x - x).abs();
            if best.is_none_or(|(_, current)| distance < current) {
                best = Some((point, distance));
            }
        }
        let (point, distance) = best?;
        if distance > tolerance {
            return None;
        }
        let prefix = if self.title.is_empty() { "interval" } else { self.title.as_str() };
        Some(format!(
            "{}: x={} [{}, {}]",
            prefix,
            format_number(point.x),
            format_number(point.lower),
            format_number(point.upper)
        ))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let finite = self.finite_points();
        if finite.is_empty() {
            return;
        }
        match self.style {
            IntervalCurveStyle::Band => self.draw_band(&finite, mapper, ctx),
            IntervalCurveStyle::Bars => self.draw_bars(&finite, mapper, ctx),
            IntervalCurveStyle::Both => {
                self.draw_band(&finite, mapper, ctx);
                self.draw_bars(&finite, mapper, ctx);
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for IntervalCurveItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntervalCurveItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("points", &self.points)
            .field("style", &self.style)
            .field("line_color", &self.line_color)
            .field("fill_color", &self.fill_color)
            .field("line_width", &self.line_width)
            .field("bar_width", &self.bar_width)
            .field("symbol", &self.symbol)
            .field("dirty", &self.dirty)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &IntervalCurveItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = IntervalCurveItem::new("empty", vec![]);
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());

        let single = IntervalCurveItem::new("single", vec![IntervalPoint::new(5.0, 4.0, 6.0)]);
        assert!(commands(&single).is_empty(), "a one-point band has no area");
        assert!(single.bounding_rect().is_some());
        let single_bars = single.with_style(IntervalCurveStyle::Bars);
        assert!(!commands(&single_bars).is_empty());

        let out = IntervalCurveItem::new(
            "out",
            vec![IntervalPoint::new(100.0, 100.0, 110.0), IntervalPoint::new(120.0, 120.0, 130.0)],
        );
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn band_and_bars_styles_produce_expected_commands() {
        let points = vec![
            IntervalPoint::new(1.0, 2.0, 5.0),
            IntervalPoint::new(5.0, 3.0, 7.0),
            IntervalPoint::new(8.0, 1.0, 4.0),
        ];
        let band = IntervalCurveItem::new("band", points.clone());
        let band_cmds = commands(&band);
        assert!(band_cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(band_cmds.iter().any(|c| c.starts_with("path:")));

        let bars = IntervalCurveItem::new("bars", points.clone())
            .with_style(IntervalCurveStyle::Bars)
            .with_symbol(IntervalBar::Bar);
        assert_eq!(commands(&bars).len(), 3);

        let both = IntervalCurveItem::new("both", points)
            .with_style(IntervalCurveStyle::Both)
            .with_fill_color(Color::rgb(1, 2, 3));
        let both_cmds = commands(&both);
        assert!(both_cmds.len() > band_cmds.len());
    }

    #[test]
    fn ordering_tooltip_and_setters() {
        let point = IntervalPoint::new(2.0, 9.0, 1.0);
        assert_eq!((point.lower, point.upper), (1.0, 9.0));
        let mut item = IntervalCurveItem::new(
            "iv",
            vec![IntervalPoint::new(2.0, 1.0, 9.0), IntervalPoint::new(8.0, 2.0, 6.0)],
        );
        item.set_line_width(2.0);
        item.set_bar_width(0.4);
        item.set_line_color(Color::rgb(10, 20, 30));
        item.set_points(vec![IntervalPoint::new(3.0, 1.0, 2.0)]);
        assert_eq!(item.points().len(), 1);
        item.set_points(vec![IntervalPoint::new(2.0, 1.0, 9.0)]);
        assert_eq!(item.tooltip(2.0, 5.0).as_deref(), Some("iv: x=2 [1, 9]"));
        assert!(item.tooltip(f64::NAN, 1.0).is_none());
    }
}
