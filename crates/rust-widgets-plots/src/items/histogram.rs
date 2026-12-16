// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Histogram item rendered from interval samples.

use std::cell::RefCell;

use rust_widgets::core::Color;

use crate::base::{Interval, IntervalSample};
use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

pub use super::symbols::BarSymbol;
use super::util::{clamp_to_canvas, format_number, is_finite_point, BoundsAccumulator, DirtyFlag};

/// Normalisation applied to histogram bin heights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistogramNormalization {
    /// Raw counts (default).
    #[default]
    Counts,
    /// Probability density: `count / (total * bin_width)` so the bars integrate to `1`.
    Density,
    /// Running cumulative counts.
    Cumulative,
}

/// Cached valid finite samples for the current data revision.
struct HistogramCache {
    /// Data revision the cache was built for.
    revision: u64,
    /// Samples with valid finite intervals and finite values.
    finite: Vec<IntervalSample>,
}

/// A histogram item: each [`IntervalSample`] is one bin whose horizontal span is
/// the sample interval and whose height is the sample value above the baseline.
pub struct HistogramItem {
    title: String,
    visible: bool,
    samples: Vec<IntervalSample>,
    color: Color,
    outline_color: Option<Color>,
    baseline: f64,
    symbol: BarSymbol,
    normalization: HistogramNormalization,
    dirty: DirtyFlag,
    /// Bumped whenever the samples change so cached bins can be reused.
    data_revision: u64,
    /// Cached valid finite samples, rebuilt only when `data_revision` changes.
    cache: RefCell<Option<HistogramCache>>,
}

impl HistogramItem {
    /// Creates a histogram from interval samples.
    pub fn new(title: impl Into<String>, samples: Vec<IntervalSample>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            samples,
            color: Color::rgb(31, 119, 180),
            outline_color: None,
            baseline: 0.0,
            symbol: BarSymbol::Rect,
            normalization: HistogramNormalization::Counts,
            dirty: DirtyFlag::new(),
            data_revision: 0,
            cache: RefCell::new(None),
        }
    }

    /// Builds a histogram with explicit normalisation and optional range limit.
    ///
    /// `range` replaces the automatic value extent; values outside it are
    /// dropped. `Cumulative` sums raw counts and `Density` normalises by total
    /// count and bin width so the bar area sums to `1.0`.
    pub fn from_values_with_options(
        title: impl Into<String>,
        values: &[f64],
        bin_count: usize,
        normalization: HistogramNormalization,
        range: Option<Interval>,
    ) -> Self {
        let mut finite: Vec<f64> =
            values.iter().copied().filter(|value| value.is_finite()).collect();
        let (min, max) = match range.filter(Interval::is_valid) {
            Some(limit) => {
                finite.retain(|value| *value >= limit.min && *value <= limit.max);
                (limit.min, limit.max)
            }
            None => {
                if finite.is_empty() {
                    let mut item = Self::new(title, Vec::new());
                    item.normalization = normalization;
                    return item;
                }
                let mut min = finite[0];
                let mut max = finite[0];
                for value in &finite[1..] {
                    min = min.min(*value);
                    max = max.max(*value);
                }
                (min, max)
            }
        };
        if finite.is_empty() {
            let mut item = Self::new(title, Vec::new());
            item.normalization = normalization;
            return item;
        }
        let bins = bin_count.max(1);
        if (max - min).abs() <= f64::EPSILON {
            let width = 1.0;
            let interval = Interval::new(min - 0.5, max + 0.5);
            let total = finite.len() as f64;
            let value = match normalization {
                HistogramNormalization::Counts => total,
                HistogramNormalization::Density => total / (total * width),
                HistogramNormalization::Cumulative => total,
            };
            let mut item = Self::new(title, vec![IntervalSample::new(interval, value)]);
            item.normalization = normalization;
            return item;
        }
        let width = (max - min) / bins as f64;
        let mut counts = vec![0usize; bins];
        for value in &finite {
            let index = (((value - min) / width).floor() as isize).clamp(0, bins as isize - 1);
            counts[index as usize] += 1;
        }
        let total = finite.len() as f64;
        let mut running = 0usize;
        let samples: Vec<IntervalSample> = counts
            .into_iter()
            .enumerate()
            .map(|(index, count)| {
                running += count;
                let value = match normalization {
                    HistogramNormalization::Counts => count as f64,
                    HistogramNormalization::Density => count as f64 / (total * width),
                    HistogramNormalization::Cumulative => running as f64,
                };
                let lo = min + width * index as f64;
                IntervalSample::new(Interval::new(lo, lo + width), value)
            })
            .collect();
        let mut item = Self::new(title, samples);
        item.normalization = normalization;
        item
    }

    /// The normalisation mode this histogram was built with.
    pub fn normalization(&self) -> HistogramNormalization {
        self.normalization
    }

    /// Builds a histogram by binning raw scalar values into `bin_count` equal bins.
    ///
    /// Non-finite values are ignored. An empty input yields no bins; a constant
    /// input yields a single bin centred on the value.
    pub fn from_values(title: impl Into<String>, values: &[f64], bin_count: usize) -> Self {
        let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
        if finite.is_empty() {
            return Self::new(title, Vec::new());
        }
        let mut min = finite[0];
        let mut max = finite[0];
        for value in &finite[1..] {
            min = min.min(*value);
            max = max.max(*value);
        }
        if (max - min).abs() <= f64::EPSILON {
            let interval = Interval::new(min - 0.5, max + 0.5);
            let sample = IntervalSample::new(interval, finite.len() as f64);
            let mut item = Self::new(title, vec![sample]);
            item.color = Color::rgb(31, 119, 180);
            return item;
        }
        let bins = bin_count.max(1);
        let width = (max - min) / bins as f64;
        let mut counts = vec![0usize; bins];
        for value in finite {
            let index = (((value - min) / width).floor() as isize).clamp(0, bins as isize - 1);
            counts[index as usize] += 1;
        }
        let samples: Vec<IntervalSample> = counts
            .into_iter()
            .enumerate()
            .map(|(i, count)| {
                let lo = min + width * i as f64;
                let hi = lo + width;
                IntervalSample::new(Interval::new(lo, hi), count as f64)
            })
            .filter(|sample| sample.value > 0.0)
            .collect();
        Self::new(title, samples)
    }

    /// Replaces the interval samples.
    pub fn set_samples(&mut self, samples: Vec<IntervalSample>) {
        self.samples = samples;
        self.data_revision = self.data_revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// The interval samples.
    pub fn samples(&self) -> &[IntervalSample] {
        &self.samples
    }

    /// Sets the fill colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Builder helper for the fill colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Sets an optional outline colour. `None` disables the outline.
    pub fn set_outline_color(&mut self, color: Option<Color>) {
        self.outline_color = color;
        self.dirty.mark();
    }

    /// Sets the baseline height.
    pub fn set_baseline(&mut self, baseline: f64) {
        self.baseline = if baseline.is_finite() { baseline } else { 0.0 };
        self.dirty.mark();
    }

    /// The baseline height.
    pub fn baseline(&self) -> f64 {
        self.baseline
    }

    /// Sets the bar symbol used to paint each bin.
    pub fn set_symbol(&mut self, symbol: BarSymbol) {
        self.symbol = symbol;
        self.dirty.mark();
    }

    /// The bar symbol.
    pub fn symbol(&self) -> BarSymbol {
        self.symbol
    }

    /// Builder helper for the bar symbol.
    pub fn with_symbol(mut self, symbol: BarSymbol) -> Self {
        self.set_symbol(symbol);
        self
    }

    /// Runs `f` with the cached valid finite samples for the current revision,
    /// rebuilding the cache only when the data revision changed.
    fn with_cache<R>(&self, f: impl FnOnce(&[IntervalSample]) -> R) -> R {
        {
            let cache = self.cache.borrow();
            if let Some(cached) = cache.as_ref() {
                if cached.revision == self.data_revision {
                    return f(&cached.finite);
                }
            }
        }
        let finite: Vec<IntervalSample> = self
            .samples
            .iter()
            .copied()
            .filter(|sample| {
                sample.interval.is_valid()
                    && sample.value.is_finite()
                    && sample.interval.min.is_finite()
                    && sample.interval.max.is_finite()
            })
            .collect();
        let result = f(&finite);
        *self.cache.borrow_mut() = Some(HistogramCache { revision: self.data_revision, finite });
        result
    }

    fn draw_bin(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext, sample: IntervalSample) {
        let canvas = mapper.canvas();
        let top_value = self.baseline + sample.value;
        if !top_value.is_finite() {
            return;
        }
        let Some(a) = mapper.map(sample.interval.min, self.baseline) else { return };
        let Some(b) = mapper.map(sample.interval.max, top_value) else { return };
        let Some(a) = clamp_to_canvas(canvas, a) else { return };
        let Some(b) = clamp_to_canvas(canvas, b) else { return };
        if (b.0 - a.0).abs() <= 0.0 || (b.1 - a.1).abs() <= 0.0 {
            return;
        }
        self.symbol.draw(ctx, a.0, a.1, b.0, b.1, self.color);
        if let Some(outline) = self.outline_color {
            let left = a.0.min(b.0);
            let right = a.0.max(b.0);
            let top = a.1.min(b.1);
            let bottom = a.1.max(b.1);
            let ring = [
                rust_widgets::core::Point::from_f32(left, top),
                rust_widgets::core::Point::from_f32(right, top),
                rust_widgets::core::Point::from_f32(right, bottom),
                rust_widgets::core::Point::from_f32(left, bottom),
                rust_widgets::core::Point::from_f32(left, top),
            ];
            ctx.draw_path(&ring, 1.0, outline);
        }
    }
}

impl PlotItem for HistogramItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        let name = if self.title.is_empty() { "histogram".to_string() } else { self.title.clone() };
        let points = self
            .samples
            .iter()
            .map(|sample| ((sample.interval.min + sample.interval.max) * 0.5, sample.value))
            .collect();
        vec![(name, points)]
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.dirty.mark();
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.with_cache(|finite| {
            if finite.is_empty() {
                return None;
            }
            let mut bounds = BoundsAccumulator::new();
            for sample in finite {
                bounds.add_point(sample.interval.min, self.baseline);
                bounds.add_point(sample.interval.max, self.baseline);
                bounds.add_point(sample.interval.min, self.baseline + sample.value);
                bounds.add_point(sample.interval.max, self.baseline + sample.value);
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

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.with_cache(|finite| {
            if finite.is_empty() {
                return None;
            }
            let exact = finite.iter().find(|sample| sample.interval.contains(x)).copied();
            let sample = match exact {
                Some(sample) => sample,
                None => {
                    let mut min_x = f64::INFINITY;
                    let mut max_x = f64::NEG_INFINITY;
                    for s in finite {
                        min_x = min_x.min(s.interval.min);
                        max_x = max_x.max(s.interval.max);
                    }
                    let tolerance = ((max_x - min_x).abs() * 0.05).max(1e-9);
                    let mut best: Option<(IntervalSample, f64)> = None;
                    for s in finite {
                        if !is_finite_point((s.interval.min, s.value)) {
                            continue;
                        }
                        let mid = (s.interval.min + s.interval.max) * 0.5;
                        let distance = (mid - x).abs();
                        if best.is_none_or(|(_, current)| distance < current) {
                            best = Some((*s, distance));
                        }
                    }
                    let (candidate, distance) = best?;
                    if distance > tolerance {
                        return None;
                    }
                    candidate
                }
            };
            let prefix = if self.title.is_empty() { "bin" } else { self.title.as_str() };
            Some(format!(
                "{}: [{}, {}] = {}",
                prefix,
                format_number(sample.interval.min),
                format_number(sample.interval.max),
                format_number(sample.value)
            ))
        })
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        self.with_cache(|finite| {
            for sample in finite {
                self.draw_bin(mapper, ctx, *sample);
            }
        });
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for HistogramItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistogramItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("samples", &self.samples)
            .field("color", &self.color)
            .field("outline_color", &self.outline_color)
            .field("baseline", &self.baseline)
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

    fn commands(item: &HistogramItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = HistogramItem::new("empty", Vec::new());
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(1.0, 1.0).is_none());

        let single =
            HistogramItem::new("single", vec![IntervalSample::new(Interval::new(4.0, 6.0), 5.0)]);
        assert_eq!(commands(&single).len(), 1);
        assert!(single.bounding_rect().is_some());

        let out =
            HistogramItem::new("out", vec![IntervalSample::new(Interval::new(100.0, 101.0), 2.0)]);
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn value_binning_builds_samples() {
        let item = HistogramItem::from_values("hist", &[1.0, 2.0, 2.0, 3.0, 4.0], 2);
        assert_eq!(item.samples().len(), 2);
        let total: f64 = item.samples().iter().map(|s| s.value).sum();
        assert_eq!(total, 5.0);
        let constant = HistogramItem::from_values("const", &[2.0, 2.0, 2.0], 4);
        assert_eq!(constant.samples().len(), 1);
        assert_eq!(constant.samples()[0].value, 3.0);
        assert!(HistogramItem::from_values("nan", &[f64::NAN], 2).samples().is_empty());
    }

    #[test]
    fn normalization_and_range_options() {
        let values = [0.5, 1.5, 2.5, 3.5, 4.5, 8.0, 12.0];
        let limit = Interval::new(0.0, 5.0);
        let limited = HistogramItem::from_values_with_options(
            "limited",
            &values,
            5,
            HistogramNormalization::Counts,
            Some(limit),
        );
        assert_eq!(limited.normalization(), HistogramNormalization::Counts);
        let total: f64 = limited.samples().iter().map(|sample| sample.value).sum();
        assert_eq!(total, 5.0, "values outside the range are dropped");
        assert!(limited
            .samples()
            .iter()
            .all(|sample| sample.interval.min >= 0.0 && sample.interval.max <= 5.0 + 1e-9));

        let density = HistogramItem::from_values_with_options(
            "density",
            &values,
            5,
            HistogramNormalization::Density,
            Some(limit),
        );
        assert_eq!(density.normalization(), HistogramNormalization::Density);
        let area: f64 = density
            .samples()
            .iter()
            .map(|sample| sample.value * (sample.interval.max - sample.interval.min))
            .sum();
        assert!((area - 1.0).abs() < 1e-9, "density integrates to one: {area}");

        let cumulative = HistogramItem::from_values_with_options(
            "cumulative",
            &values,
            5,
            HistogramNormalization::Cumulative,
            Some(limit),
        );
        let heights: Vec<f64> = cumulative.samples().iter().map(|sample| sample.value).collect();
        assert!(heights.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(heights.last().copied(), Some(5.0));

        let empty = HistogramItem::from_values_with_options(
            "empty",
            &[],
            4,
            HistogramNormalization::Density,
            None,
        );
        assert!(empty.samples().is_empty());
        assert_eq!(empty.normalization(), HistogramNormalization::Density);
    }

    #[test]
    fn symbols_outline_and_tooltip() {
        let mut item = HistogramItem::from_values("hist", &[1.0, 2.0, 2.0, 3.0], 2)
            .with_color(Color::rgb(10, 20, 30))
            .with_symbol(BarSymbol::Triangle);
        item.set_outline_color(Some(Color::BLACK));
        item.set_baseline(0.5);
        assert_eq!(item.baseline(), 0.5);
        assert!(!commands(&item).is_empty());
        let text = item.tooltip(1.5, 0.0).expect("inside a bin");
        assert!(text.contains("hist"), "{text}");
        assert!(item.tooltip(f64::NAN, 0.0).is_none());
    }
}
