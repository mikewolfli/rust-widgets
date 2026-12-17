// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Trading curve item: OHLC bars and candlesticks in the engine layer, with no
//! dependency on the finance suite.

use std::cell::RefCell;

use rust_widgets::core::Color;

use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{category_half_width, clamp_to_canvas, format_number, pixel_rect, DirtyFlag};

/// One OHLC price sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OhlcSample {
    /// Time / horizontal position of the bar.
    pub time: f64,
    /// Opening price.
    pub open: f64,
    /// Highest price.
    pub high: f64,
    /// Lowest price.
    pub low: f64,
    /// Closing price.
    pub close: f64,
}

impl OhlcSample {
    /// Creates an OHLC sample.
    pub fn new(time: f64, open: f64, high: f64, low: f64, close: f64) -> Self {
        Self { time, open, high, low, close }
    }

    /// Whether every field is finite.
    pub fn is_finite(&self) -> bool {
        self.time.is_finite()
            && self.open.is_finite()
            && self.high.is_finite()
            && self.low.is_finite()
            && self.close.is_finite()
    }

    /// Whether the close is at or above the open.
    pub fn is_bullish(&self) -> bool {
        self.close >= self.open
    }

    /// The low/high extent, ordered.
    pub fn range(&self) -> (f64, f64) {
        if self.low <= self.high {
            (self.low, self.high)
        } else {
            (self.high, self.low)
        }
    }
}

/// Rendering style of a [`TradingItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TradingStyle {
    /// Vertical high-low bar with left open and right close ticks.
    Ohlc,
    /// Filled body between open and close with a high-low wick.
    #[default]
    Candlestick,
}

/// Cached finite samples, times and bar half width for the current revision.
#[derive(Default)]
struct TradingCache {
    revision: Option<u64>,
    finite: Vec<OhlcSample>,
    times: Vec<f64>,
    bar_half: f64,
    #[cfg(test)]
    rebuilds: usize,
}

/// A trading item drawing OHLC bars or candlesticks at each sample time.
pub struct TradingItem {
    title: String,
    visible: bool,
    samples: Vec<OhlcSample>,
    style: TradingStyle,
    up_color: Color,
    down_color: Color,
    bar_width: f64,
    line_width: f32,
    dirty: DirtyFlag,
    /// Bumped by every setter whose output reaches the draw or bounds paths.
    revision: u64,
    cache: RefCell<TradingCache>,
}

impl TradingItem {
    /// Creates a trading item from OHLC samples.
    pub fn new(title: impl Into<String>, samples: Vec<OhlcSample>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            samples,
            style: TradingStyle::Candlestick,
            up_color: Color::rgb(38, 166, 91),
            down_color: Color::rgb(214, 39, 40),
            bar_width: 0.6,
            line_width: 1.0,
            dirty: DirtyFlag::new(),
            revision: 0,
            cache: RefCell::new(TradingCache::default()),
        }
    }

    /// Marks the item dirty and advances the cache revision.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// Ensures the cached finite samples, times and bar half width are current.
    fn ensure_cache(&self) {
        let mut guard = self.cache.borrow_mut();
        let cache = &mut *guard;
        if cache.revision == Some(self.revision) {
            return;
        }
        cache.finite.clear();
        cache.finite.extend(self.samples.iter().copied().filter(OhlcSample::is_finite));
        cache.times.clear();
        for sample in &cache.finite {
            cache.times.push(sample.time);
        }
        cache.bar_half = category_half_width(&cache.times, self.bar_width);
        cache.revision = Some(self.revision);
        #[cfg(test)]
        {
            cache.rebuilds += 1;
        }
    }

    /// Replaces the samples.
    pub fn set_samples(&mut self, samples: Vec<OhlcSample>) {
        self.samples = samples;
        self.touch();
    }

    /// The samples.
    pub fn samples(&self) -> &[OhlcSample] {
        &self.samples
    }

    /// Sets the rendering style.
    pub fn set_style(&mut self, style: TradingStyle) {
        self.style = style;
        self.touch();
    }

    /// Builder helper for the rendering style.
    pub fn with_style(mut self, style: TradingStyle) -> Self {
        self.set_style(style);
        self
    }

    /// Sets the colour for bullish (close >= open) bars.
    pub fn set_up_color(&mut self, color: Color) {
        self.up_color = color;
        self.touch();
    }

    /// Sets the colour for bearish (close < open) bars.
    pub fn set_down_color(&mut self, color: Color) {
        self.down_color = color;
        self.touch();
    }

    /// Sets the bar width fraction (`0.05..=1.0` of sample spacing).
    pub fn set_bar_width(&mut self, fraction: f64) {
        self.bar_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.6 };
        self.touch();
    }

    /// Sets the stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.touch();
    }

    fn draw_candlestick(
        &self,
        sample: OhlcSample,
        half: f64,
        color: Color,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let (low, high) = sample.range();
        if let Some((p0, p1)) = mapper.clip_segment((sample.time, low), (sample.time, high)) {
            ctx.draw_line(to_core_point(p0), to_core_point(p1), self.line_width, color);
        }
        let canvas = mapper.canvas();
        let Some(a) = mapper.map(sample.time - half, sample.open) else { return };
        let Some(b) = mapper.map(sample.time + half, sample.close) else { return };
        let Some(a) = clamp_to_canvas(canvas, a) else { return };
        let Some(b) = clamp_to_canvas(canvas, b) else { return };
        if (b.0 - a.0).abs() <= 0.0 {
            return;
        }
        if (b.1 - a.1).abs() < 1.0 {
            let mid_y = (a.1 + b.1) * 0.5;
            let left = a.0.min(b.0);
            let right = a.0.max(b.0);
            ctx.draw_line(
                to_core_point((left, mid_y)),
                to_core_point((right, mid_y)),
                self.line_width.max(1.0),
                color,
            );
        } else if let Some(rect) = pixel_rect(canvas, a.0, a.1, b.0, b.1) {
            ctx.draw_rect(rect, color);
        }
    }

    fn draw_ohlc(
        &self,
        sample: OhlcSample,
        half: f64,
        color: Color,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let (low, high) = sample.range();
        if let Some((p0, p1)) = mapper.clip_segment((sample.time, low), (sample.time, high)) {
            ctx.draw_line(to_core_point(p0), to_core_point(p1), self.line_width, color);
        }
        if let Some((p0, p1)) =
            mapper.clip_segment((sample.time - half, sample.open), (sample.time, sample.open))
        {
            ctx.draw_line(to_core_point(p0), to_core_point(p1), self.line_width, color);
        }
        if let Some((p0, p1)) =
            mapper.clip_segment((sample.time, sample.close), (sample.time + half, sample.close))
        {
            ctx.draw_line(to_core_point(p0), to_core_point(p1), self.line_width, color);
        }
    }
}

impl PlotItem for TradingItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        let name = if self.title.is_empty() { "trading".to_string() } else { self.title.clone() };
        let points = self.samples.iter().map(|sample| (sample.time, sample.close)).collect();
        vec![(name, points)]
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
        if cache.finite.is_empty() {
            return None;
        }
        let half = cache.bar_half;
        let first = cache.finite.first()?;
        let mut min_x = first.time - half;
        let mut max_x = first.time + half;
        let mut min_y = first.range().0;
        let mut max_y = first.range().1;
        for sample in &cache.finite {
            min_x = min_x.min(sample.time - half);
            max_x = max_x.max(sample.time + half);
            let (low, high) = sample.range();
            min_y = min_y.min(low);
            max_y = max_y.max(high);
        }
        Some((min_x, min_y, max_x - min_x, max_y - min_y))
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn legend_color(&self) -> Option<Color> {
        Some(self.up_color)
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.ensure_cache();
        let guard = self.cache.borrow();
        let finite = &guard.finite;
        if finite.is_empty() {
            return None;
        }
        let mut min_t = f64::INFINITY;
        let mut max_t = f64::NEG_INFINITY;
        for sample in finite {
            min_t = min_t.min(sample.time);
            max_t = max_t.max(sample.time);
        }
        let tolerance = ((max_t - min_t).abs() * 0.1).max(0.5);
        let mut best: Option<(OhlcSample, f64)> = None;
        for &sample in finite {
            let distance = (sample.time - x).abs();
            if best.is_none_or(|(_, current)| distance < current) {
                best = Some((sample, distance));
            }
        }
        let (sample, distance) = best?;
        if distance > tolerance {
            return None;
        }
        let prefix = if self.title.is_empty() { "ohlc" } else { self.title.as_str() };
        let (low, high) = sample.range();
        Some(format!(
            "{}: t={} O={} H={} L={} C={}",
            prefix,
            format_number(sample.time),
            format_number(sample.open),
            format_number(high),
            format_number(low),
            format_number(sample.close)
        ))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        self.ensure_cache();
        let guard = self.cache.borrow();
        let cache = &*guard;
        if cache.finite.is_empty() {
            return;
        }
        let half = cache.bar_half;
        if !half.is_finite() || half <= 0.0 {
            return;
        }
        for &sample in &cache.finite {
            let color = if sample.is_bullish() { self.up_color } else { self.down_color };
            match self.style {
                TradingStyle::Ohlc => self.draw_ohlc(sample, half, color, mapper, ctx),
                TradingStyle::Candlestick => {
                    self.draw_candlestick(sample, half, color, mapper, ctx)
                }
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for TradingItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TradingItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("samples", &self.samples)
            .field("style", &self.style)
            .field("up_color", &self.up_color)
            .field("down_color", &self.down_color)
            .field("bar_width", &self.bar_width)
            .field("line_width", &self.line_width)
            .field("dirty", &self.dirty)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &TradingItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = TradingItem::new("empty", Vec::new());
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(1.0, 1.0).is_none());

        let single = TradingItem::new("single", vec![OhlcSample::new(5.0, 5.0, 6.0, 4.0, 5.5)]);
        assert!(!commands(&single).is_empty());
        assert!(single.bounding_rect().is_some());

        let out = TradingItem::new("out", vec![OhlcSample::new(100.0, 100.0, 110.0, 90.0, 105.0)]);
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn candlestick_and_ohlc_styles_draw() {
        let samples = vec![
            OhlcSample::new(2.0, 3.0, 7.0, 2.0, 6.0),
            OhlcSample::new(5.0, 6.0, 8.0, 4.0, 4.5),
            OhlcSample::new(8.0, 4.5, 5.5, 1.0, 5.0),
        ];
        let mut candle = TradingItem::new("prices", samples.clone());
        let candle_cmds = commands(&candle);
        assert!(candle_cmds.iter().filter(|c| c.starts_with("rect:")).count() >= 2);
        assert!(candle_cmds.iter().filter(|c| c.starts_with("line:")).count() >= 3);

        candle.set_style(TradingStyle::Ohlc);
        let ohlc_cmds = commands(&candle);
        assert_eq!(ohlc_cmds.iter().filter(|c| c.starts_with("line:")).count(), 9);
        assert!(!ohlc_cmds.iter().any(|c| c.starts_with("rect:")));

        let doji = TradingItem::new("doji", vec![OhlcSample::new(5.0, 4.0, 6.0, 3.0, 4.0)]);
        assert!(!commands(&doji).is_empty(), "flat body falls back to a line");
    }

    #[test]
    fn colours_and_tooltip() {
        let mut item = TradingItem::new(
            "trades",
            vec![
                OhlcSample::new(2.0, 2.0, 4.0, 1.0, 3.0),
                OhlcSample::new(6.0, 5.0, 6.0, 1.0, 2.0),
            ],
        );
        item.set_up_color(Color::rgb(0, 128, 0));
        item.set_down_color(Color::rgb(255, 0, 0));
        item.set_bar_width(0.5);
        item.set_line_width(1.5);
        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let text = svg.to_svg_string();
        assert!(text.contains("#008000"), "{text}");
        assert!(text.contains("#FF0000"), "{text}");
        let tip = item.tooltip(2.0, 0.0).expect("near first sample");
        assert!(tip.starts_with("trades: t=2 O=2 H=4 L=1 C=3"), "{tip}");
        assert!(OhlcSample::new(1.0, 1.0, 3.0, 0.0, 2.0).is_bullish());
        assert_eq!(OhlcSample::new(1.0, 1.0, 0.0, 3.0, 2.0).range(), (0.0, 3.0));
        item.set_samples(Vec::new());
        assert!(item.bounding_rect().is_none());
    }

    #[test]
    fn cache_reuses_samples_and_invalidates_on_setters() {
        let mut item = TradingItem::new(
            "prices",
            vec![
                OhlcSample::new(2.0, 3.0, 7.0, 2.0, 6.0),
                OhlcSample::new(5.0, 6.0, 8.0, 4.0, 4.5),
                OhlcSample::new(8.0, 4.5, 5.5, 1.0, 5.0),
            ],
        );
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        assert_eq!(item.cache.borrow().rebuilds, 1);
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(first.commands, second.commands);
        assert_eq!(item.cache.borrow().rebuilds, 1, "unchanged redraw reuses cached samples");
        assert!(item.bounding_rect().is_some());
        assert!(item.tooltip(2.0, 0.0).is_some());
        assert_eq!(item.cache.borrow().rebuilds, 1);

        item.set_bar_width(0.5);
        let _ = item.bounding_rect();
        assert_eq!(item.cache.borrow().rebuilds, 2);
        item.set_samples(vec![OhlcSample::new(1.0, 1.0, 3.0, 0.5, 2.0)]);
        let bounds = item.bounding_rect().expect("updated bounds");
        assert_eq!(item.cache.borrow().rebuilds, 3);
        assert!(bounds.1 == 0.5);
        let mut third = MemoryChartContext::default();
        item.draw(&map, &mut third);
        assert_ne!(third.commands, first.commands);
    }
}
