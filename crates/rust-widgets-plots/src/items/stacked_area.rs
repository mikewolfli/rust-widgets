// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Stacked area item: multiple series accumulated into filled area bands.

use super::util::{draw_filled_polygon, with_alpha, BoundsAccumulator, DirtyFlag};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;
use rust_widgets::core::Color;

#[derive(Debug, Clone, PartialEq)]
pub struct StackedSeries {
    pub name: String,
    pub points: Vec<(f64, f64)>,
    pub color: Color,
}

impl StackedSeries {
    pub fn new(name: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self { name: name.into(), points, color: Color::rgb(31, 119, 180) }
    }
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

pub struct StackedAreaItem {
    title: String,
    visible: bool,
    series: Vec<StackedSeries>,
    baseline: f64,
    fill_alpha: u8,
    line_width: f32,
    dirty: DirtyFlag,
}

impl StackedAreaItem {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            series: Vec::new(),
            baseline: 0.0,
            fill_alpha: 150,
            line_width: 1.2,
            dirty: DirtyFlag::new(),
        }
    }
    pub fn from_series(title: impl Into<String>, series: Vec<StackedSeries>) -> Self {
        let mut item = Self::new(title);
        item.series = series;
        item
    }
    pub fn series(&self) -> &[StackedSeries] {
        &self.series
    }
    pub fn set_series(&mut self, series: Vec<StackedSeries>) {
        self.series = series;
        self.dirty.mark();
    }
    pub fn with_series(mut self, series: StackedSeries) -> Self {
        self.series.push(series);
        self
    }
    pub fn set_baseline(&mut self, baseline: f64) {
        self.baseline = if baseline.is_finite() { baseline } else { 0.0 };
        self.dirty.mark();
    }
    pub fn with_baseline(mut self, baseline: f64) -> Self {
        self.set_baseline(baseline);
        self
    }
    pub fn set_fill_alpha(&mut self, alpha: u8) {
        self.fill_alpha = alpha;
        self.dirty.mark();
    }
    pub fn with_fill_alpha(mut self, alpha: u8) -> Self {
        self.set_fill_alpha(alpha);
        self
    }
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.2 };
        self.dirty.mark();
    }
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.set_line_width(width);
        self
    }

    fn x_values(&self) -> Vec<f64> {
        let Some(first) = self.series.first() else {
            return Vec::new();
        };
        first.points.iter().filter_map(|(x, _)| x.is_finite().then_some(*x)).collect()
    }

    fn stacked_levels(&self, xs: &[f64]) -> Vec<Vec<f64>> {
        let mut level = vec![self.baseline; xs.len()];
        let mut levels = Vec::with_capacity(self.series.len());
        for series in &self.series {
            let mut next = level.clone();
            for (index, level_value) in next.iter_mut().enumerate() {
                let value = series
                    .points
                    .get(index)
                    .and_then(|(_, y)| y.is_finite().then_some(*y))
                    .unwrap_or(0.0);
                *level_value += value;
            }
            levels.push(next.clone());
            level = next;
        }
        levels
    }
}

impl PlotItem for StackedAreaItem {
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
    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }
    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        let xs = self.x_values();
        if xs.is_empty() {
            return None;
        }
        let levels = self.stacked_levels(&xs);
        let mut bounds = BoundsAccumulator::new();
        for (index, x) in xs.iter().enumerate() {
            let mut low = self.baseline;
            let mut high = self.baseline;
            for level in &levels {
                if let Some(value) = level.get(index).filter(|v| v.is_finite()) {
                    low = low.min(*value);
                    high = high.max(*value);
                }
            }
            bounds.add_rect(*x, low, 0.0, high - low);
        }
        bounds.finish()
    }
    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let xs = self.x_values();
        if xs.is_empty() || self.series.is_empty() {
            self.dirty.clear();
            return;
        }
        let levels = self.stacked_levels(&xs);
        let mut previous = vec![self.baseline; xs.len()];
        for (series, level) in self.series.iter().zip(levels.iter()) {
            let mut polygon = Vec::with_capacity(xs.len() * 2);
            for (x, y) in xs.iter().zip(previous.iter()) {
                polygon.push((*x, *y));
            }
            for (x, y) in xs.iter().zip(level.iter()).rev() {
                polygon.push((*x, *y));
            }
            let clipped = mapper.clip_polygon(&polygon);
            if clipped.len() >= 3 {
                draw_filled_polygon(ctx, &clipped, with_alpha(series.color, self.fill_alpha));
            }
            let top: Vec<rust_widgets::core::Point> = xs
                .iter()
                .zip(level.iter())
                .filter_map(|(x, y)| mapper.map(*x, *y))
                .map(to_core_point)
                .collect();
            if top.len() >= 2 {
                ctx.draw_path(&top, self.line_width, series.color);
            }
            previous = level.clone();
        }
        self.dirty.clear();
    }
    fn dirty_notify(&self) -> bool {
        self.dirty.get()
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
            Rect::new(0, 0, 200, 100),
            Interval::new(0.0, 5.0),
            Interval::new(0.0, 20.0),
        )
    }

    #[test]
    fn stacked_area_accumulates_series_and_draws_layers() {
        let a = StackedSeries::new("a", vec![(0.0, 2.0), (1.0, 4.0), (2.0, 3.0), (3.0, 5.0)])
            .with_color(Color::rgb(31, 119, 180));
        let b = StackedSeries::new("b", vec![(0.0, 1.0), (1.0, 2.0), (2.0, 4.0), (3.0, 1.0)])
            .with_color(Color::rgb(255, 127, 14));
        let item = StackedAreaItem::from_series("area", vec![a, b]).with_baseline(1.0);
        assert_eq!(item.series().len(), 2);
        let xs = item.x_values();
        let levels = item.stacked_levels(&xs);
        assert_eq!(levels[0], vec![3.0, 5.0, 4.0, 6.0]);
        assert_eq!(levels[1], vec![4.0, 7.0, 8.0, 7.0]);
        let bounds = item.bounding_rect().unwrap();
        assert_eq!(bounds.1, 1.0);
        assert_eq!(bounds.3, 7.0);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 2);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("path:")).count(), 2);
        assert!(!item.dirty_notify());
    }

    #[test]
    fn stacked_area_handles_negative_missing_and_empty_data() {
        let a = StackedSeries::new("a", vec![(0.0, 3.0), (1.0, f64::NAN), (2.0, -2.0)]);
        let b = StackedSeries::new("b", vec![(0.0, 1.0), (1.0, 2.0)]);
        let item = StackedAreaItem::new("neg")
            .with_series(a)
            .with_series(b)
            .with_fill_alpha(200)
            .with_line_width(2.0);
        let xs = item.x_values();
        let levels = item.stacked_levels(&xs);
        assert_eq!(levels[1], vec![4.0, 2.0, -2.0]);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 2);

        let empty = StackedAreaItem::new("empty");
        assert!(empty.bounding_rect().is_none());
        let mut ctx = MemoryChartContext::default();
        empty.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
        let mut item = item;
        item.set_series(Vec::new());
        item.set_baseline(f64::NAN);
        assert_eq!(item.baseline, 0.0);
        item.set_line_width(f32::NAN);
        assert!((item.line_width - 1.2).abs() < 1e-6);
        item.set_visible(false);
        assert!(!item.is_visible());
    }
}
