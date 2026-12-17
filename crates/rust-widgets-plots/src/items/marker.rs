// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Point/text marker and arrow marker items.

use rust_widgets::core::{Color, Point};

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

pub use super::symbols::{MarkerSymbol, VectorSymbol};
use super::util::{
    bounds_from_points, clamp_to_canvas, format_number, map_inside, nearest_point, DirtyFlag,
};

/// One marker at a data-space position with an optional text label.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    /// Horizontal data position.
    pub x: f64,
    /// Vertical data position.
    pub y: f64,
    /// Optional text drawn beside the marker.
    pub label: Option<String>,
}

impl Marker {
    /// Creates an unlabelled marker.
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y, label: None }
    }

    /// Creates a labelled marker.
    pub fn labelled(x: f64, y: f64, label: impl Into<String>) -> Self {
        Self { x, y, label: Some(label.into()) }
    }

    /// Whether the position is finite.
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// A marker item drawing one or more [`Marker`] points, optional symbols and labels.
pub struct MarkerItem {
    title: String,
    visible: bool,
    markers: Vec<Marker>,
    symbol: MarkerSymbol,
    size: f32,
    color: Color,
    text_color: Color,
    font_size: f32,
    dirty: DirtyFlag,
}

impl MarkerItem {
    /// Creates a marker item with a single unlabelled marker.
    pub fn new(title: impl Into<String>, x: f64, y: f64) -> Self {
        Self::from_markers(title, vec![Marker::new(x, y)])
    }

    /// Creates a marker item from explicit markers.
    pub fn from_markers(title: impl Into<String>, markers: Vec<Marker>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            markers,
            symbol: MarkerSymbol::Circle,
            size: 6.0,
            color: Color::rgb(214, 39, 40),
            text_color: Color::rgb(30, 30, 30),
            font_size: 10.0,
            dirty: DirtyFlag::new(),
        }
    }

    /// Replaces the markers.
    pub fn set_markers(&mut self, markers: Vec<Marker>) {
        self.markers = markers;
        self.dirty.mark();
    }

    /// The markers.
    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    /// Appends a marker.
    pub fn add_marker(&mut self, marker: Marker) {
        self.markers.push(marker);
        self.dirty.mark();
    }

    /// Builder helper that appends a marker.
    pub fn with_marker(mut self, marker: Marker) -> Self {
        self.add_marker(marker);
        self
    }

    /// Sets the label of the first marker, creating a marker when empty is not desired.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        if let Some(first) = self.markers.first_mut() {
            first.label = Some(label.into());
        }
        self.dirty.mark();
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
    pub fn set_size(&mut self, size: f32) {
        self.size = if size.is_finite() { size.max(1.0) } else { 6.0 };
        self.dirty.mark();
    }

    /// Sets the marker colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Builder helper for the marker colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Sets the text label colour.
    pub fn set_text_color(&mut self, color: Color) {
        self.text_color = color;
        self.dirty.mark();
    }

    /// Sets the label font size.
    pub fn set_font_size(&mut self, size: f32) {
        self.font_size = if size.is_finite() { size.max(1.0) } else { 10.0 };
        self.dirty.mark();
    }

    fn finite_markers(&self) -> Vec<&Marker> {
        self.markers.iter().filter(|m| m.is_finite()).collect()
    }
}

impl PlotItem for MarkerItem {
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
        let finite = self.finite_markers();
        let points: Vec<(f64, f64)> = finite.iter().map(|m| (m.x, m.y)).collect();
        bounds_from_points(&points)
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn legend_color(&self) -> Option<Color> {
        Some(self.color)
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        let finite = self.finite_markers();
        if finite.is_empty() {
            return None;
        }
        let points: Vec<(f64, f64)> = finite.iter().map(|m| (m.x, m.y)).collect();
        let (index, distance) = nearest_point(&points, x, y)?;
        let bounds = bounds_from_points(&points)?;
        let span = bounds.2.abs().max(bounds.3.abs()).max(1.0);
        if distance > span * 0.05 {
            return None;
        }
        let marker = finite[index];
        let name = marker
            .label
            .as_deref()
            .filter(|label| !label.is_empty())
            .or({
                if self.title.is_empty() {
                    None
                } else {
                    Some(self.title.as_str())
                }
            })
            .unwrap_or("marker");
        Some(format!("{}: ({}, {})", name, format_number(marker.x), format_number(marker.y)))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let canvas = mapper.canvas();
        for marker in self.finite_markers() {
            let Some(mapped) = map_inside(mapper, marker.x, marker.y) else {
                continue;
            };
            self.symbol.draw(ctx, mapped, self.size, self.color);
            if let Some(label) = marker.label.as_deref().filter(|l| !l.is_empty()) {
                let position = clamp_to_canvas(
                    canvas,
                    (mapped.0 + self.size * 0.75, mapped.1 - self.size * 0.75),
                )
                .map(|p| Point::from_f32(p.0, p.1))
                .unwrap_or_else(|| Point::from_f32(mapped.0, mapped.1));
                ctx.draw_text(label, position, self.font_size, self.text_color);
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for MarkerItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkerItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("markers", &self.markers)
            .field("symbol", &self.symbol)
            .field("size", &self.size)
            .field("color", &self.color)
            .field("text_color", &self.text_color)
            .field("font_size", &self.font_size)
            .field("dirty", &self.dirty)
            .finish()
    }
}

/// An arrow annotation marker from one data-space point to another.
pub struct ArrowMarkerItem {
    title: String,
    visible: bool,
    start: Option<(f64, f64)>,
    end: Option<(f64, f64)>,
    label: Option<String>,
    color: Color,
    line_width: f32,
    label_color: Color,
    font_size: f32,
    dirty: DirtyFlag,
}

impl ArrowMarkerItem {
    /// Creates an arrow marker between `start` and `end` in data space.
    pub fn new(title: impl Into<String>, start: (f64, f64), end: (f64, f64)) -> Self {
        Self {
            title: title.into(),
            visible: true,
            start: Some(start),
            end: Some(end),
            label: None,
            color: Color::rgb(70, 70, 70),
            line_width: 1.5,
            label_color: Color::rgb(30, 30, 30),
            font_size: 10.0,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates an arrow marker with four endpoint coordinates.
    pub fn from_coords(title: impl Into<String>, x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Self::new(title, (x0, y0), (x1, y1))
    }

    /// Creates an empty arrow marker with no endpoints.
    pub fn empty(title: impl Into<String>) -> Self {
        let mut item = Self::new(title, (0.0, 0.0), (0.0, 0.0));
        item.start = None;
        item.end = None;
        item
    }

    /// Replaces both endpoints.
    pub fn set_arrow(&mut self, start: (f64, f64), end: (f64, f64)) {
        self.start = Some(start);
        self.end = Some(end);
        self.dirty.mark();
    }

    /// Clears both endpoints.
    pub fn clear(&mut self) {
        self.start = None;
        self.end = None;
        self.dirty.mark();
    }

    /// Sets the optional label drawn near the arrow head.
    pub fn set_label(&mut self, label: Option<String>) {
        self.label = label;
        self.dirty.mark();
    }

    /// Builder helper for the label.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.set_label(Some(label.into()));
        self
    }

    /// Sets the arrow colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Builder helper for the arrow colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Sets the arrow stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    /// Sets the label colour.
    pub fn set_label_color(&mut self, color: Color) {
        self.label_color = color;
        self.dirty.mark();
    }

    /// Sets the label font size.
    pub fn set_font_size(&mut self, size: f32) {
        self.font_size = if size.is_finite() { size.max(1.0) } else { 10.0 };
        self.dirty.mark();
    }

    pub(crate) fn endpoints(&self) -> Option<((f64, f64), (f64, f64))> {
        let start = self.start?;
        let end = self.end?;
        if start.0.is_finite() && start.1.is_finite() && end.0.is_finite() && end.1.is_finite() {
            Some((start, end))
        } else {
            None
        }
    }
}

impl PlotItem for ArrowMarkerItem {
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
        let (start, end) = self.endpoints()?;
        let min_x = start.0.min(end.0);
        let min_y = start.1.min(end.1);
        Some((min_x, min_y, (end.0 - start.0).abs(), (end.1 - start.1).abs()))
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
        let (start, end) = self.endpoints()?;
        let dx = end.0 - start.0;
        let dy = end.1 - start.1;
        let length_sq = dx * dx + dy * dy;
        let progress = if length_sq > f64::EPSILON {
            (((x - start.0) * dx + (y - start.1) * dy) / length_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let proj_x = start.0 + dx * progress;
        let proj_y = start.1 + dy * progress;
        let distance = ((x - proj_x).powi(2) + (y - proj_y).powi(2)).sqrt();
        let tolerance = (dx.abs().max(dy.abs()) * 0.1).max(0.1);
        if distance > tolerance {
            return None;
        }
        let prefix = if self.title.is_empty() { "arrow" } else { self.title.as_str() };
        Some(format!(
            "{}: ({}, {}) -> ({}, {})",
            prefix,
            format_number(start.0),
            format_number(start.1),
            format_number(end.0),
            format_number(end.1)
        ))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let Some((start, end)) = self.endpoints() else {
            return;
        };
        let Some((p0, p1)) = mapper.clip_segment(start, end) else {
            return;
        };
        VectorSymbol::Arrow.draw(ctx, p0, p1, self.line_width, self.color);
        if let Some(label) = self.label.as_deref().filter(|l| !l.is_empty()) {
            let canvas = mapper.canvas();
            let position = clamp_to_canvas(canvas, (p1.0 + 4.0, p1.1 - 4.0))
                .map(|p| Point::from_f32(p.0, p.1))
                .unwrap_or_else(|| Point::from_f32(p1.0, p1.1));
            ctx.draw_text(label, position, self.font_size, self.label_color);
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for ArrowMarkerItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArrowMarkerItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("start", &self.start)
            .field("end", &self.end)
            .field("label", &self.label)
            .field("color", &self.color)
            .field("line_width", &self.line_width)
            .field("label_color", &self.label_color)
            .field("font_size", &self.font_size)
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

    fn marker_commands(item: &MarkerItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    fn arrow_commands(item: &ArrowMarkerItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn marker_empty_single_and_out_of_range() {
        let empty = MarkerItem::from_markers("empty", Vec::new());
        assert!(marker_commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(1.0, 1.0).is_none());

        let single = MarkerItem::new("single", 5.0, 5.0);
        assert_eq!(marker_commands(&single).len(), 1);
        assert_eq!(single.bounding_rect(), Some((5.0, 5.0, 0.0, 0.0)));

        let out = MarkerItem::new("out", 100.0, 100.0);
        assert!(marker_commands(&out).is_empty());
    }

    #[test]
    fn marker_labels_symbols_and_tooltip() {
        let mut item = MarkerItem::from_markers(
            "markers",
            vec![Marker::labelled(2.0, 3.0, "A"), Marker::new(7.0, 6.0)],
        )
        .with_symbol(MarkerSymbol::Star)
        .with_color(Color::rgb(1, 2, 3))
        .with_label("ignored-builder-on-first");
        item.set_size(7.0);
        item.set_text_color(Color::BLACK);
        item.set_font_size(12.0);
        item.add_marker(Marker::new(4.0, 8.0));
        let cmds = marker_commands(&item);
        assert_eq!(cmds.iter().filter(|c| c.starts_with("polygon:")).count(), 3);
        assert_eq!(cmds.iter().filter(|c| c.starts_with("text:")).count(), 1);
        assert_eq!(item.tooltip(2.0, 3.0).as_deref(), Some("ignored-builder-on-first: (2, 3)"));
        assert_eq!(item.markers().len(), 3);
        item.set_markers(vec![Marker::new(5.0, 5.0)]);
        assert_eq!(item.markers().len(), 1);
    }

    #[test]
    fn arrow_empty_single_and_out_of_range() {
        let empty = ArrowMarkerItem::empty("empty");
        assert!(arrow_commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(1.0, 1.0).is_none());

        let zero = ArrowMarkerItem::new("zero", (5.0, 5.0), (5.0, 5.0));
        assert_eq!(arrow_commands(&zero).len(), 1, "zero arrow draws a dot");
        assert_eq!(zero.bounding_rect(), Some((5.0, 5.0, 0.0, 0.0)));

        let out = ArrowMarkerItem::new("out", (100.0, 100.0), (120.0, 120.0));
        assert!(arrow_commands(&out).is_empty());
    }

    #[test]
    fn arrow_draws_head_and_label_and_tooltip() {
        let mut item = ArrowMarkerItem::from_coords("arrow", 2.0, 2.0, 8.0, 8.0)
            .with_color(Color::rgb(20, 30, 40))
            .with_label("head");
        item.set_line_width(2.0);
        item.set_label_color(Color::BLACK);
        item.set_font_size(11.0);
        let cmds = arrow_commands(&item);
        assert!(cmds.iter().any(|c| c.starts_with("line:")));
        assert!(cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(cmds.iter().any(|c| c.starts_with("text:head@")));
        assert!(item.tooltip(5.0, 5.0).is_some());
        assert!(item.tooltip(1.0, 9.0).is_none());
        assert_eq!(item.bounding_rect(), Some((2.0, 2.0, 6.0, 6.0)));
        assert_eq!(item.legend_label(), Some("arrow"));
        item.set_visible(false);
        assert!(arrow_commands(&item).is_empty());
        item.set_visible(true);
        item.set_arrow((1.0, 1.0), (3.0, 3.0));
        item.clear();
        assert!(arrow_commands(&item).is_empty());
    }
}
