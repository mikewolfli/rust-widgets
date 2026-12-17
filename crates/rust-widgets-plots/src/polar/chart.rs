// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar chart container: scales, layout, item registration, tick labels and SVG export.

use core::cell::RefCell;

use rust_widgets::core::{Color, Point, Rect};

use crate::base::Interval;
use crate::engine::svg::SvgChartContext;
use crate::engine::types::ChartContext;

use super::item::PolarItem;
use super::layout::PolarLayout;

/// Height of the title band reserved above the polar canvas.
const TITLE_BAND_HEIGHT: u32 = 20;

/// The inputs that decide the polar tick label texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PolarTickLabelKey {
    radial_min: u64,
    radial_max: u64,
    angular_min: u64,
    angular_max: u64,
    radial_ticks: usize,
    angular_ticks: usize,
    canvas_width: u32,
    canvas_height: u32,
    margin_bits: u32,
}

/// Cached radial and angular tick labels for one [`PolarTickLabelKey`].
#[derive(Debug, Clone, PartialEq)]
struct PolarTickLabelCache {
    key: PolarTickLabelKey,
    radial: Vec<(f64, String)>,
    angular: Vec<(f64, String)>,
}

/// Polar chart container holding radial/angular scales and a z-ordered item registry.
pub struct PolarChart {
    title: String,
    visible: bool,
    canvas: Rect,
    margin: f32,
    radial_scale: Interval,
    angular_scale: Interval,
    radial_ticks: usize,
    angular_ticks: usize,
    items: Vec<Box<dyn PolarItem>>,
    /// The radial and angular tick labels, rebuilt only when the scales or ticks change.
    tick_label_cache: RefCell<Option<PolarTickLabelCache>>,
}

impl PolarChart {
    /// Creates a polar chart with a default `320x320` canvas at the origin.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            canvas: Rect::new(0, 0, 320, 320),
            margin: 12.0,
            radial_scale: Interval::new(0.0, 1.0),
            angular_scale: Interval::new(-std::f64::consts::PI, std::f64::consts::PI),
            radial_ticks: 4,
            angular_ticks: 8,
            items: Vec::new(),
            tick_label_cache: RefCell::new(None),
        }
    }

    /// Creates a polar chart occupying `rect`.
    pub fn from_rect(title: impl Into<String>, rect: Rect) -> Self {
        let mut chart = Self::new(title);
        chart.canvas = rect;
        chart
    }

    /// The chart title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sets the chart title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// Whether the chart paints itself.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Sets whether the chart paints itself.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// The chart rectangle.
    pub fn canvas(&self) -> Rect {
        self.canvas
    }

    /// Sets the chart rectangle.
    pub fn set_canvas(&mut self, rect: Rect) {
        self.canvas = rect;
    }

    /// Builder form of [`Self::set_canvas`].
    pub fn with_canvas(mut self, rect: Rect) -> Self {
        self.canvas = rect;
        self
    }

    /// The margin between the chart rectangle and the square plot area.
    pub fn margin(&self) -> f32 {
        self.margin
    }

    /// Sets the plot margin; negative or non-finite values become `0.0`.
    pub fn set_margin(&mut self, margin: f32) {
        self.margin = if margin.is_finite() && margin > 0.0 { margin } else { 0.0 };
    }

    /// Builder form of [`Self::set_margin`].
    pub fn with_margin(mut self, margin: f32) -> Self {
        self.set_margin(margin);
        self
    }

    /// The radial data scale.
    pub fn radial_scale(&self) -> Interval {
        self.radial_scale
    }

    /// Sets the radial data scale.
    pub fn set_radial_scale(&mut self, scale: Interval) {
        self.radial_scale = scale.normalized();
    }

    /// Builder form of [`Self::set_radial_scale`].
    pub fn with_radial_scale(mut self, scale: Interval) -> Self {
        self.set_radial_scale(scale);
        self
    }

    /// The angular data scale in radians.
    pub fn angular_scale(&self) -> Interval {
        self.angular_scale
    }

    /// Sets the angular data scale.
    pub fn set_angular_scale(&mut self, scale: Interval) {
        self.angular_scale = scale.normalized();
    }

    /// Builder form of [`Self::set_angular_scale`].
    pub fn with_angular_scale(mut self, scale: Interval) -> Self {
        self.set_angular_scale(scale);
        self
    }

    /// Radial and angular tick counts.
    pub fn tick_counts(&self) -> (usize, usize) {
        (self.radial_ticks, self.angular_ticks)
    }

    /// Sets the radial and angular tick counts.
    pub fn set_tick_counts(&mut self, radial: usize, angular: usize) {
        self.radial_ticks = radial;
        self.angular_ticks = angular;
    }

    /// Builder form of [`Self::set_tick_counts`].
    pub fn with_tick_counts(mut self, radial: usize, angular: usize) -> Self {
        self.set_tick_counts(radial, angular);
        self
    }

    /// Computes the current polar layout.
    ///
    /// The plot area is the largest square centred in the chart rectangle after
    /// subtracting `margin` on every side; the title is painted over the top band.
    pub fn layout(&self) -> PolarLayout {
        PolarLayout::new(self.canvas, self.margin, self.radial_scale, self.angular_scale)
    }

    /// Registers an item on top of the existing z order and returns its index.
    pub fn add_item(&mut self, item: Box<dyn PolarItem>) -> usize {
        let index = self.items.len();
        self.items.push(item);
        index
    }

    /// Removes the first item with the given title.
    pub fn remove_item(&mut self, title: &str) -> Option<Box<dyn PolarItem>> {
        let index = self.items.iter().position(|item| item.title() == title)?;
        Some(self.items.remove(index))
    }

    /// Removes the item at `index` when valid.
    pub fn remove_at(&mut self, index: usize) -> Option<Box<dyn PolarItem>> {
        if index < self.items.len() {
            Some(self.items.remove(index))
        } else {
            None
        }
    }

    /// Registered items in z order.
    pub fn items(&self) -> &[Box<dyn PolarItem>] {
        &self.items
    }

    /// Mutable access to registered items in z order.
    pub fn items_mut(&mut self) -> &mut [Box<dyn PolarItem>] {
        &mut self.items
    }

    /// Number of registered items.
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// Whether no items are registered.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Removes all items.
    pub fn clear_items(&mut self) {
        self.items.clear();
    }

    /// Draws the chart into an already-created chart context.
    pub fn draw(&self, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let layout = self.layout();
        self.draw_with_layout(&layout, self.canvas, ctx);
    }

    /// Renders the chart to SVG XML using its canvas size.
    ///
    /// The layout is recomputed at the origin so the exported viewport matches the canvas
    /// dimensions regardless of where the chart sits in its host rectangle.
    pub fn render_svg(&self) -> String {
        let width = self.canvas.width.max(1);
        let height = self.canvas.height.max(1);
        let rect = Rect::new(0, 0, width, height);
        let layout = PolarLayout::new(rect, self.margin, self.radial_scale, self.angular_scale);
        let mut ctx = SvgChartContext::new(width, height);
        if self.visible {
            self.draw_with_layout(&layout, rect, &mut ctx);
        }
        ctx.to_svg_string()
    }

    fn draw_with_layout(&self, layout: &PolarLayout, bounds: Rect, ctx: &mut dyn ChartContext) {
        let (surface, ink) = rust_widgets::style::palette_shared()
            .map(|colors| (colors.background, colors.foreground))
            .unwrap_or((Color::WHITE, Color::BLACK));
        if bounds.width > 0 && bounds.height > 0 {
            ctx.draw_rect(bounds, surface);
        }
        for item in &self.items {
            if item.is_visible() {
                item.draw(layout, ctx);
            }
        }
        self.draw_tick_labels(layout, bounds, ctx, &surface, &ink);
        self.draw_legend(bounds, ctx, &surface, &ink);
        if !self.title.is_empty() && bounds.height > 0 {
            let band =
                Rect::new(bounds.x, bounds.y, bounds.width, TITLE_BAND_HEIGHT.min(bounds.height));
            let width = ctx.measure_text(&self.title, 13.0);
            let x = bounds.x as f32 + (bounds.width as f32 - width).max(0.0) * 0.5;
            let line = ctx.text_line(band, 13.0);
            ctx.draw_text_bold(&self.title, Point::from_f32(x, line.y as f32), 13.0, ink);
        }
    }

    fn draw_legend(&self, bounds: Rect, ctx: &mut dyn ChartContext, surface: &Color, ink: &Color) {
        let entries: Vec<(&str, Color)> = self
            .items
            .iter()
            .filter(|item| item.is_visible())
            .filter_map(|item| {
                let label = item.legend_label()?;
                let color = item.legend_color()?;
                (!label.is_empty()).then_some((label, color))
            })
            .collect();
        if entries.is_empty() || bounds.height == 0 {
            return;
        }
        let font_size = 10.0_f32;
        let swatch = 8.0_f32;
        let gap = 6.0_f32;
        let spacing = 14.0_f32;
        let widths: Vec<f32> = entries
            .iter()
            .map(|(label, _)| swatch + gap + ctx.measure_text(label, font_size))
            .collect();
        let total: f32 =
            widths.iter().sum::<f32>() + spacing * entries.len().saturating_sub(1) as f32;
        let mut x = bounds.x as f32 + (bounds.width as f32 - total).max(0.0) * 0.5;
        let y = bounds.y as f32 + bounds.height as f32 - 16.0;
        let label_color = surface.blend(ink, 0.85);
        for ((label, color), width) in entries.iter().zip(&widths) {
            ctx.draw_rect(
                Rect::new(x.round() as i32, y.round() as i32, swatch as u32, swatch as u32),
                *color,
            );
            ctx.draw_text(label, Point::from_f32(x + swatch + gap, y), font_size, label_color);
            x += width + spacing;
        }
    }

    fn draw_tick_labels(
        &self,
        layout: &PolarLayout,
        bounds: Rect,
        ctx: &mut dyn ChartContext,
        surface: &Color,
        ink: &Color,
    ) {
        let (cx, cy) = layout.center();
        let radius = layout.radius_px();
        let font_size = 9.0_f32;
        let min_x = bounds.x as f32 + 2.0;
        let max_x = (bounds.x + bounds.width as i32) as f32 - 2.0;
        let min_y = bounds.y as f32 + 2.0;
        let max_y = (bounds.y + bounds.height as i32) as f32 - 2.0 - font_size;
        let radial_scale = layout.radial_scale();
        let angular_scale = layout.angular_scale();
        let key = PolarTickLabelKey {
            radial_min: radial_scale.min.to_bits(),
            radial_max: radial_scale.max.to_bits(),
            angular_min: angular_scale.min.to_bits(),
            angular_max: angular_scale.max.to_bits(),
            radial_ticks: self.radial_ticks,
            angular_ticks: self.angular_ticks,
            canvas_width: bounds.width,
            canvas_height: bounds.height,
            margin_bits: self.margin.to_bits(),
        };
        // The labels are a pure function of the key, so a still chart reuses the strings
        // instead of formatting one per tick per frame.
        let mut cache = self.tick_label_cache.borrow_mut();
        if cache.as_ref().is_none_or(|cached| cached.key != key) {
            let radial = layout
                .radial_tick_values(self.radial_ticks)
                .into_iter()
                .map(|value| (value, format_tick_value(value)))
                .collect();
            let angular = layout
                .angular_tick_values(self.angular_ticks)
                .into_iter()
                .map(|angle| {
                    let degrees = angle.to_degrees().rem_euclid(360.0);
                    (angle, format!("{:.0}", degrees))
                })
                .collect();
            *cache = Some(PolarTickLabelCache { key, radial, angular });
        }
        let Some(cached) = cache.as_ref() else {
            return;
        };
        let axis_color = surface.blend(ink, 0.65);
        let label_color = surface.blend(ink, 0.85);
        for (value, label) in &cached.radial {
            let Some(fraction) = layout.radial_fraction(*value) else {
                continue;
            };
            let Some((px, py)) = layout.map_fraction(fraction, -std::f64::consts::FRAC_PI_4) else {
                continue;
            };
            let x = (px + 3.0).clamp(min_x, max_x);
            let y = (py + 3.0).clamp(min_y, max_y);
            ctx.draw_text(label, Point::from_f32(x, y), 9.0, axis_color);
        }
        for (angle, label) in &cached.angular {
            let dir_x = angle.cos() as f32;
            let dir_y = -angle.sin() as f32;
            let x = (cx + dir_x * (radius + 9.0)).clamp(min_x, max_x);
            let y = (cy + dir_y * (radius + 9.0)).clamp(min_y, max_y);
            ctx.draw_text(label, Point::from_f32(x, y), 9.0, label_color);
        }
    }
}

fn format_tick_value(value: f64) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::PolarPoint;
    use crate::engine::svg::MemoryChartContext;
    use crate::polar::curve::{PolarCurve, PolarMarker};
    use crate::polar::grid::PolarGrid;

    struct DummyPolarItem {
        title: String,
        visible: bool,
    }

    impl PolarItem for DummyPolarItem {
        fn title(&self) -> &str {
            &self.title
        }

        fn is_visible(&self) -> bool {
            self.visible
        }

        fn set_visible(&mut self, visible: bool) {
            self.visible = visible;
        }

        fn draw(&self, layout: &PolarLayout, ctx: &mut dyn ChartContext) {
            let canvas = layout.canvas();
            ctx.draw_line(
                Point::from_f32(canvas.x as f32, canvas.y as f32),
                Point::from_f32(
                    canvas.x as f32 + canvas.width as f32,
                    canvas.y as f32 + canvas.height as f32,
                ),
                1.0,
                Color::BLACK,
            );
        }
    }

    #[test]
    fn layout_and_item_registration() {
        let mut chart = PolarChart::from_rect("demo", Rect::new(10, 20, 300, 200))
            .with_margin(10.0)
            .with_radial_scale(Interval::new(0.0, 100.0))
            .with_tick_counts(5, 12);
        let layout = chart.layout();
        // min(300,200) - 2*10 = 180 square, centred in the 300x200 rectangle.
        assert_eq!(layout.canvas(), Rect::new(70, 30, 180, 180));
        assert_eq!(layout.center(), (160.0, 120.0));
        assert_eq!(layout.radial_scale(), Interval::new(0.0, 100.0));
        assert_eq!(layout.radial_tick_values(5).len(), 5);
        assert_eq!(layout.angular_tick_values(12).len(), 12);

        assert!(chart.is_empty());
        assert_eq!(
            chart.add_item(Box::new(DummyPolarItem { title: "first".to_string(), visible: true })),
            0
        );
        assert_eq!(
            chart.add_item(Box::new(DummyPolarItem { title: "second".to_string(), visible: true })),
            1
        );
        assert_eq!(chart.item_count(), 2);
        assert_eq!(chart.items()[1].title(), "second");

        chart.items_mut()[1].set_visible(false);
        let mut ctx = MemoryChartContext::default();
        chart.draw(&mut ctx);
        assert_eq!(
            ctx.commands.iter().filter(|c| c.starts_with("line:")).count(),
            1,
            "only the visible item draws: {:?}",
            ctx.commands
        );
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:demo@")));
        assert!(
            ctx.commands.iter().any(|c| c.starts_with("text:0@")
                || c.starts_with("text:90@")
                || c.starts_with("text:180@")),
            "angular tick labels use plain degrees: {:?}",
            ctx.commands
        );

        let removed = chart.remove_item("first").expect("first exists");
        assert_eq!(removed.title(), "first");
        assert!(chart.remove_item("missing").is_none());
        assert_eq!(
            chart.remove_at(0).map(|item| item.title().to_string()),
            Some("second".to_string())
        );
        assert!(chart.remove_at(9).is_none());
        assert!(chart.is_empty());
    }

    #[test]
    fn chart_draws_registered_items_and_renders_svg() {
        let mut chart = PolarChart::from_rect("Polar", Rect::new(0, 0, 200, 200))
            .with_margin(10.0)
            .with_radial_scale(Interval::new(0.0, 5.0))
            .with_tick_counts(3, 4);
        chart.add_item(Box::new(PolarGrid::new().with_ticks(3, 4)));
        chart.add_item(Box::new(PolarCurve::new(
            "curve",
            vec![PolarPoint::new(1.0, 0.0), PolarPoint::new(4.0, 1.0)],
        )));
        chart.add_item(Box::new(PolarMarker::new("marker", PolarPoint::new(2.0, 1.0))));
        let mut ctx = MemoryChartContext::default();
        chart.draw(&mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("path:")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("circle:")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:")));

        let svg = chart.render_svg();
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("<path"));
        assert!(svg.contains("</svg>"));
    }

    #[test]
    fn tick_labels_are_cached_and_rebuilt_on_config_change() {
        let mut chart = PolarChart::from_rect("Polar", Rect::new(0, 0, 200, 200))
            .with_radial_scale(Interval::new(0.0, 5.0))
            .with_tick_counts(3, 4);
        let mut ctx = MemoryChartContext::default();
        chart.draw(&mut ctx);
        let first = chart.tick_label_cache.borrow().as_ref().expect("cache populated").clone();
        assert_eq!(first.radial.len(), 3);
        assert_eq!(first.angular.len(), 4);
        assert_eq!(first.radial[2].1, "5");

        let mut second_ctx = MemoryChartContext::default();
        chart.draw(&mut second_ctx);
        assert_eq!(second_ctx.commands, ctx.commands);
        let second = chart.tick_label_cache.borrow().as_ref().expect("cache populated").clone();
        assert_eq!(first.key, second.key);
        assert_eq!(first.radial, second.radial);
        assert_eq!(first.angular, second.angular);

        chart.set_radial_scale(Interval::new(0.0, 10.0));
        let mut third_ctx = MemoryChartContext::default();
        chart.draw(&mut third_ctx);
        let third = chart.tick_label_cache.borrow().as_ref().expect("cache populated").clone();
        assert_ne!(first.key, third.key);
        assert_eq!(third.radial[2].1, "10");
    }

    #[test]
    fn hidden_chart_and_empty_chart_are_safe() {
        let mut chart = PolarChart::new("");
        chart.set_visible(false);
        let mut ctx = MemoryChartContext::default();
        chart.draw(&mut ctx);
        assert!(ctx.commands.is_empty());

        let svg = PolarChart::new("empty").render_svg();
        assert!(svg.contains("</svg>"));
    }
}
