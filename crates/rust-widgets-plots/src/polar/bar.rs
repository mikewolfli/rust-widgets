// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar bar (rose) item: sectors with angular span and radial length.

use super::item::PolarItem;
use super::layout::PolarLayout;
use crate::base::PolarPoint;
use crate::engine::mapper::to_core_point;
use crate::engine::types::ChartContext;
use rust_widgets::core::{Color, Point};

const TAU: f64 = core::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PolarBar {
    /// Angular start in radians.
    pub angle: f64,
    /// Bar radial value.
    pub radius: f64,
    /// Angular span in radians (negative spans are accepted and normalised).
    pub span: f64,
    /// Fill colour (optional; `None` uses the item colour).
    pub color: Option<Color>,
}

impl PolarBar {
    pub fn new(angle: f64, radius: f64, span: f64) -> Self {
        Self { angle, radius, span, color: None }
    }
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
}

pub struct PolarBarItem {
    title: String,
    visible: bool,
    bars: Vec<PolarBar>,
    color: Color,
    inner_ratio: f64,
    edge_color: Option<Color>,
    edge_width: f32,
    legend: Option<String>,
    dirty: bool,
}

impl PolarBarItem {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            bars: Vec::new(),
            color: Color::rgb(31, 119, 180),
            inner_ratio: 0.0,
            edge_color: Some(Color::rgb(255, 255, 255)),
            edge_width: 1.0,
            legend: None,
            dirty: true,
        }
    }
    pub fn with_bar(mut self, angle: f64, radius: f64, span: f64) -> Self {
        self.bars.push(PolarBar::new(angle, radius, span));
        self.dirty = true;
        self
    }
    pub fn bars(&self) -> &[PolarBar] {
        &self.bars
    }
    pub fn set_bars(&mut self, bars: Vec<PolarBar>) {
        self.bars = bars;
        self.dirty = true;
    }
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty = true;
    }
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }
    pub fn set_inner_ratio(&mut self, ratio: f64) {
        self.inner_ratio = if ratio.is_finite() { ratio.clamp(0.0, 0.95) } else { 0.0 };
        self.dirty = true;
    }
    pub fn with_inner_ratio(mut self, ratio: f64) -> Self {
        self.set_inner_ratio(ratio);
        self
    }
    pub fn set_edge_color(&mut self, color: Option<Color>) {
        self.edge_color = color;
        self.dirty = true;
    }
    pub fn with_edge_color(mut self, color: Option<Color>) -> Self {
        self.set_edge_color(color);
        self
    }
    pub fn set_edge_width(&mut self, width: f32) {
        self.edge_width = if width.is_finite() { width.max(0.0) } else { 1.0 };
        self.dirty = true;
    }
    pub fn with_legend(mut self, legend: impl Into<String>) -> Self {
        self.legend = Some(legend.into());
        self
    }

    fn sector_polygon(
        &self,
        layout: &PolarLayout,
        bar: &PolarBar,
        radius_fraction: f64,
    ) -> Vec<(f32, f32)> {
        let span = bar.span.abs().min(TAU);
        if span <= 0.0 {
            return Vec::new();
        }
        let start = if bar.span >= 0.0 { bar.angle } else { bar.angle - span };
        let segments = ((span / (core::f64::consts::PI / 24.0)).ceil() as usize).clamp(2, 128);
        let inner_fraction = if self.inner_ratio <= 0.0 {
            None
        } else {
            Some((self.inner_ratio * radius_fraction).min(radius_fraction * 0.95))
        };
        let mut outer = Vec::with_capacity(segments + 1);
        for i in 0..=segments {
            let angle = start + span * i as f64 / segments as f64;
            if let Some(point) = layout.map_fraction(radius_fraction, angle) {
                outer.push(point);
            }
        }
        if let Some(inner) = inner_fraction {
            let mut polygon = outer.clone();
            for i in (0..=segments).rev() {
                let angle = start + span * i as f64 / segments as f64;
                if let Some(point) = layout.map_fraction(inner, angle) {
                    polygon.push(point);
                }
            }
            polygon
        } else {
            let center = layout.center();
            let mut polygon = vec![center];
            polygon.extend(outer);
            polygon
        }
    }
}

impl PolarItem for PolarBarItem {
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
        self.bars
            .iter()
            .map(|bar| PolarPoint::new(bar.radius, bar.angle + bar.span * 0.5))
            .collect()
    }
    fn draw(&self, layout: &PolarLayout, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        for bar in &self.bars {
            if !bar.angle.is_finite()
                || !bar.radius.is_finite()
                || !bar.span.is_finite()
                || bar.radius <= 0.0
            {
                continue;
            }
            let Some(radius_fraction) = layout.radial_fraction(bar.radius) else { continue };
            if radius_fraction <= 0.0 {
                continue;
            }
            let fraction = radius_fraction.min(1.0);
            let polygon = self.sector_polygon(layout, bar, fraction);
            if polygon.len() < 3 {
                continue;
            }
            let color = bar.color.unwrap_or(self.color);
            let converted: Vec<Point> = polygon.iter().map(|p| to_core_point(*p)).collect();
            ctx.draw_polygon(&converted, color);
            if let Some(edge) = self.edge_color {
                if self.edge_width > 0.0 && edge.a > 0 {
                    let mut ring = converted;
                    ring.push(ring[0]);
                    ctx.draw_path(&ring, self.edge_width, edge);
                }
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

    fn layout() -> PolarLayout {
        PolarLayout::new(
            Rect::new(0, 0, 200, 200),
            10.0,
            Interval::new(0.0, 10.0),
            Interval::new(-core::f64::consts::PI, core::f64::consts::PI),
        )
    }

    #[test]
    fn polar_bars_draw_sectors_holes_and_edges() {
        let item = PolarBarItem::new("rose")
            .with_bar(0.0, 5.0, core::f64::consts::FRAC_PI_4)
            .with_bar(core::f64::consts::FRAC_PI_2, 8.0, core::f64::consts::FRAC_PI_3)
            .with_inner_ratio(0.25)
            .with_color(Color::rgb(255, 127, 14));
        assert_eq!(item.bars().len(), 2);
        assert_eq!(item.pick_points().len(), 2);
        let mut ctx = MemoryChartContext::default();
        item.draw(&layout(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 2);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("path:")).count(), 2);
        assert!(item.dirty_notify());
    }

    #[test]
    fn polar_bars_skip_degenerate_values_and_clamp_ratios() {
        let item = PolarBarItem::new("bad")
            .with_bar(f64::NAN, 5.0, 1.0)
            .with_bar(0.0, 0.0, 1.0)
            .with_bar(0.0, 5.0, 0.0)
            .with_bar(0.0, 100.0, -core::f64::consts::FRAC_PI_2)
            .with_edge_color(None);
        let mut ctx = MemoryChartContext::default();
        item.draw(&layout(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 1);
        let mut item = item;
        item.set_inner_ratio(5.0);
        assert!((item.inner_ratio - 0.95).abs() < 1e-9);
        item.set_inner_ratio(f64::NAN);
        assert_eq!(item.inner_ratio, 0.0);
        item.set_edge_width(f32::NAN);
        assert!((item.edge_width - 1.0).abs() < 1e-6);
        item.set_bars(Vec::new());
        item.set_visible(false);
        item.set_edge_color(Some(Color::BLACK));
        item.set_color(Color::GREEN);
        assert!(!item.is_visible());
        assert_eq!(PolarBarItem::new("x").with_legend("rose").legend_label(), Some("rose"));
    }
}
