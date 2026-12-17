// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Waterfall chart item: cumulative positive/negative increments with connectors.

use std::cell::RefCell;

use rust_widgets::core::Color;

use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{
    category_half_width, draw_filled_polygon, format_number, BoundsAccumulator, DirtyFlag,
};

/// Cached cumulative steps and category spacing for the current revision.
#[derive(Default)]
struct WaterfallCache {
    revision: Option<u64>,
    steps: Vec<(f64, f64, f64)>,
    positions: Vec<f64>,
    bar_half: f64,
    #[cfg(test)]
    rebuilds: usize,
}

/// A floating-bar waterfall item built from `(category x, delta)` pairs.
///
/// Each bar starts at the running cumulative level and ends at
/// `running + delta`; a connector joins the previous bar's end level to the next
/// bar's start so the cumulative path stays readable.
pub struct WaterfallItem {
    title: String,
    visible: bool,
    points: Vec<(f64, f64)>,
    baseline: f64,
    bar_width: f64,
    positive_color: Color,
    negative_color: Color,
    connector_color: Color,
    connector_width: f32,
    show_connectors: bool,
    dirty: DirtyFlag,
    /// Bumped by every setter whose output reaches the draw or bounds paths.
    revision: u64,
    cache: RefCell<WaterfallCache>,
}

impl WaterfallItem {
    /// Creates a waterfall from `(category x, delta)` points starting at zero.
    pub fn new(title: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            points,
            baseline: 0.0,
            bar_width: 0.7,
            positive_color: Color::rgb(44, 160, 44),
            negative_color: Color::rgb(214, 39, 40),
            connector_color: Color::rgba(90, 90, 90, 180),
            connector_width: 1.0,
            show_connectors: true,
            dirty: DirtyFlag::new(),
            revision: 0,
            cache: RefCell::new(WaterfallCache::default()),
        }
    }

    /// Marks the item dirty and advances the cache revision.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// Ensures the cached steps and category spacing are current.
    fn ensure_cache(&self) {
        let mut guard = self.cache.borrow_mut();
        let cache = &mut *guard;
        if cache.revision == Some(self.revision) {
            return;
        }
        cache.steps.clear();
        cache.positions.clear();
        let mut running = self.baseline;
        for &(x, delta) in &self.points {
            if !x.is_finite() || !delta.is_finite() {
                continue;
            }
            let start = running;
            let end = running + delta;
            if !end.is_finite() {
                continue;
            }
            cache.steps.push((x, start, end));
            cache.positions.push(x);
            running = end;
        }
        cache.bar_half = category_half_width(&cache.positions, self.bar_width);
        cache.revision = Some(self.revision);
        #[cfg(test)]
        {
            cache.rebuilds += 1;
        }
    }

    /// Creates a waterfall from bare deltas, with category positions `0..n`.
    pub fn from_values(title: impl Into<String>, deltas: Vec<f64>) -> Self {
        let points =
            deltas.into_iter().enumerate().map(|(index, delta)| (index as f64, delta)).collect();
        Self::new(title, points)
    }

    /// The `(x, delta)` points.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Replaces the points.
    pub fn set_points(&mut self, points: Vec<(f64, f64)>) {
        self.points = points;
        self.touch();
    }

    /// The starting cumulative level.
    pub fn baseline(&self) -> f64 {
        self.baseline
    }

    /// Sets the starting cumulative level.
    pub fn set_baseline(&mut self, baseline: f64) {
        self.baseline = if baseline.is_finite() { baseline } else { 0.0 };
        self.touch();
    }

    /// Builder helper setting the starting cumulative level.
    pub fn with_baseline(mut self, baseline: f64) -> Self {
        self.set_baseline(baseline);
        self
    }

    /// Sets the bar width fraction of category spacing (`0.05..=1.0`).
    pub fn set_bar_width(&mut self, fraction: f64) {
        self.bar_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.7 };
        self.touch();
    }

    /// Sets the positive and negative bar colours.
    pub fn set_colors(&mut self, positive: Color, negative: Color) {
        self.positive_color = positive;
        self.negative_color = negative;
        self.touch();
    }

    /// Builder helper setting the positive and negative bar colours.
    pub fn with_colors(mut self, positive: Color, negative: Color) -> Self {
        self.set_colors(positive, negative);
        self
    }

    /// Enables or disables the cumulative connector lines.
    pub fn set_show_connectors(&mut self, show: bool) {
        self.show_connectors = show;
        self.touch();
    }

    /// Builder helper enabling or disabling connectors.
    pub fn with_connectors(mut self, show: bool) -> Self {
        self.set_show_connectors(show);
        self
    }

    #[cfg(test)]
    fn finite_steps(&self) -> Vec<(f64, f64, f64)> {
        self.ensure_cache();
        self.cache.borrow().steps.clone()
    }
}

impl PlotItem for WaterfallItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.touch();
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.ensure_cache();
        let guard = self.cache.borrow();
        let cache = &*guard;
        if cache.steps.is_empty() {
            return None;
        }
        let half = cache.bar_half;
        let mut bounds = BoundsAccumulator::new();
        for &(x, start, end) in &cache.steps {
            bounds.add_rect(x - half, start.min(end), (half * 2.0).max(0.0), (end - start).abs());
        }
        bounds.finish()
    }

    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.ensure_cache();
        let guard = self.cache.borrow();
        let cache = &*guard;
        let half = cache.bar_half;
        for &(px, start, end) in &cache.steps {
            let low = start.min(end);
            let high = start.max(end);
            if x >= px - half && x <= px + half && y >= low && y <= high {
                return Some(format!(
                    "{}: {} → {}",
                    self.title,
                    format_number(start),
                    format_number(end)
                ));
            }
        }
        None
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        self.ensure_cache();
        let guard = self.cache.borrow();
        let cache = &*guard;
        if cache.steps.is_empty() {
            self.dirty.clear();
            return;
        }
        let half = cache.bar_half;
        let mut previous: Option<(f64, f64)> = None;
        for &(x, start, end) in &cache.steps {
            if self.show_connectors {
                if let Some((prev_x, prev_end)) = previous {
                    if let Some((p0, p1)) =
                        mapper.clip_segment((prev_x + half, prev_end), (x - half, prev_end))
                    {
                        ctx.draw_line(
                            to_core_point(p0),
                            to_core_point(p1),
                            self.connector_width,
                            self.connector_color,
                        );
                    }
                }
            }
            let (low, high) = if start <= end { (start, end) } else { (end, start) };
            if high > low {
                let polygon =
                    [(x - half, low), (x + half, low), (x + half, high), (x - half, high)];
                let clipped = mapper.clip_polygon(&polygon);
                if clipped.len() >= 3 {
                    let color =
                        if end >= start { self.positive_color } else { self.negative_color };
                    draw_filled_polygon(ctx, &clipped, color);
                }
            }
            previous = Some((x, end));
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

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 200, 100),
            Interval::new(0.0, 4.0),
            Interval::new(-5.0, 15.0),
        )
    }

    use rust_widgets::core::Rect;

    #[test]
    fn waterfall_cumulates_steps_and_draws_connectors() {
        let item = WaterfallItem::from_values("flow", vec![5.0, -2.0, 4.0]).with_baseline(1.0);
        assert_eq!(item.points().len(), 3);
        assert_eq!(item.baseline(), 1.0);
        let steps = item.finite_steps();
        assert_eq!(steps, vec![(0.0, 1.0, 6.0), (1.0, 6.0, 4.0), (2.0, 4.0, 8.0)]);
        let bounds = item.bounding_rect().expect("bounds");
        assert_eq!(bounds.1, 1.0);
        assert_eq!(bounds.3, 7.0);

        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        // 2 connectors + 3 filled bars
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("line:")).count(), 2);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 3);
        assert!(!item.dirty_notify());
        assert!(item.tooltip(0.0, 2.0).unwrap().contains("1 → 6"));
        assert!(item.tooltip(1.0, 10.0).is_none());
    }

    #[test]
    fn cache_reuses_steps_and_invalidates_on_setters() {
        let mut item = WaterfallItem::from_values("flow", vec![5.0, -2.0, 4.0]).with_baseline(1.0);
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        assert_eq!(item.cache.borrow().rebuilds, 1);
        let steps = item.finite_steps();
        assert!(item.bounding_rect().is_some());
        assert!(item.tooltip(0.0, 2.0).is_some());
        assert_eq!(item.cache.borrow().rebuilds, 1, "draw, bounds and tooltip share cache");
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(first.commands, second.commands);
        assert_eq!(item.cache.borrow().rebuilds, 1);

        item.set_baseline(2.0);
        let updated = item.finite_steps();
        assert_eq!(item.cache.borrow().rebuilds, 2);
        assert_ne!(updated, steps);
        assert_eq!(updated[0], (0.0, 2.0, 7.0));
        item.set_bar_width(0.4);
        let _ = item.bounding_rect();
        assert_eq!(item.cache.borrow().rebuilds, 3);
        item.set_points(vec![(0.0, 3.0), (1.0, -1.0)]);
        let mut third = MemoryChartContext::default();
        item.draw(&map, &mut third);
        assert_eq!(item.cache.borrow().rebuilds, 4);
        assert_ne!(third.commands, first.commands);
    }

    #[test]
    fn waterfall_degrades_on_empty_and_non_finite_data() {
        let empty = WaterfallItem::new("empty", Vec::new());
        assert!(empty.bounding_rect().is_none());
        let mut ctx = MemoryChartContext::default();
        empty.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
        assert_eq!(empty.tooltip(f64::NAN, 0.0), None);

        let mut weird = WaterfallItem::new(
            "weird",
            vec![(0.0, f64::NAN), (1.0, 2.0), (f64::INFINITY, 3.0), (2.0, -f64::INFINITY)],
        );
        assert_eq!(weird.finite_steps(), vec![(1.0, 0.0, 2.0)]);
        weird.set_points(vec![(0.0, 1.0)]);
        weird.set_bar_width(f64::NAN);
        assert!((weird.bar_width - 0.7).abs() < 1e-9);
        weird.set_baseline(f64::NAN);
        assert_eq!(weird.baseline(), 0.0);
        weird.set_colors(Color::GREEN, Color::RED);
        weird.set_show_connectors(false);
        weird.set_visible(false);
        assert!(!weird.is_visible());
        assert_eq!(weird.legend_label(), Some("weird"));
    }
}
