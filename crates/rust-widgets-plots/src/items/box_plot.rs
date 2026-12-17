// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Box plot item built on [`BoxSample`] and [`BoxStats`].

use std::cell::RefCell;

use rust_widgets::core::Color;

pub use crate::base::{BoxSample, BoxStats};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{
    category_half_width, draw_closed_polyline, draw_filled_polygon, format_number, map_inside,
    point_in_canvas, with_alpha, BoundsAccumulator, DirtyFlag,
};

/// Cached finite samples and their category positions for the current data revision.
struct BoxCache {
    /// Data revision the cache was built for.
    revision: u64,
    /// Samples with a finite position and at least one value, with computed stats.
    finite: Vec<(BoxSample, BoxStats)>,
    /// Category position of every entry in `finite`.
    positions: Vec<f64>,
}

/// A box plot item: each [`BoxSample`] is drawn at its category position with a
/// box, median line, whiskers and optional outlier markers.
pub struct BoxPlotItem {
    title: String,
    visible: bool,
    samples: Vec<BoxSample>,
    color: Color,
    fill_color: Color,
    box_width: f64,
    line_width: f32,
    outlier_radius: f32,
    show_outliers: bool,
    dirty: DirtyFlag,
    /// Bumped whenever the samples change so cached geometry can be reused.
    data_revision: u64,
    /// Cached finite samples and positions, rebuilt only when `data_revision` changes.
    cache: RefCell<Option<BoxCache>>,
}

impl BoxPlotItem {
    /// Creates a box plot from box samples.
    pub fn new(title: impl Into<String>, samples: Vec<BoxSample>) -> Self {
        let color = Color::rgb(31, 119, 180);
        Self {
            title: title.into(),
            visible: true,
            samples,
            color,
            fill_color: with_alpha(color, 96),
            box_width: 0.6,
            line_width: 1.5,
            outlier_radius: 2.5,
            show_outliers: true,
            dirty: DirtyFlag::new(),
            data_revision: 0,
            cache: RefCell::new(None),
        }
    }

    /// Replaces the box samples.
    pub fn set_samples(&mut self, samples: Vec<BoxSample>) {
        self.samples = samples;
        self.data_revision = self.data_revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// The box samples.
    pub fn samples(&self) -> &[BoxSample] {
        &self.samples
    }

    /// Sets the outline/marker colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Builder helper for the outline/marker colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Sets the box fill colour.
    pub fn set_fill_color(&mut self, color: Color) {
        self.fill_color = color;
        self.dirty.mark();
    }

    /// Sets the box width fraction (`0.05..=1.0` of category spacing).
    pub fn set_box_width(&mut self, fraction: f64) {
        self.box_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.6 };
        self.dirty.mark();
    }

    /// Sets the outline width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    /// Sets the outlier marker radius in pixels.
    pub fn set_outlier_radius(&mut self, radius: f32) {
        self.outlier_radius = if radius.is_finite() { radius.max(0.5) } else { 2.5 };
        self.dirty.mark();
    }

    /// Enables or disables outlier markers.
    pub fn set_show_outliers(&mut self, show: bool) {
        self.show_outliers = show;
        self.dirty.mark();
    }

    /// Runs `f` with the cached finite samples and positions for the current revision,
    /// rebuilding the cache only when the data revision changed.
    fn with_cache<R>(&self, f: impl FnOnce(&BoxCache) -> R) -> R {
        {
            let cache = self.cache.borrow();
            if let Some(cached) = cache.as_ref() {
                if cached.revision == self.data_revision {
                    return f(cached);
                }
            }
        }
        let finite: Vec<(BoxSample, BoxStats)> = self
            .samples
            .iter()
            .filter_map(|sample| {
                if !sample.position.is_finite() {
                    return None;
                }
                let stats = sample.stats();
                (stats.count > 0).then(|| (sample.clone(), stats))
            })
            .collect();
        let positions: Vec<f64> = finite.iter().map(|(sample, _)| sample.position).collect();
        let built = BoxCache { revision: self.data_revision, finite, positions };
        let result = f(&built);
        *self.cache.borrow_mut() = Some(built);
        result
    }

    fn draw_sample(
        &self,
        sample: &BoxSample,
        stats: BoxStats,
        half: f64,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let pos = sample.position;
        let box_polygon = [
            (pos - half, stats.lower_quartile),
            (pos + half, stats.lower_quartile),
            (pos + half, stats.upper_quartile),
            (pos - half, stats.upper_quartile),
        ];
        let clipped = mapper.clip_polygon(&box_polygon);
        if clipped.len() >= 3 {
            draw_filled_polygon(ctx, &clipped, self.fill_color);
            draw_closed_polyline(ctx, &clipped, self.line_width, self.color);
        }
        if let Some((p0, p1)) =
            mapper.clip_segment((pos - half, stats.median), (pos + half, stats.median))
        {
            ctx.draw_line(to_core_point(p0), to_core_point(p1), self.line_width, self.color);
        }
        if let Some((p0, p1)) =
            mapper.clip_segment((pos, stats.lower_whisker), (pos, stats.upper_whisker))
        {
            ctx.draw_line(to_core_point(p0), to_core_point(p1), self.line_width, self.color);
        }
        let cap = half * 0.5;
        for value in [stats.lower_whisker, stats.upper_whisker] {
            if let Some((p0, p1)) = mapper.clip_segment((pos - cap, value), (pos + cap, value)) {
                ctx.draw_line(to_core_point(p0), to_core_point(p1), self.line_width, self.color);
            }
        }
        if self.show_outliers {
            let canvas = mapper.canvas();
            for value in sample.samples.iter().copied() {
                if !value.is_finite() {
                    continue;
                }
                if value >= stats.lower_whisker && value <= stats.upper_whisker {
                    continue;
                }
                let Some(mapped) = map_inside(mapper, pos, value) else {
                    continue;
                };
                if point_in_canvas(canvas, mapped) {
                    ctx.draw_circle(to_core_point(mapped), self.outlier_radius, self.color);
                }
            }
        }
    }
}

impl PlotItem for BoxPlotItem {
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
        self.with_cache(|cache| {
            if cache.finite.is_empty() {
                return None;
            }
            let half = category_half_width(&cache.positions, self.box_width);
            let mut bounds = BoundsAccumulator::new();
            for (sample, stats) in &cache.finite {
                bounds.add_point(sample.position - half, stats.minimum);
                bounds.add_point(sample.position + half, stats.maximum);
            }
            bounds.finish()
        })
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn legend_color(&self) -> Option<Color> {
        Some(self.fill_color)
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.with_cache(|cache| {
            if cache.finite.is_empty() {
                return None;
            }
            let mut min_pos = f64::INFINITY;
            let mut max_pos = f64::NEG_INFINITY;
            for (sample, _) in &cache.finite {
                min_pos = min_pos.min(sample.position);
                max_pos = max_pos.max(sample.position);
            }
            let tolerance = ((max_pos - min_pos).abs() * 0.1).max(0.5);
            let mut best: Option<(&BoxSample, BoxStats, f64)> = None;
            for (sample, stats) in &cache.finite {
                let distance = (sample.position - x).abs();
                if best.is_none_or(|(_, _, current)| distance < current) {
                    best = Some((sample, *stats, distance));
                }
            }
            let (sample, stats, distance) = best?;
            if distance > tolerance {
                return None;
            }
            let prefix = if self.title.is_empty() { "box" } else { self.title.as_str() };
            Some(format!(
                "{} @{}: med={} [{}, {}]",
                prefix,
                format_number(sample.position),
                format_number(stats.median),
                format_number(stats.lower_quartile),
                format_number(stats.upper_quartile)
            ))
        })
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let drew = self.with_cache(|cache| {
            if cache.finite.is_empty() {
                return false;
            }
            let half = category_half_width(&cache.positions, self.box_width);
            if !half.is_finite() || half <= 0.0 {
                return false;
            }
            for (sample, stats) in &cache.finite {
                self.draw_sample(sample, *stats, half, mapper, ctx);
            }
            true
        });
        if drew {
            self.dirty.clear();
        }
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for BoxPlotItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoxPlotItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("samples", &self.samples)
            .field("color", &self.color)
            .field("fill_color", &self.fill_color)
            .field("box_width", &self.box_width)
            .field("line_width", &self.line_width)
            .field("outlier_radius", &self.outlier_radius)
            .field("show_outliers", &self.show_outliers)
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

    fn commands(item: &BoxPlotItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = BoxPlotItem::new("empty", Vec::new());
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(1.0, 1.0).is_none());

        let empty_sample = BoxPlotItem::new("empty-sample", vec![BoxSample::new(5.0, Vec::new())]);
        assert!(commands(&empty_sample).is_empty());

        let single = BoxPlotItem::new("single", vec![BoxSample::new(5.0, vec![3.0])]);
        let _ = commands(&single);
        assert!(single.bounding_rect().is_some());

        let out = BoxPlotItem::new("out", vec![BoxSample::new(100.0, vec![100.0, 101.0, 102.0])]);
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn draws_box_whiskers_and_outliers() {
        let mut samples = vec![BoxSample::new(2.0, vec![1.0, 2.0, 3.0, 4.0, 5.0, 10.0])];
        samples.push(BoxSample::new(6.0, vec![2.0, 3.0, 4.0]));
        let mut item = BoxPlotItem::new("boxes", samples).with_color(Color::rgb(200, 10, 10));
        item.set_fill_color(Color::rgba(200, 10, 10, 80));
        item.set_box_width(0.5);
        item.set_line_width(2.0);
        item.set_outlier_radius(3.0);
        item.set_show_outliers(true);
        let cmds = commands(&item);
        assert!(cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(cmds.iter().any(|c| c.starts_with("circle:")), "outlier drawn");
        assert!(cmds.iter().filter(|c| c.starts_with("line:")).count() >= 4);
        let tooltip = item.tooltip(2.0, 3.0).expect("near a box");
        assert!(tooltip.starts_with("boxes @2"), "{tooltip}");
    }

    #[test]
    fn stats_and_visibility() {
        let stats = BoxStats::from_samples(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(stats.median, 3.0);
        let sample = BoxSample::with_whiskers(4.0, vec![1.0, 2.0, 3.0], 0.0, 6.0);
        assert_eq!(sample.stats().lower_whisker, 0.0);
        let mut item = BoxPlotItem::new("b", vec![sample]);
        assert_eq!(item.title(), "b");
        assert_eq!(item.legend_label(), Some("b"));
        assert!(item.dirty_notify());
        item.set_visible(false);
        assert!(commands(&item).is_empty());
        item.set_samples(Vec::new());
        assert!(item.bounding_rect().is_none());
    }
}
