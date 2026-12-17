// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Bar item supporting single series, grouped multi-series, stacked bars and
//! selectable bar symbols.

use std::cell::RefCell;

use rust_widgets::core::Color;

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

pub use super::symbols::BarSymbol;
use super::util::{
    bounds_from_points, category_half_width, clamp_to_canvas, is_finite_point, point_tooltip,
    BoundsAccumulator, DirtyFlag,
};

/// One named bar series: `(category x, value)` samples plus a draw colour.
#[derive(Debug, Clone, PartialEq)]
pub struct BarSeries {
    /// Series name used for legends and tooltips.
    pub name: String,
    /// `(x, value)` bar samples.
    pub points: Vec<(f64, f64)>,
    /// Fill colour of the bars.
    pub color: Color,
}

impl BarSeries {
    /// Creates a bar series with the default series colour.
    pub fn new(name: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self { name: name.into(), points, color: Color::rgb(31, 119, 180) }
    }

    /// Sets the series colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

/// Cached point and category geometry for the current data revision.
struct BarsCache {
    /// Data revision the cache was built for.
    revision: u64,
    /// Finite points across all series, in series order.
    points: Vec<(f64, f64)>,
    /// X coordinate of every entry in `points`, used for bounds spacing.
    point_xs: Vec<f64>,
    /// Sorted unique finite category positions.
    categories: Vec<f64>,
}

/// A bar item that renders one or more [`BarSeries`] at shared category positions.
///
/// With a single series the bars stand alone. Multiple series are either grouped
/// side by side or stacked from the baseline, controlled by [`Self::set_stacked`].
pub struct BarsItem {
    title: String,
    visible: bool,
    series: Vec<BarSeries>,
    stacked: bool,
    horizontal: bool,
    baseline: f64,
    bar_width: f64,
    symbol: BarSymbol,
    dirty: DirtyFlag,
    /// Bumped whenever the item's data changes so cached geometry can be reused.
    data_revision: u64,
    /// Cached point and category geometry, rebuilt only when `data_revision` changes.
    cache: RefCell<Option<BarsCache>>,
}

impl BarsItem {
    /// Creates an empty bar item.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            series: Vec::new(),
            stacked: false,
            horizontal: false,
            baseline: 0.0,
            bar_width: 0.8,
            symbol: BarSymbol::Rect,
            dirty: DirtyFlag::new(),
            data_revision: 0,
            cache: RefCell::new(None),
        }
    }

    /// Creates a bar item from one default-coloured series.
    pub fn from_points(title: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        let title = title.into();
        let mut item = Self::new(title.clone());
        item.add_series(BarSeries::new(title, points));
        item
    }

    /// Adds a series and returns the item for chaining.
    pub fn with_series(mut self, series: BarSeries) -> Self {
        self.add_series(series);
        self
    }

    /// Appends a series.
    pub fn add_series(&mut self, series: BarSeries) {
        self.series.push(series);
        self.invalidate_cache();
        self.dirty.mark();
    }

    /// The configured series.
    pub fn series(&self) -> &[BarSeries] {
        &self.series
    }

    /// Sets the fill colour of every series.
    pub fn set_color(&mut self, color: Color) {
        for series in &mut self.series {
            series.color = color;
        }
        self.invalidate_cache();
        self.dirty.mark();
    }

    /// Enables or disables stacking of multiple series.
    pub fn set_stacked(&mut self, stacked: bool) {
        self.stacked = stacked;
        self.invalidate_cache();
        self.dirty.mark();
    }

    /// Whether series are stacked.
    pub fn is_stacked(&self) -> bool {
        self.stacked
    }

    /// Draws bars horizontally: categories run along the y axis and values along x.
    pub fn set_horizontal(&mut self, horizontal: bool) {
        self.horizontal = horizontal;
        self.invalidate_cache();
        self.dirty.mark();
    }

    /// Whether bars are drawn horizontally.
    pub fn is_horizontal(&self) -> bool {
        self.horizontal
    }

    /// Builder helper for horizontal bars.
    pub fn with_horizontal(mut self, horizontal: bool) -> Self {
        self.set_horizontal(horizontal);
        self
    }

    /// Sets the baseline value bars grow from.
    pub fn set_baseline(&mut self, baseline: f64) {
        self.baseline = if baseline.is_finite() { baseline } else { 0.0 };
        self.invalidate_cache();
        self.dirty.mark();
    }

    /// The baseline value.
    pub fn baseline(&self) -> f64 {
        self.baseline
    }

    /// Sets the bar width as a fraction (`0.05..=1.0`) of the category spacing.
    pub fn set_bar_width(&mut self, fraction: f64) {
        self.bar_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.8 };
        self.invalidate_cache();
        self.dirty.mark();
    }

    /// Sets the bar symbol.
    pub fn set_symbol(&mut self, symbol: BarSymbol) {
        self.symbol = symbol;
        self.invalidate_cache();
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

    /// Advances the data revision so cached geometry is rebuilt on the next read.
    fn invalidate_cache(&mut self) {
        self.data_revision = self.data_revision.wrapping_add(1);
    }

    /// Runs `f` with the cached point/category geometry for the current revision,
    /// rebuilding the cache only when the data revision changed.
    fn with_cache<R>(&self, f: impl FnOnce(&BarsCache) -> R) -> R {
        {
            let cache = self.cache.borrow();
            if let Some(cached) = cache.as_ref() {
                if cached.revision == self.data_revision {
                    return f(cached);
                }
            }
        }
        let points: Vec<(f64, f64)> = self
            .series
            .iter()
            .flat_map(|series| series.points.iter().copied())
            .filter(|p| is_finite_point(*p))
            .collect();
        let point_xs: Vec<f64> = points.iter().map(|p| p.0).collect();
        let mut categories: Vec<f64> = self
            .series
            .iter()
            .flat_map(|series| series.points.iter().map(|p| p.0))
            .filter(|x| x.is_finite())
            .collect();
        categories.sort_by(|a, b| a.total_cmp(b));
        categories.dedup();
        let built = BarsCache { revision: self.data_revision, points, point_xs, categories };
        let result = f(&built);
        *self.cache.borrow_mut() = Some(built);
        result
    }

    fn value_at(series: &BarSeries, x: f64) -> Option<f64> {
        series.points.iter().find(|(px, py)| *px == x && py.is_finite()).map(|(_, py)| *py)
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
        let mapped = if self.horizontal {
            (mapper.map(base, x0), mapper.map(value, x1))
        } else {
            (mapper.map(x0, base), mapper.map(x1, value))
        };
        let (Some(a), Some(b)) = mapped else { return };
        let Some(a) = clamp_to_canvas(canvas, a) else { return };
        let Some(b) = clamp_to_canvas(canvas, b) else { return };
        if (b.0 - a.0).abs() <= 0.0 || (b.1 - a.1).abs() <= 0.0 {
            return;
        }
        self.symbol.draw(ctx, a.0, a.1, b.0, b.1, color);
    }
}

impl PlotItem for BarsItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.invalidate_cache();
        self.dirty.mark();
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        self.with_cache(|cache| {
            let base = bounds_from_points(&cache.points)?;
            let half = category_half_width(&cache.point_xs, self.bar_width);
            let mut bounds = BoundsAccumulator::new();
            if self.horizontal {
                let min_category = base.0;
                let max_category = base.0 + base.2;
                let min_value = base.1;
                let max_value = base.1 + base.3;
                bounds.add_point(min_value, min_category - half);
                bounds.add_point(max_value, max_category + half);
                bounds.add_point(self.baseline, min_category - half);
                bounds.add_point(self.baseline, max_category + half);
            } else {
                bounds.add_rect(base.0, base.1, base.2, base.3);
                bounds.add_point(base.0 - half, self.baseline);
                bounds.add_point(base.0 + base.2 + half, self.baseline);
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

    fn legend_color(&self) -> Option<rust_widgets::core::Color> {
        self.series.first().map(|series| series.color)
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        self.with_cache(|cache| {
            let name = if self.title.is_empty() { "bars" } else { self.title.as_str() };
            if self.horizontal {
                // Horizontal queries arrive as (value, category), while cached points stay
                // (category, value); swapping the query keeps the displayed sample unchanged.
                point_tooltip(name, &cache.points, y, x)
            } else {
                point_tooltip(name, &cache.points, x, y)
            }
        })
    }

    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        self.series
            .iter()
            .map(|series| {
                let name =
                    if series.name.is_empty() { self.title.clone() } else { series.name.clone() };
                (name, series.points.clone())
            })
            .collect()
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible || self.series.is_empty() {
            return;
        }
        let drew = self.with_cache(|cache| {
            if cache.points.is_empty() || cache.categories.is_empty() {
                return false;
            }
            let half = category_half_width(&cache.categories, self.bar_width);
            if !half.is_finite() || half <= 0.0 {
                return false;
            }
            let series_count = self.series.len().max(1);
            let slot = (half * 2.0) / series_count as f64;

            for &category in &cache.categories {
                if self.stacked {
                    let mut positive_base = self.baseline;
                    let mut negative_base = self.baseline;
                    for series in &self.series {
                        let Some(value) = Self::value_at(series, category) else {
                            continue;
                        };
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
                            series.color,
                        );
                    }
                } else {
                    for (index, series) in self.series.iter().enumerate() {
                        let Some(value) = Self::value_at(series, category) else {
                            continue;
                        };
                        let left = category - half + slot * index as f64;
                        let right = left + slot;
                        self.draw_bar(mapper, ctx, left, right, self.baseline, value, series.color);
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

impl std::fmt::Debug for BarsItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BarsItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("series", &self.series)
            .field("stacked", &self.stacked)
            .field("horizontal", &self.horizontal)
            .field("baseline", &self.baseline)
            .field("bar_width", &self.bar_width)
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
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &BarsItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = BarsItem::new("empty");
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());

        let single = BarsItem::from_points("single", vec![(5.0, 5.0)]);
        assert_eq!(commands(&single).len(), 1);
        assert!(single.bounding_rect().is_some());

        let out = BarsItem::from_points("out", vec![(100.0, 100.0), (200.0, 50.0)]);
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn grouped_and_stacked_multi_series() {
        let mut item = BarsItem::new("multi")
            .with_series(BarSeries::new("a", vec![(1.0, 3.0), (2.0, 4.0)]))
            .with_series(BarSeries::new("b", vec![(1.0, 2.0), (2.0, 1.0)]));
        let grouped = commands(&item);
        assert_eq!(grouped.len(), 4, "two series x two categories");

        item.set_stacked(true);
        assert!(item.is_stacked());
        let stacked = commands(&item);
        assert_eq!(stacked.len(), 4);
        assert_ne!(grouped, stacked, "stacking changes bar geometry");
    }

    #[test]
    fn symbols_and_baseline_and_tooltip() {
        for symbol in [
            BarSymbol::Rect,
            BarSymbol::RoundRect,
            BarSymbol::Triangle,
            BarSymbol::Diamond,
            BarSymbol::Line,
        ] {
            let item =
                BarsItem::from_points("bars", vec![(2.0, 5.0), (5.0, 3.0)]).with_symbol(symbol);
            assert!(!commands(&item).is_empty(), "{symbol:?} should draw");
        }
        let mut item = BarsItem::from_points("bars", vec![(5.0, 5.0)]);
        item.set_baseline(-1.0);
        assert_eq!(item.baseline(), -1.0);
        item.set_bar_width(0.5);
        assert_eq!(item.legend_label(), Some("bars"));
        assert_eq!(item.symbol(), BarSymbol::Rect);
        assert_eq!(item.tooltip(5.0, 5.0).as_deref(), Some("bars: (5, 5)"));
        assert!(item.dirty_notify());
    }

    #[test]
    fn horizontal_swaps_axes_for_draw_bounds_and_tooltip() {
        let mut item = BarsItem::from_points("bars", vec![(2.0, 5.0), (6.0, 3.0)]);
        assert!(!item.is_horizontal());
        let vertical = commands(&item);
        let vertical_bounds = item.bounding_rect().expect("vertical bounds");

        item.set_horizontal(true);
        assert!(item.is_horizontal());
        assert!(item.dirty_notify(), "orientation setter marks the item dirty");
        let horizontal = commands(&item);
        assert_eq!(horizontal.len(), 2, "one rectangle per category");
        assert_ne!(vertical, horizontal, "horizontal bars swap x and y geometry");
        let horizontal_bounds = item.bounding_rect().expect("horizontal bounds");
        assert_ne!(vertical_bounds, horizontal_bounds);
        // Horizontal bounds span values on x and categories on y.
        assert!(horizontal_bounds.0 <= 0.0 && horizontal_bounds.0 + horizontal_bounds.2 >= 5.0);
        assert!(
            horizontal_bounds.1 <= 2.0 - 0.4 && horizontal_bounds.1 + horizontal_bounds.3 >= 6.4,
            "category extent sits on y: {horizontal_bounds:?}"
        );
        // Horizontal tooltip queries use (value, category).
        assert_eq!(item.tooltip(5.0, 2.0).as_deref(), Some("bars: (2, 5)"));

        let built = BarsItem::from_points("bars", vec![(1.0, 2.0)]).with_horizontal(true);
        assert!(built.is_horizontal());
        assert_eq!(commands(&built).len(), 1);
    }
}
