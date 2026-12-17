// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Grouped and stacked multi-value bar item built from [`SetSample`] groups.

use std::cell::RefCell;

use rust_widgets::core::Color;

use crate::base::SetSample;
use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

pub use super::symbols::BarSymbol;
use super::util::{
    bounds_from_points, category_half_width, clamp_to_canvas, is_finite_point, point_tooltip,
    BoundsAccumulator, DirtyFlag,
};

const DEFAULT_PALETTE: [Color; 8] = [
    Color::rgb(31, 119, 180),
    Color::rgb(255, 127, 14),
    Color::rgb(44, 160, 44),
    Color::rgb(214, 39, 40),
    Color::rgb(148, 103, 189),
    Color::rgb(140, 86, 75),
    Color::rgb(227, 119, 194),
    Color::rgb(127, 127, 127),
];

/// Cached group geometry for one data revision.
struct MultiBarCache {
    revision: u64,
    groups: Vec<(f64, Vec<f64>)>,
    categories: Vec<f64>,
    points: Vec<(f64, f64)>,
    max_series: usize,
    #[cfg(test)]
    rebuilds: usize,
}

/// A multi-value bar item that renders each [`SetSample`] as one group.
///
/// Within a group, `SetSample.samples` supplies one bar per value: the bars are
/// laid out side by side when `stacked` is false and accumulated from the
/// baseline when it is true. `SetSample.value` positions the group on the x axis.
pub struct MultiBarItem {
    title: String,
    visible: bool,
    samples: Vec<SetSample>,
    group_width: f64,
    stacked: bool,
    baseline: f64,
    labels: Vec<String>,
    palette: Vec<Color>,
    symbol: BarSymbol,
    dirty: DirtyFlag,
    data_revision: u64,
    cache: RefCell<Option<MultiBarCache>>,
}

impl MultiBarItem {
    /// Creates an empty multi-bar item.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            samples: Vec::new(),
            group_width: 0.8,
            stacked: false,
            baseline: 0.0,
            labels: Vec::new(),
            palette: Vec::new(),
            symbol: BarSymbol::Rect,
            dirty: DirtyFlag::new(),
            data_revision: 0,
            cache: RefCell::new(None),
        }
    }

    /// Builder helper replacing the group samples.
    pub fn with_samples(mut self, samples: Vec<SetSample>) -> Self {
        self.set_samples(samples);
        self
    }

    /// Builder helper setting the group width fraction.
    pub fn with_group_width(mut self, group_width: f64) -> Self {
        self.set_group_width(group_width);
        self
    }

    /// Builder helper enabling or disabling stacking.
    pub fn with_stacked(mut self, stacked: bool) -> Self {
        self.set_stacked(stacked);
        self
    }

    /// Builder helper setting the per-value labels.
    pub fn with_labels(mut self, labels: Vec<String>) -> Self {
        self.set_labels(labels);
        self
    }

    /// Builder helper setting the bar symbol.
    pub fn with_symbol(mut self, symbol: BarSymbol) -> Self {
        self.set_symbol(symbol);
        self
    }

    /// Advances the cache revision and marks the item dirty.
    fn touch(&mut self) {
        self.data_revision = self.data_revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// Replaces the group samples.
    pub fn set_samples(&mut self, samples: Vec<SetSample>) {
        self.samples = samples;
        self.touch();
    }

    /// The configured group samples.
    pub fn samples(&self) -> &[SetSample] {
        &self.samples
    }

    /// The group width as a fraction (`0.05..=1.0`) of the category spacing.
    pub fn group_width(&self) -> f64 {
        self.group_width
    }

    /// Sets the group width fraction.
    pub fn set_group_width(&mut self, fraction: f64) {
        self.group_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.8 };
        self.touch();
    }

    /// Enables or disables stacking of values within each group.
    pub fn set_stacked(&mut self, stacked: bool) {
        self.stacked = stacked;
        self.touch();
    }

    /// Whether values are stacked within each group.
    pub fn is_stacked(&self) -> bool {
        self.stacked
    }

    /// Sets the baseline value bars grow from.
    pub fn set_baseline(&mut self, baseline: f64) {
        self.baseline = if baseline.is_finite() { baseline } else { 0.0 };
        self.touch();
    }

    /// The baseline value.
    pub fn baseline(&self) -> f64 {
        self.baseline
    }

    /// The per-value series labels.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Replaces the per-value series labels.
    pub fn set_labels(&mut self, labels: Vec<String>) {
        self.labels = labels;
        self.touch();
    }

    /// Sets one uniform colour for every value series.
    pub fn set_color(&mut self, color: Color) {
        self.palette = vec![color];
        self.touch();
    }

    /// Sets the colour of one value series slot without touching other slots.
    pub fn set_series_color(&mut self, index: usize, color: Color) {
        if self.palette.is_empty() {
            self.palette = DEFAULT_PALETTE.to_vec();
        }
        if index >= self.palette.len() {
            let start = self.palette.len();
            self.palette.resize(index + 1, DEFAULT_PALETTE[start % DEFAULT_PALETTE.len()]);
        }
        self.palette[index] = color;
        self.touch();
    }

    /// The resolved colour for one value series slot.
    pub fn series_color(&self, index: usize) -> Color {
        if self.palette.is_empty() {
            DEFAULT_PALETTE[index % DEFAULT_PALETTE.len()]
        } else {
            self.palette[index % self.palette.len()]
        }
    }

    /// Sets the bar symbol.
    pub fn set_symbol(&mut self, symbol: BarSymbol) {
        self.symbol = symbol;
        self.touch();
    }

    /// The bar symbol.
    pub fn symbol(&self) -> BarSymbol {
        self.symbol
    }

    /// Runs `f` with cached group geometry, rebuilding it after a data revision change.
    fn with_cache<R>(&self, f: impl FnOnce(&MultiBarCache) -> R) -> R {
        {
            let cache = self.cache.borrow();
            if let Some(cached) = cache.as_ref() {
                if cached.revision == self.data_revision {
                    return f(cached);
                }
            }
        }
        let mut groups = Vec::new();
        let mut categories = Vec::new();
        let mut max_series = 0usize;
        for sample in &self.samples {
            if !sample.value.is_finite() {
                continue;
            }
            max_series = max_series.max(sample.samples.len());
            categories.push(sample.value);
            groups.push((sample.value, sample.samples.clone()));
        }
        categories.sort_by(|a, b| a.total_cmp(b));
        categories.dedup();
        let mut points = Vec::new();
        for (x, values) in &groups {
            if self.stacked {
                let mut positive = self.baseline;
                let mut negative = self.baseline;
                for value in values.iter().copied() {
                    if !value.is_finite() {
                        continue;
                    }
                    if value >= 0.0 {
                        positive += value;
                        points.push((*x, positive));
                    } else {
                        negative += value;
                        points.push((*x, negative));
                    }
                }
            } else {
                for value in values.iter().copied() {
                    if value.is_finite() {
                        points.push((*x, value));
                    }
                }
            }
        }
        let points: Vec<(f64, f64)> =
            points.into_iter().filter(|point| is_finite_point(*point)).collect();
        #[cfg(test)]
        let rebuilds = self.cache.borrow().as_ref().map_or(1, |cache| cache.rebuilds + 1);
        let built = MultiBarCache {
            revision: self.data_revision,
            groups,
            categories,
            points,
            max_series,
            #[cfg(test)]
            rebuilds,
        };
        let result = f(&built);
        *self.cache.borrow_mut() = Some(built);
        result
    }

    fn draw_bar(
        &self,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
        x0: f64,
        x1: f64,
        base: f64,
        value: f64,
        color: Color,
    ) {
        let canvas = mapper.canvas();
        let Some(a) = mapper.map(x0, base) else { return };
        let Some(b) = mapper.map(x1, value) else { return };
        let Some(a) = clamp_to_canvas(canvas, a) else { return };
        let Some(b) = clamp_to_canvas(canvas, b) else { return };
        if (b.0 - a.0).abs() <= 0.0 || (b.1 - a.1).abs() <= 0.0 {
            return;
        }
        self.symbol.draw(ctx, a.0, a.1, b.0, b.1, color);
    }
}

impl PlotItem for MultiBarItem {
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
        self.with_cache(|cache| {
            let base = bounds_from_points(&cache.points)?;
            let half = category_half_width(&cache.categories, self.group_width);
            let mut bounds = BoundsAccumulator::new();
            bounds.add_rect(base.0, base.1, base.2, base.3);
            bounds.add_point(base.0 - half, self.baseline);
            bounds.add_point(base.0 + base.2 + half, self.baseline);
            bounds.finish()
        })
    }

    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }

    fn legend_color(&self) -> Option<Color> {
        Some(self.series_color(0))
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        self.with_cache(|cache| {
            let name = if self.title.is_empty() { "bars" } else { self.title.as_str() };
            point_tooltip(name, &cache.points, x, y)
        })
    }

    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        let max_series = self
            .samples
            .iter()
            .filter(|sample| sample.value.is_finite())
            .map(|sample| sample.samples.len())
            .max()
            .unwrap_or(0);
        (0..max_series)
            .filter_map(|index| {
                let points: Vec<(f64, f64)> = self
                    .samples
                    .iter()
                    .filter(|sample| sample.value.is_finite())
                    .filter_map(|sample| {
                        let value = *sample.samples.get(index)?;
                        value.is_finite().then_some((sample.value, value))
                    })
                    .collect();
                if points.is_empty() {
                    return None;
                }
                let name = self
                    .labels
                    .get(index)
                    .cloned()
                    .filter(|label| !label.is_empty())
                    .unwrap_or_else(|| {
                        if self.title.is_empty() {
                            format!("series {}", index + 1)
                        } else {
                            format!("{} {}", self.title, index + 1)
                        }
                    });
                Some((name, points))
            })
            .collect()
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible || self.samples.is_empty() {
            return;
        }
        let drew = self.with_cache(|cache| {
            if cache.points.is_empty() || cache.categories.is_empty() {
                return false;
            }
            let half = category_half_width(&cache.categories, self.group_width);
            if !half.is_finite() || half <= 0.0 {
                return false;
            }
            let series_count = cache.max_series.max(1);
            let slot = (half * 2.0) / series_count as f64;
            for (category, values) in &cache.groups {
                if self.stacked {
                    let mut positive_base = self.baseline;
                    let mut negative_base = self.baseline;
                    for (index, value) in values.iter().copied().enumerate() {
                        if !value.is_finite() {
                            continue;
                        }
                        let (start, end) = if value >= 0.0 {
                            let start = positive_base;
                            let end = positive_base + value;
                            positive_base = end;
                            (start, end)
                        } else {
                            let start = negative_base;
                            let end = negative_base + value;
                            negative_base = end;
                            (start, end)
                        };
                        self.draw_bar(
                            mapper,
                            ctx,
                            category - half,
                            category + half,
                            start,
                            end,
                            self.series_color(index),
                        );
                    }
                } else {
                    for (index, value) in values.iter().copied().enumerate() {
                        if !value.is_finite() {
                            continue;
                        }
                        let left = category - half + slot * index as f64;
                        let right = left + slot;
                        self.draw_bar(
                            mapper,
                            ctx,
                            left,
                            right,
                            self.baseline,
                            value,
                            self.series_color(index),
                        );
                    }
                }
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

impl std::fmt::Debug for MultiBarItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MultiBarItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("samples", &self.samples)
            .field("group_width", &self.group_width)
            .field("stacked", &self.stacked)
            .field("baseline", &self.baseline)
            .field("labels", &self.labels)
            .field("symbol", &self.symbol)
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
            Rect::new(0, 0, 200, 100),
            Interval::new(-1.0, 3.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &MultiBarItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    fn sample_groups() -> Vec<SetSample> {
        vec![SetSample::new(0.0, vec![3.0, 2.0]), SetSample::new(1.0, vec![4.0, 1.0])]
    }

    #[test]
    fn grouped_layout_draws_one_bar_per_value_and_series_data() {
        let item = MultiBarItem::new("sales")
            .with_samples(sample_groups())
            .with_labels(vec!["A".into(), "B".into()]);
        assert_eq!(item.samples().len(), 2);
        assert_eq!(item.labels(), ["A", "B"]);
        assert_eq!(item.group_width(), 0.8);
        assert!(!item.is_stacked());
        let grouped = commands(&item);
        assert_eq!(grouped.len(), 4, "two groups x two values");
        assert_ne!(grouped[0], grouped[1], "grouped slots are distinct");
        let series = item.series_data();
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].0, "A");
        assert_eq!(series[0].1, vec![(0.0, 3.0), (1.0, 4.0)]);
        assert_eq!(series[1].1, vec![(0.0, 2.0), (1.0, 1.0)]);
        let bounds = item.bounding_rect().expect("bounds");
        assert!(bounds.0 < 0.0 && bounds.1 == 0.0);
        assert!(bounds.1 + bounds.3 >= 4.0);
        assert_eq!(item.legend_label(), Some("sales"));
        assert!(item.tooltip(0.0, 3.0).is_some());
        assert!(item.tooltip(50.0, 50.0).is_none());
    }

    #[test]
    fn stacked_layout_accumulates_from_baseline() {
        let mut item = MultiBarItem::new("sales").with_samples(sample_groups()).with_stacked(true);
        assert!(item.is_stacked());
        let stacked = commands(&item);
        assert_eq!(stacked.len(), 4);
        let bounds = item.bounding_rect().expect("stacked bounds");
        assert!(bounds.1 + bounds.3 >= 5.0, "stacked total reaches 3 + 2");

        item.set_baseline(1.0);
        item.set_stacked(false);
        let grouped = commands(&item);
        assert_ne!(stacked, grouped);
        let bounds = item.bounding_rect().expect("grouped bounds");
        assert_eq!(bounds.1, 1.0, "baseline included in bounds");
        assert_eq!(bounds.1 + bounds.3, 4.0);
    }

    #[test]
    fn cache_rebuilds_only_when_data_or_layout_changes() {
        let mut item = MultiBarItem::new("sales").with_samples(sample_groups());
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        assert_eq!(item.cache.borrow().as_ref().unwrap().rebuilds, 1);
        let bounds = item.bounding_rect();
        assert!(bounds.is_some());
        assert!(item.tooltip(0.0, 3.0).is_some());
        assert_eq!(
            item.cache.borrow().as_ref().unwrap().rebuilds,
            1,
            "draw, bounds and tooltip share the cache"
        );
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(first.commands, second.commands);
        assert_eq!(item.cache.borrow().as_ref().unwrap().rebuilds, 1);

        item.set_group_width(0.4);
        let _ = item.bounding_rect();
        assert_eq!(item.cache.borrow().as_ref().unwrap().rebuilds, 2);
        item.set_samples(vec![SetSample::new(2.0, vec![5.0])]);
        let mut third = MemoryChartContext::default();
        item.draw(&map, &mut third);
        assert_eq!(item.cache.borrow().as_ref().unwrap().rebuilds, 3);
        assert_ne!(third.commands, first.commands);
    }

    #[test]
    fn empty_and_degenerate_samples_are_ignored() {
        let empty = MultiBarItem::new("empty");
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        let sparse = MultiBarItem::new("sparse").with_samples(vec![
            SetSample::new(f64::NAN, vec![1.0]),
            SetSample::new(1.0, vec![f64::NAN, 2.0]),
        ]);
        assert!(sparse.bounding_rect().is_some());
        assert_eq!(commands(&sparse).len(), 1, "only the finite value draws");
        let mut item = MultiBarItem::new("symbols").with_samples(sample_groups());
        item.set_symbol(BarSymbol::Diamond);
        assert_eq!(item.symbol(), BarSymbol::Diamond);
        item.set_color(Color::RED);
        assert_eq!(item.series_color(0), Color::RED);
        item.set_series_color(1, Color::GREEN);
        assert_eq!(item.series_color(1), Color::GREEN);
    }
}
