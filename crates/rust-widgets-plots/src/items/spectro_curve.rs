// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Value-coloured point curve: each sample is coloured by its scalar value
//! through a [`ColorMap`].

use rust_widgets::core::Color;

use crate::base::{ColorMap, ColorMapPreset};
use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

pub use super::symbols::MarkerSymbol;
use super::util::{bounds_from_points, format_number, map_inside, nearest_point, DirtyFlag};

/// One spectro-curve sample with a position and a value used for colouring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectroPoint {
    /// Horizontal position.
    pub x: f64,
    /// Vertical position.
    pub y: f64,
    /// Value mapped through the colour map.
    pub value: f64,
}

impl SpectroPoint {
    /// Creates a spectro point.
    pub fn new(x: f64, y: f64, value: f64) -> Self {
        Self { x, y, value }
    }

    /// Whether all three fields are finite.
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.value.is_finite()
    }
}

/// A curve whose markers and line segments are coloured by each sample's value.
pub struct SpectroCurveItem {
    title: String,
    visible: bool,
    points: Vec<SpectroPoint>,
    color_map: Box<dyn ColorMap>,
    value_range: Option<(f64, f64)>,
    symbol: MarkerSymbol,
    symbol_size: f32,
    line_width: f32,
    show_line: bool,
    show_symbols: bool,
    dirty: DirtyFlag,
}

impl SpectroCurveItem {
    /// Creates a value-coloured curve using the viridis preset.
    pub fn new(title: impl Into<String>, points: Vec<SpectroPoint>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            points,
            color_map: Box::new(ColorMapPreset::Viridis.linear()),
            value_range: None,
            symbol: MarkerSymbol::Circle,
            symbol_size: 6.0,
            line_width: 1.5,
            show_line: true,
            show_symbols: true,
            dirty: DirtyFlag::new(),
        }
    }

    /// Replaces the sample points.
    pub fn set_points(&mut self, points: Vec<SpectroPoint>) {
        self.points = points;
        self.dirty.mark();
    }

    /// The sample points.
    pub fn points(&self) -> &[SpectroPoint] {
        &self.points
    }

    /// Sets the colour map used to colour values.
    pub fn set_color_map(&mut self, color_map: Box<dyn ColorMap>) {
        self.color_map = color_map;
        self.dirty.mark();
    }

    /// Builder helper for the colour map.
    pub fn with_color_map(mut self, color_map: Box<dyn ColorMap>) -> Self {
        self.set_color_map(color_map);
        self
    }

    /// Sets a preset colour map.
    pub fn set_preset(&mut self, preset: ColorMapPreset) {
        self.color_map = Box::new(preset.linear());
        self.dirty.mark();
    }

    /// Overrides the value range used for colour normalisation.
    pub fn set_value_range(&mut self, range: Option<(f64, f64)>) {
        self.value_range = range.and_then(|(lo, hi)| {
            if lo.is_finite() && hi.is_finite() {
                Some(if lo <= hi { (lo, hi) } else { (hi, lo) })
            } else {
                None
            }
        });
        self.dirty.mark();
    }

    /// Builder helper for the value range.
    pub fn with_value_range(mut self, lo: f64, hi: f64) -> Self {
        self.set_value_range(Some((lo, hi)));
        self
    }

    /// Sets the marker symbol.
    pub fn set_symbol(&mut self, symbol: MarkerSymbol) {
        self.symbol = symbol;
        self.dirty.mark();
    }

    /// Builder helper for the marker symbol.
    pub fn with_symbol(mut self, symbol: MarkerSymbol) -> Self {
        self.set_symbol(symbol);
        self
    }

    /// Sets the marker size in pixels.
    pub fn set_symbol_size(&mut self, size: f32) {
        self.symbol_size = if size.is_finite() { size.max(1.0) } else { 6.0 };
        self.dirty.mark();
    }

    /// Sets the connecting line width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    /// Enables or disables the connecting line.
    pub fn set_show_line(&mut self, show: bool) {
        self.show_line = show;
        self.dirty.mark();
    }

    /// Enables or disables markers.
    pub fn set_show_symbols(&mut self, show: bool) {
        self.show_symbols = show;
        self.dirty.mark();
    }

    fn finite_points(&self) -> Vec<SpectroPoint> {
        self.points.iter().copied().filter(|p| p.is_finite()).collect()
    }

    fn resolved_bounds(&self, finite: &[SpectroPoint]) -> Option<(f64, f64)> {
        if let Some((lo, hi)) = self.value_range {
            return Some((lo, hi));
        }
        let first = finite.first()?;
        let mut lo = first.value;
        let mut hi = first.value;
        for point in &finite[1..] {
            lo = lo.min(point.value);
            hi = hi.max(point.value);
        }
        Some((lo, hi))
    }

    /// The colour assigned to `value`, using the configured map and range.
    pub fn color_for_value(&self, value: f64) -> Color {
        let finite = self.finite_points();
        let bounds = self.resolved_bounds(&finite);
        let normalized = normalize_value(value, bounds);
        self.color_map.color(normalized)
    }
}

fn normalize_value(value: f64, bounds: Option<(f64, f64)>) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    let Some((lo, hi)) = bounds else {
        return 0.5;
    };
    let span = hi - lo;
    if span.is_finite() && span > 0.0 {
        ((value - lo) / span).clamp(0.0, 1.0)
    } else {
        0.5
    }
}

impl PlotItem for SpectroCurveItem {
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
        let points: Vec<(f64, f64)> = finite.iter().map(|p| (p.x, p.y)).collect();
        bounds_from_points(&points)
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        let finite = self.finite_points();
        if finite.is_empty() {
            return None;
        }
        let points: Vec<(f64, f64)> = finite.iter().map(|p| (p.x, p.y)).collect();
        let (index, distance) = nearest_point(&points, x, y)?;
        let bounds = bounds_from_points(&points)?;
        let span = bounds.2.abs().max(bounds.3.abs()).max(1.0);
        if distance > span * 0.05 {
            return None;
        }
        let point = finite[index];
        let prefix = if self.title.is_empty() { "point" } else { self.title.as_str() };
        Some(format!(
            "{}: ({}, {}) = {}",
            prefix,
            format_number(point.x),
            format_number(point.y),
            format_number(point.value)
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
        let bounds = self.resolved_bounds(&finite);
        if self.show_line && finite.len() >= 2 {
            for pair in finite.windows(2) {
                let a = &pair[0];
                let b = &pair[1];
                let Some((p0, p1)) = mapper.clip_segment((a.x, a.y), (b.x, b.y)) else {
                    continue;
                };
                let mid_value = (a.value + b.value) * 0.5;
                let color = self.color_map.color(normalize_value(mid_value, bounds));
                ctx.draw_line(
                    crate::engine::mapper::to_core_point(p0),
                    crate::engine::mapper::to_core_point(p1),
                    self.line_width,
                    color,
                );
            }
        }
        if self.show_symbols {
            for point in &finite {
                let Some(mapped) = map_inside(mapper, point.x, point.y) else {
                    continue;
                };
                let color = self.color_map.color(normalize_value(point.value, bounds));
                self.symbol.draw(ctx, mapped, self.symbol_size, color);
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for SpectroCurveItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpectroCurveItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("points", &self.points)
            .field("value_range", &self.value_range)
            .field("symbol", &self.symbol)
            .field("symbol_size", &self.symbol_size)
            .field("line_width", &self.line_width)
            .field("show_line", &self.show_line)
            .field("show_symbols", &self.show_symbols)
            .field("dirty", &self.dirty)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{Interval, RgbColorMap};
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &SpectroCurveItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = SpectroCurveItem::new("empty", vec![]);
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());

        let single = SpectroCurveItem::new("single", vec![SpectroPoint::new(5.0, 5.0, 3.0)]);
        let cmds = commands(&single);
        assert_eq!(cmds.len(), 1, "single point draws one marker");
        assert!(single.bounding_rect().is_some());

        let out = SpectroCurveItem::new(
            "out",
            vec![SpectroPoint::new(100.0, 100.0, 1.0), SpectroPoint::new(200.0, 50.0, 2.0)],
        );
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn value_colouring_endpoints() {
        let item = SpectroCurveItem::new(
            "spectro",
            vec![SpectroPoint::new(1.0, 1.0, 0.0), SpectroPoint::new(5.0, 5.0, 1.0)],
        )
        .with_color_map(Box::new(RgbColorMap::new(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255))));
        let low = item.color_for_value(0.0);
        let high = item.color_for_value(1.0);
        assert_eq!((low.r, low.g, low.b), (0, 0, 0));
        assert_eq!((high.r, high.g, high.b), (255, 255, 255));
        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let text = svg.to_svg_string();
        assert!(text.contains("#000000"), "{text}");
        assert!(text.contains("#FFFFFF"), "{text}");
    }

    #[test]
    fn lines_symbols_and_tooltip() {
        let mut item = SpectroCurveItem::new(
            "spectro",
            vec![
                SpectroPoint::new(1.0, 2.0, 10.0),
                SpectroPoint::new(4.0, 7.0, 20.0),
                SpectroPoint::new(8.0, 3.0, 30.0),
            ],
        )
        .with_symbol(MarkerSymbol::Diamond)
        .with_value_range(0.0, 40.0);
        item.set_symbol_size(8.0);
        item.set_line_width(2.0);
        let cmds = commands(&item);
        assert!(cmds.iter().filter(|c| c.starts_with("line:")).count() == 2);
        assert!(cmds.iter().filter(|c| c.starts_with("polygon:")).count() == 3);
        assert_eq!(item.tooltip(1.0, 2.0).as_deref(), Some("spectro: (1, 2) = 10"));
        item.set_show_line(false);
        item.set_show_symbols(false);
        assert!(commands(&item).is_empty());
        item.set_preset(ColorMapPreset::Plasma);
        assert!(item.color_for_value(20.0).a > 0);
    }
}
