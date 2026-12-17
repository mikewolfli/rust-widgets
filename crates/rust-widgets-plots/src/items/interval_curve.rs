// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Interval curve item: an upper/lower bound band and/or interval bars.

use std::cell::RefCell;

use rust_widgets::core::{Color, Point, Rect};

use crate::base::Interval;
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

pub use super::symbols::IntervalBar;
use super::util::{
    category_half_width, clamp_to_canvas, format_number, is_finite_point, with_alpha,
    BoundsAccumulator, DirtyFlag,
};

/// One interval-curve sample: `x` with a lower and upper bound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntervalPoint {
    /// Horizontal position.
    pub x: f64,
    /// Lower bound of the interval.
    pub lower: f64,
    /// Upper bound of the interval.
    pub upper: f64,
}

impl IntervalPoint {
    /// Creates a sample, ordering `lower` and `upper`.
    pub fn new(x: f64, lower: f64, upper: f64) -> Self {
        let (lower, upper) = if lower <= upper { (lower, upper) } else { (upper, lower) };
        Self { x, lower, upper }
    }

    /// Creates a sample from an x position and a vertical [`Interval`].
    pub fn from_interval(x: f64, interval: Interval) -> Self {
        Self { x, lower: interval.min, upper: interval.max }
    }

    /// Whether all fields are finite.
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.lower.is_finite() && self.upper.is_finite()
    }
}

/// Rendering style of an [`IntervalCurveItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IntervalCurveStyle {
    /// Filled band between the lower and upper bounds, with outlines.
    #[default]
    Band,
    /// One interval bar per sample.
    Bars,
    /// Both the filled band and interval bars.
    Both,
    /// Upper/lower outlines with a width-graded fill between them.
    Tube,
}

/// Bit-level identity of the mapper inputs that determine pixel geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IntervalMapperKey {
    canvas: Rect,
    x_source: (u64, u64),
    y_source: (u64, u64),
    x_valid: bool,
    y_valid: bool,
    x_probes: [Option<u32>; 3],
    y_probes: [Option<u32>; 3],
    data_per_pixel: Option<(u64, u64)>,
}

/// Identity of the derived pixel geometry: the item revision plus the mapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IntervalGeometryKey {
    revision: u64,
    mapper: IntervalMapperKey,
}

/// Finite samples and pixel geometry reused across frames.
#[derive(Debug, Default)]
struct IntervalCurveCache {
    data_revision: Option<u64>,
    finite: Vec<IntervalPoint>,
    xs: Vec<f64>,
    bar_half: f64,
    bounds_ready: bool,
    bounds: Option<(f64, f64, f64, f64)>,
    geometry_key: Option<IntervalGeometryKey>,
    fill_polygon: Vec<Point>,
    tube_fill: Vec<(Vec<Point>, Color)>,
    upper_runs: Vec<Vec<Point>>,
    lower_runs: Vec<Vec<Point>>,
    #[cfg(test)]
    rebuilds: usize,
}

fn interval_probe_values(min: f64, max: f64) -> [f64; 3] {
    let span = max - min;
    if span.is_finite() && span != 0.0 {
        [min + span * 0.25, min + span * 0.5, min + span * 0.75]
    } else {
        [min, max, min]
    }
}

fn interval_mapper_key(mapper: &PointMapper) -> IntervalMapperKey {
    let canvas = mapper.canvas();
    let xs = mapper.x_source();
    let ys = mapper.y_source();
    let x_values = interval_probe_values(xs.min, xs.max);
    let y_values = interval_probe_values(ys.min, ys.max);
    IntervalMapperKey {
        canvas,
        x_source: (xs.min.to_bits(), xs.max.to_bits()),
        y_source: (ys.min.to_bits(), ys.max.to_bits()),
        x_valid: xs.is_valid(),
        y_valid: ys.is_valid(),
        x_probes: x_values.map(|value| mapper.map_x(value).map(f32::to_bits)),
        y_probes: y_values.map(|value| mapper.map_y(value).map(f32::to_bits)),
        data_per_pixel: mapper.data_per_pixel().map(|(dx, dy)| (dx.to_bits(), dy.to_bits())),
    }
}

/// A curve item that shows an uncertainty band and/or interval bars.
pub struct IntervalCurveItem {
    title: String,
    visible: bool,
    points: Vec<IntervalPoint>,
    style: IntervalCurveStyle,
    horizontal: bool,
    line_color: Color,
    fill_color: Color,
    line_width: f32,
    bar_width: f64,
    symbol: IntervalBar,
    dirty: DirtyFlag,
    /// Bumped by every setter whose output reaches the draw or bounds paths.
    revision: u64,
    cache: RefCell<IntervalCurveCache>,
}

impl IntervalCurveItem {
    /// Creates an interval curve from samples.
    pub fn new(title: impl Into<String>, points: Vec<IntervalPoint>) -> Self {
        let line_color = Color::rgb(31, 119, 180);
        Self {
            title: title.into(),
            visible: true,
            points,
            style: IntervalCurveStyle::Band,
            horizontal: false,
            line_color,
            fill_color: with_alpha(line_color, 96),
            line_width: 1.5,
            bar_width: 0.5,
            symbol: IntervalBar::HLine,
            dirty: DirtyFlag::new(),
            revision: 0,
            cache: RefCell::new(IntervalCurveCache::default()),
        }
    }

    /// Marks the item dirty and advances the cache revision.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// Rebuilds the finite samples and derived data-space values when the revision changed.
    fn rebuild_data(&self, cache: &mut IntervalCurveCache) {
        if cache.data_revision == Some(self.revision) {
            return;
        }
        cache.finite.clear();
        cache.finite.extend(self.points.iter().copied().filter(|point| point.is_finite()));
        cache.xs.clear();
        for point in &cache.finite {
            cache.xs.push(point.x);
        }
        cache.bar_half = category_half_width(&cache.xs, self.bar_width);
        cache.bounds_ready = false;
        cache.geometry_key = None;
        cache.data_revision = Some(self.revision);
    }

    /// Ensures the cached finite samples are current.
    fn ensure_data(&self) {
        let mut guard = self.cache.borrow_mut();
        self.rebuild_data(&mut guard);
    }

    /// Sets the sample points.
    pub fn set_points(&mut self, points: Vec<IntervalPoint>) {
        self.points = points;
        self.touch();
    }

    /// The sample points.
    pub fn points(&self) -> &[IntervalPoint] {
        &self.points
    }

    /// Sets the rendering style.
    pub fn set_style(&mut self, style: IntervalCurveStyle) {
        self.style = style;
        self.touch();
    }

    /// Builder helper for the rendering style.
    pub fn with_style(mut self, style: IntervalCurveStyle) -> Self {
        self.set_style(style);
        self
    }

    /// Sets the outline/marker colour.
    pub fn set_line_color(&mut self, color: Color) {
        self.line_color = color;
        self.touch();
    }

    /// Sets the band/bar fill colour.
    pub fn set_fill_color(&mut self, color: Color) {
        self.fill_color = color;
        self.touch();
    }

    /// Builder helper for the fill colour.
    pub fn with_fill_color(mut self, color: Color) -> Self {
        self.set_fill_color(color);
        self
    }

    /// Sets the outline width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.touch();
    }

    /// Sets the interval bar width fraction (`0.05..=1.0` of category spacing).
    pub fn set_bar_width(&mut self, fraction: f64) {
        self.bar_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.5 };
        self.touch();
    }

    /// Sets the interval bar symbol.
    pub fn set_symbol(&mut self, symbol: IntervalBar) {
        self.symbol = symbol;
        self.touch();
    }

    /// Builder helper for the interval bar symbol.
    pub fn with_symbol(mut self, symbol: IntervalBar) -> Self {
        self.set_symbol(symbol);
        self
    }

    /// Draws the band and bars horizontally: positions along y and intervals along x.
    pub fn set_horizontal(&mut self, horizontal: bool) {
        self.horizontal = horizontal;
        self.touch();
    }

    /// Whether the interval curve is drawn horizontally.
    pub fn is_horizontal(&self) -> bool {
        self.horizontal
    }

    /// Builder helper for horizontal orientation.
    pub fn with_horizontal(mut self, horizontal: bool) -> Self {
        self.set_horizontal(horizontal);
        self
    }

    /// Maps a sample position and value onto data axes for the current orientation.
    fn data_xy(&self, position: f64, value: f64) -> (f64, f64) {
        if self.horizontal {
            (value, position)
        } else {
            (position, value)
        }
    }

    fn refresh_cache(&self, mapper: &PointMapper) {
        let mut guard = self.cache.borrow_mut();
        let cache = &mut *guard;
        self.rebuild_data(cache);
        let key =
            IntervalGeometryKey { revision: self.revision, mapper: interval_mapper_key(mapper) };
        if cache.geometry_key == Some(key) {
            return;
        }
        cache.fill_polygon.clear();
        cache.tube_fill.clear();
        cache.upper_runs.clear();
        cache.lower_runs.clear();
        #[cfg(test)]
        {
            cache.rebuilds += 1;
        }
        let has_span = cache.finite.len() >= 2;
        let wants_band =
            matches!(self.style, IntervalCurveStyle::Band | IntervalCurveStyle::Both) && has_span;
        let wants_tube = self.style == IntervalCurveStyle::Tube && has_span;
        if wants_band || wants_tube {
            let mut upper: Vec<(f64, f64)> =
                cache.finite.iter().map(|point| self.data_xy(point.x, point.upper)).collect();
            for run in mapper.split_polyline(&upper) {
                if run.len() >= 2 {
                    cache.upper_runs.push(run.iter().map(|point| to_core_point(*point)).collect());
                }
            }
            upper.clear();
            upper.extend(cache.finite.iter().map(|point| self.data_xy(point.x, point.lower)));
            for run in mapper.split_polyline(&upper) {
                if run.len() >= 2 {
                    cache.lower_runs.push(run.iter().map(|point| to_core_point(*point)).collect());
                }
            }
        }
        if wants_band {
            let mut polygon: Vec<(f64, f64)> = Vec::with_capacity(cache.finite.len() * 2);
            for point in &cache.finite {
                polygon.push(self.data_xy(point.x, point.upper));
            }
            for point in cache.finite.iter().rev() {
                polygon.push(self.data_xy(point.x, point.lower));
            }
            let clipped = mapper.clip_polygon(&polygon);
            if clipped.len() >= 3 {
                cache.fill_polygon.extend(clipped.iter().map(|point| to_core_point(*point)));
            }
        }
        if wants_tube {
            let max_width = cache
                .finite
                .iter()
                .map(|point| (point.upper - point.lower).abs())
                .filter(|width| width.is_finite())
                .fold(0.0f64, f64::max);
            for pair in cache.finite.windows(2) {
                let (first, second) = (pair[0], pair[1]);
                let width0 = (first.upper - first.lower).abs();
                let width1 = (second.upper - second.lower).abs();
                let fraction = if max_width > f64::EPSILON {
                    ((width0 + width1) * 0.5 / max_width).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                // Quantise the width into four alpha bands so wider sections are more opaque.
                let band = (fraction * 3.0).round() as u8;
                let factor = 0.35 + 0.65 * (band as f32 / 3.0);
                let alpha = (self.fill_color.a as f32 * factor).round().clamp(1.0, 255.0) as u8;
                let fill = with_alpha(self.fill_color, alpha);
                let quad = [
                    self.data_xy(first.x, first.upper),
                    self.data_xy(second.x, second.upper),
                    self.data_xy(second.x, second.lower),
                    self.data_xy(first.x, first.lower),
                ];
                let clipped = mapper.clip_polygon(&quad);
                if clipped.len() >= 3 {
                    cache
                        .tube_fill
                        .push((clipped.iter().map(|point| to_core_point(*point)).collect(), fill));
                }
            }
        }
        cache.geometry_key = Some(key);
    }

    fn draw_band_cached(&self, cache: &IntervalCurveCache, ctx: &mut dyn ChartContext) {
        if cache.fill_polygon.len() >= 3 {
            ctx.draw_polygon(&cache.fill_polygon, self.fill_color);
        }
        for run in &cache.upper_runs {
            ctx.draw_path(run, self.line_width, self.line_color);
        }
        for run in &cache.lower_runs {
            ctx.draw_path(run, self.line_width, self.line_color);
        }
    }

    fn draw_tube_cached(&self, cache: &IntervalCurveCache, ctx: &mut dyn ChartContext) {
        for (polygon, color) in &cache.tube_fill {
            ctx.draw_polygon(polygon, *color);
        }
        for run in &cache.upper_runs {
            ctx.draw_path(run, self.line_width, self.line_color);
        }
        for run in &cache.lower_runs {
            ctx.draw_path(run, self.line_width, self.line_color);
        }
    }

    fn draw_bars_cached(
        &self,
        cache: &IntervalCurveCache,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let half = cache.bar_half;
        if !half.is_finite() || half <= 0.0 {
            return;
        }
        let canvas = mapper.canvas();
        for point in &cache.finite {
            let mapped = if self.horizontal {
                (mapper.map(point.lower, point.x - half), mapper.map(point.upper, point.x + half))
            } else {
                (mapper.map(point.x - half, point.lower), mapper.map(point.x + half, point.upper))
            };
            let (Some(a), Some(b)) = mapped else { continue };
            let Some(a) = clamp_to_canvas(canvas, a) else { continue };
            let Some(b) = clamp_to_canvas(canvas, b) else { continue };
            self.symbol.draw(ctx, a.0, a.1, b.0, b.1, self.fill_color);
        }
    }
}

impl PlotItem for IntervalCurveItem {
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
        let mut guard = self.cache.borrow_mut();
        let cache = &mut *guard;
        self.rebuild_data(cache);
        if !cache.bounds_ready {
            let mut bounds = BoundsAccumulator::new();
            for point in &cache.finite {
                let (lx, ly) = self.data_xy(point.x, point.lower);
                let (ux, uy) = self.data_xy(point.x, point.upper);
                bounds.add_point(lx, ly);
                bounds.add_point(ux, uy);
            }
            cache.bounds = bounds.finish();
            cache.bounds_ready = true;
        }
        cache.bounds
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
        self.ensure_data();
        let guard = self.cache.borrow();
        let finite = &guard.finite;
        if finite.is_empty() {
            return None;
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        for point in finite {
            min_x = min_x.min(point.x);
            max_x = max_x.max(point.x);
        }
        let tolerance = ((max_x - min_x).abs() * 0.05).max(1e-9);
        let query = if self.horizontal { y } else { x };
        let mut best: Option<(IntervalPoint, f64)> = None;
        for &point in finite {
            if !is_finite_point((point.x, point.lower)) {
                continue;
            }
            let distance = (point.x - query).abs();
            if best.is_none_or(|(_, current)| distance < current) {
                best = Some((point, distance));
            }
        }
        let (point, distance) = best?;
        if distance > tolerance {
            return None;
        }
        let prefix = if self.title.is_empty() { "interval" } else { self.title.as_str() };
        Some(format!(
            "{}: x={} [{}, {}]",
            prefix,
            format_number(point.x),
            format_number(point.lower),
            format_number(point.upper)
        ))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        self.refresh_cache(mapper);
        let guard = self.cache.borrow();
        let cache = &*guard;
        if cache.finite.is_empty() {
            return;
        }
        match self.style {
            IntervalCurveStyle::Band => self.draw_band_cached(cache, ctx),
            IntervalCurveStyle::Bars => self.draw_bars_cached(cache, mapper, ctx),
            IntervalCurveStyle::Both => {
                self.draw_band_cached(cache, ctx);
                self.draw_bars_cached(cache, mapper, ctx);
            }
            IntervalCurveStyle::Tube => self.draw_tube_cached(cache, ctx),
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for IntervalCurveItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntervalCurveItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("points", &self.points)
            .field("style", &self.style)
            .field("horizontal", &self.horizontal)
            .field("line_color", &self.line_color)
            .field("fill_color", &self.fill_color)
            .field("line_width", &self.line_width)
            .field("bar_width", &self.bar_width)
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

    fn commands(item: &IntervalCurveItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = IntervalCurveItem::new("empty", vec![]);
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());

        let single = IntervalCurveItem::new("single", vec![IntervalPoint::new(5.0, 4.0, 6.0)]);
        assert!(commands(&single).is_empty(), "a one-point band has no area");
        assert!(single.bounding_rect().is_some());
        let single_bars = single.with_style(IntervalCurveStyle::Bars);
        assert!(!commands(&single_bars).is_empty());

        let out = IntervalCurveItem::new(
            "out",
            vec![IntervalPoint::new(100.0, 100.0, 110.0), IntervalPoint::new(120.0, 120.0, 130.0)],
        );
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn band_and_bars_styles_produce_expected_commands() {
        let points = vec![
            IntervalPoint::new(1.0, 2.0, 5.0),
            IntervalPoint::new(5.0, 3.0, 7.0),
            IntervalPoint::new(8.0, 1.0, 4.0),
        ];
        let band = IntervalCurveItem::new("band", points.clone());
        let band_cmds = commands(&band);
        assert!(band_cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(band_cmds.iter().any(|c| c.starts_with("path:")));

        let bars = IntervalCurveItem::new("bars", points.clone())
            .with_style(IntervalCurveStyle::Bars)
            .with_symbol(IntervalBar::Bar);
        assert_eq!(commands(&bars).len(), 3);

        let both = IntervalCurveItem::new("both", points)
            .with_style(IntervalCurveStyle::Both)
            .with_fill_color(Color::rgb(1, 2, 3));
        let both_cmds = commands(&both);
        assert!(both_cmds.len() > band_cmds.len());
    }

    #[test]
    fn ordering_tooltip_and_setters() {
        let point = IntervalPoint::new(2.0, 9.0, 1.0);
        assert_eq!((point.lower, point.upper), (1.0, 9.0));
        let mut item = IntervalCurveItem::new(
            "iv",
            vec![IntervalPoint::new(2.0, 1.0, 9.0), IntervalPoint::new(8.0, 2.0, 6.0)],
        );
        item.set_line_width(2.0);
        item.set_bar_width(0.4);
        item.set_line_color(Color::rgb(10, 20, 30));
        item.set_points(vec![IntervalPoint::new(3.0, 1.0, 2.0)]);
        assert_eq!(item.points().len(), 1);
        item.set_points(vec![IntervalPoint::new(2.0, 1.0, 9.0)]);
        assert_eq!(item.tooltip(2.0, 5.0).as_deref(), Some("iv: x=2 [1, 9]"));
        assert!(item.tooltip(f64::NAN, 1.0).is_none());
    }

    #[test]
    fn cache_reuses_geometry_and_invalidates_on_setters() {
        let points = vec![
            IntervalPoint::new(1.0, 2.0, 5.0),
            IntervalPoint::new(5.0, 3.0, 7.0),
            IntervalPoint::new(8.0, 1.0, 4.0),
        ];
        let mut item = IntervalCurveItem::new("iv", points);
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        assert!(item.cache.borrow().rebuilds == 1);
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(first.commands, second.commands);
        assert!(item.cache.borrow().rebuilds == 1, "unchanged redraw reuses cached geometry");
        assert!(item.bounding_rect().is_some());
        assert!(item.tooltip(1.0, 3.5).is_some());
        assert!(item.cache.borrow().rebuilds == 1, "bounds and tooltip share the cached data");

        item.set_points(vec![IntervalPoint::new(2.0, 1.0, 3.0), IntervalPoint::new(6.0, 2.0, 8.0)]);
        let mut third = MemoryChartContext::default();
        item.draw(&map, &mut third);
        assert!(item.cache.borrow().rebuilds == 2);
        assert_ne!(first.commands, third.commands);
        let bounds = item.bounding_rect().expect("updated bounds");
        assert_eq!(bounds, (2.0, 1.0, 4.0, 7.0));

        item.set_style(IntervalCurveStyle::Bars);
        item.set_bar_width(0.5);
        let mut bars = MemoryChartContext::default();
        item.draw(&map, &mut bars);
        assert!(item.cache.borrow().rebuilds == 3);
        assert!(!bars.commands.is_empty());
        item.set_style(IntervalCurveStyle::Band);
        item.set_line_color(Color::rgb(1, 2, 3));
        let mut band = MemoryChartContext::default();
        item.draw(&map, &mut band);
        assert!(item.cache.borrow().rebuilds == 4);
        assert!(band.commands.iter().any(|command| command.starts_with("polygon:")));
    }

    #[test]
    fn tube_style_draws_graded_fill_and_reuses_cache() {
        use crate::engine::svg::SvgChartContext;

        let points = vec![
            IntervalPoint::new(1.0, 4.75, 5.25),
            IntervalPoint::new(4.0, 3.0, 4.0),
            IntervalPoint::new(8.0, 1.0, 7.0),
        ];
        let mut item = IntervalCurveItem::new("tube", points.clone())
            .with_style(IntervalCurveStyle::Tube)
            .with_fill_color(Color::rgba(20, 40, 200, 200));
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        let polygons = first.commands.iter().filter(|c| c.starts_with("polygon:")).count();
        assert_eq!(polygons, 2, "one strip per sample segment: {:?}", first.commands);
        assert_eq!(first.commands.iter().filter(|c| c.starts_with("path:")).count(), 2);
        assert_eq!(item.cache.borrow().rebuilds, 1);
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(first.commands, second.commands);
        assert_eq!(item.cache.borrow().rebuilds, 1, "unchanged tube redraw reuses geometry");

        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&map, &mut svg);
        let text = svg.to_svg_string();
        let mut opacities: Vec<&str> = text
            .split("fill-opacity=\"")
            .skip(1)
            .filter_map(|part| part.split('"').next())
            .collect();
        opacities.sort_unstable();
        opacities.dedup();
        assert!(opacities.len() >= 2, "width bands change fill opacity: {text}");

        let band =
            commands(&IntervalCurveItem::new("band", points).with_style(IntervalCurveStyle::Band));
        assert_ne!(first.commands, band);

        item.set_fill_color(Color::rgba(40, 20, 200, 200));
        let mut updated = MemoryChartContext::default();
        item.draw(&map, &mut updated);
        assert_eq!(item.cache.borrow().rebuilds, 2, "fill setter invalidates tube cache");
    }

    #[test]
    fn horizontal_swaps_axes_for_band_bars_bounds_and_tooltip() {
        let points = vec![IntervalPoint::new(2.0, 1.0, 4.0), IntervalPoint::new(6.0, 2.0, 5.0)];
        let mut item = IntervalCurveItem::new("iv", points.clone());
        let vertical_band = commands(&item);
        let vertical_bounds = item.bounding_rect().expect("vertical bounds");
        assert_eq!(item.tooltip(2.0, 3.0).as_deref(), Some("iv: x=2 [1, 4]"));

        item.set_horizontal(true);
        assert!(item.is_horizontal());
        let horizontal_band = commands(&item);
        assert_ne!(vertical_band, horizontal_band);
        let horizontal_bounds = item.bounding_rect().expect("horizontal bounds");
        assert_eq!(vertical_bounds, (2.0, 1.0, 4.0, 4.0));
        assert_eq!(horizontal_bounds, (1.0, 2.0, 4.0, 4.0));
        // Horizontal queries carry the category on y.
        assert_eq!(item.tooltip(3.0, 2.0).as_deref(), Some("iv: x=2 [1, 4]"));
        assert!(item.tooltip(2.0, 3.0).is_none());

        let bars = IntervalCurveItem::new("iv", points.clone())
            .with_style(IntervalCurveStyle::Bars)
            .with_symbol(IntervalBar::Bar);
        let vertical_bars = commands(&bars);
        let horizontal_bars = IntervalCurveItem::new("iv", points)
            .with_style(IntervalCurveStyle::Bars)
            .with_symbol(IntervalBar::Bar)
            .with_horizontal(true);
        assert!(horizontal_bars.is_horizontal());
        assert_ne!(vertical_bars, commands(&horizontal_bars));
    }
}
