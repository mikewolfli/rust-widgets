// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Violin item: mirrored kernel-density shapes with an optional median line.

use std::cell::RefCell;

use super::util::{
    category_half_width, draw_filled_polygon, with_alpha, BoundsAccumulator, DirtyFlag,
};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;
use rust_widgets::core::Color;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViolinSample {
    pub position: f64,
    pub samples: Vec<f64>,
}

impl ViolinSample {
    pub fn new(position: f64, samples: Vec<f64>) -> Self {
        Self { position, samples }
    }
}

/// Cached data-space violin shape for one sample.
struct ViolinCurve {
    position: f64,
    min: f64,
    max: f64,
    flat: bool,
    median: f64,
    polygon: Vec<(f64, f64)>,
}

/// Cached violin shapes for the current data revision.
#[derive(Default)]
struct ViolinCache {
    revision: Option<u64>,
    has_positions: bool,
    half: f64,
    curves: Vec<ViolinCurve>,
    #[cfg(test)]
    rebuilds: usize,
}

pub struct ViolinItem {
    title: String,
    visible: bool,
    samples: Vec<ViolinSample>,
    half_width: f64,
    bandwidth: Option<f64>,
    color: Color,
    fill_alpha: u8,
    line_width: f32,
    show_median: bool,
    dirty: DirtyFlag,
    /// Bumped by every setter whose output reaches the draw or bounds paths.
    revision: u64,
    cache: RefCell<ViolinCache>,
}

impl ViolinItem {
    pub fn new(title: impl Into<String>, samples: Vec<ViolinSample>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            samples,
            half_width: 0.35,
            bandwidth: None,
            color: Color::rgb(31, 119, 180),
            fill_alpha: 110,
            line_width: 1.5,
            show_median: true,
            dirty: DirtyFlag::new(),
            revision: 0,
            cache: RefCell::new(ViolinCache::default()),
        }
    }

    /// Marks the item dirty and advances the cache revision.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// Rebuilds cached density shapes when the revision changed.
    fn rebuild_cache(&self, cache: &mut ViolinCache) {
        if cache.revision == Some(self.revision) {
            return;
        }
        cache.curves.clear();
        let mut positions: Vec<f64> = Vec::new();
        for sample in &self.samples {
            if sample.position.is_finite() {
                positions.push(sample.position);
            }
        }
        cache.has_positions = !positions.is_empty();
        cache.half = category_half_width(&positions, self.half_width);
        let half = cache.half;
        let grid = 32usize;
        for sample in &self.samples {
            let values = Self::finite_values(sample);
            if values.is_empty() {
                continue;
            }
            let pos = sample.position;
            let min = values[0];
            let max = values[values.len() - 1];
            if (max - min).abs() <= f64::EPSILON {
                cache.curves.push(ViolinCurve {
                    position: pos,
                    min,
                    max,
                    flat: true,
                    median: min,
                    polygon: Vec::new(),
                });
                continue;
            }
            let bw = self.bandwidth_for(&values, min, max);
            let mut densities = Vec::with_capacity(grid);
            for i in 0..grid {
                let y = min + (max - min) * i as f64 / (grid - 1) as f64;
                let mut sum = 0.0;
                for value in &values {
                    let z = (y - value) / bw;
                    sum += (-0.5 * z * z).exp();
                }
                densities.push((y, sum / values.len() as f64));
            }
            let max_density = densities.iter().map(|(_, d)| *d).fold(0.0_f64, f64::max).max(1e-12);
            let mut polygon = Vec::with_capacity(densities.len() * 2);
            for (y, d) in &densities {
                polygon.push((pos + half * d / max_density, *y));
            }
            for (y, d) in densities.iter().rev() {
                polygon.push((pos - half * d / max_density, *y));
            }
            cache.curves.push(ViolinCurve {
                position: pos,
                min,
                max,
                flat: false,
                median: Self::median(&values),
                polygon,
            });
        }
        cache.revision = Some(self.revision);
        #[cfg(test)]
        {
            cache.rebuilds += 1;
        }
    }

    /// Ensures the cached density shapes are current.
    fn ensure_cache(&self) {
        let mut guard = self.cache.borrow_mut();
        self.rebuild_cache(&mut guard);
    }

    pub fn samples(&self) -> &[ViolinSample] {
        &self.samples
    }
    pub fn set_samples(&mut self, samples: Vec<ViolinSample>) {
        self.samples = samples;
        self.touch();
    }
    pub fn set_half_width(&mut self, fraction: f64) {
        self.half_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.35 };
        self.touch();
    }
    pub fn with_half_width(mut self, fraction: f64) -> Self {
        self.set_half_width(fraction);
        self
    }
    pub fn set_bandwidth(&mut self, bandwidth: Option<f64>) {
        self.bandwidth = bandwidth.filter(|b| b.is_finite() && *b > 0.0);
        self.touch();
    }
    pub fn with_bandwidth(mut self, bandwidth: f64) -> Self {
        self.set_bandwidth(Some(bandwidth));
        self
    }
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.touch();
    }
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }
    pub fn set_show_median(&mut self, show: bool) {
        self.show_median = show;
        self.touch();
    }
    pub fn with_show_median(mut self, show: bool) -> Self {
        self.set_show_median(show);
        self
    }

    fn finite_values(sample: &ViolinSample) -> Vec<f64> {
        if !sample.position.is_finite() {
            return Vec::new();
        }
        let mut values: Vec<f64> =
            sample.samples.iter().copied().filter(|v| v.is_finite()).collect();
        values.sort_by(|a, b| a.total_cmp(b));
        values
    }

    fn bandwidth_for(&self, values: &[f64], min: f64, max: f64) -> f64 {
        if let Some(bandwidth) = self.bandwidth {
            return bandwidth;
        }
        let n = values.len() as f64;
        let mean = values.iter().sum::<f64>() / n;
        let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
        let std = variance.sqrt();
        let rule = 1.06 * std * n.powf(-0.2);
        if rule.is_finite() && rule > 0.0 {
            rule
        } else {
            ((max - min) / 10.0).max(1e-6)
        }
    }

    fn median(values: &[f64]) -> f64 {
        let mid = values.len() / 2;
        if values.len().is_multiple_of(2) {
            (values[mid - 1] + values[mid]) * 0.5
        } else {
            values[mid]
        }
    }
}

impl PlotItem for ViolinItem {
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
    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }
    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.ensure_cache();
        let guard = self.cache.borrow();
        let cache = &*guard;
        if !cache.has_positions {
            return None;
        }
        let half = cache.half;
        let mut bounds = BoundsAccumulator::new();
        for curve in &cache.curves {
            bounds.add_rect(curve.position - half, curve.min, half * 2.0, curve.max - curve.min);
        }
        bounds.finish()
    }
    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        self.ensure_cache();
        let guard = self.cache.borrow();
        let cache = &*guard;
        let half = cache.half;
        if half <= 0.0 {
            self.dirty.clear();
            return;
        }
        for curve in &cache.curves {
            let pos = curve.position;
            if curve.flat {
                if let Some((a, b)) =
                    mapper.clip_segment((pos - half, curve.min), (pos + half, curve.min))
                {
                    ctx.draw_line(to_core_point(a), to_core_point(b), self.line_width, self.color);
                }
                continue;
            }
            let clipped = mapper.clip_polygon(&curve.polygon);
            if clipped.len() >= 3 {
                draw_filled_polygon(ctx, &clipped, with_alpha(self.color, self.fill_alpha));
                let mut ring = clipped.clone();
                ring.push(clipped[0]);
                let path: Vec<rust_widgets::core::Point> =
                    ring.iter().map(|p| to_core_point(*p)).collect();
                ctx.draw_path(&path, self.line_width, self.color);
            }
            if self.show_median {
                if let Some((a, b)) =
                    mapper.clip_segment((pos - half, curve.median), (pos + half, curve.median))
                {
                    ctx.draw_line(
                        to_core_point(a),
                        to_core_point(b),
                        self.line_width + 0.5,
                        self.color,
                    );
                }
            }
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
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 100.0),
        )
    }

    #[test]
    fn violin_draws_density_and_median_for_each_sample() {
        let samples = vec![
            ViolinSample::new(2.0, vec![10.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 60.0]),
            ViolinSample::new(7.0, vec![30.0, 40.0, 50.0, 50.0, 55.0, 60.0, 70.0, 80.0]),
        ];
        let item = ViolinItem::new("dist", samples).with_half_width(0.4);
        assert_eq!(item.samples().len(), 2);
        let bounds = item.bounding_rect().unwrap();
        assert_eq!(bounds.1, 10.0);
        assert_eq!(bounds.3, 70.0);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count(), 2);
        assert!(ctx.commands.iter().filter(|c| c.starts_with("path:")).count() >= 2);
        assert!(ctx.commands.iter().filter(|c| c.starts_with("line:")).count() >= 2);
        assert!(!item.dirty_notify());
    }

    #[test]
    fn violin_handles_constant_empty_and_non_finite_samples() {
        let item = ViolinItem::new(
            "flat",
            vec![
                ViolinSample::new(1.0, vec![5.0, 5.0, 5.0]),
                ViolinSample::new(2.0, vec![f64::NAN]),
                ViolinSample::new(f64::NAN, vec![1.0, 2.0]),
            ],
        );
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("line:")).count(), 1);
        let empty = ViolinItem::new("empty", vec![ViolinSample::new(1.0, Vec::new())]);
        assert!(empty.bounding_rect().is_none());
        let mut ctx = MemoryChartContext::default();
        empty.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
        let mut item = item;
        item.set_bandwidth(Some(f64::NAN));
        assert_eq!(item.bandwidth, None);
        item.set_half_width(f64::NAN);
        assert!((item.half_width - 0.35).abs() < 1e-9);
        item.set_color(Color::RED);
        item.set_show_median(false);
        item.set_visible(false);
        assert!(!item.is_visible());
    }

    #[test]
    fn density_cache_is_reused_and_invalidated_by_setters() {
        let samples = vec![ViolinSample::new(2.0, vec![10.0, 20.0, 30.0, 40.0, 50.0])];
        let mut item = ViolinItem::new("v", samples);
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        assert_eq!(item.cache.borrow().rebuilds, 1);
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(first.commands, second.commands);
        assert_eq!(item.cache.borrow().rebuilds, 1, "unchanged redraw reuses cached density");
        assert!(item.bounding_rect().is_some());
        assert_eq!(item.cache.borrow().rebuilds, 1, "bounds reuse the cached shapes");
        let first_polygon = item.cache.borrow().curves[0].polygon.clone();

        item.set_bandwidth(Some(1.0));
        let mut third = MemoryChartContext::default();
        item.draw(&map, &mut third);
        assert_eq!(item.cache.borrow().rebuilds, 2);
        assert_ne!(item.cache.borrow().curves[0].polygon, first_polygon);

        item.set_half_width(0.5);
        assert!(item.bounding_rect().is_some());
        assert_eq!(item.cache.borrow().rebuilds, 3);
        item.set_samples(vec![ViolinSample::new(6.0, vec![1.0, 2.0, 3.0, 4.0])]);
        let bounds = item.bounding_rect().expect("updated bounds");
        assert_eq!(item.cache.borrow().rebuilds, 4);
        assert!(bounds.0 < 6.0 && bounds.1 == 1.0);
    }
}
