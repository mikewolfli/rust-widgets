// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Vector field item: draws [`VectorSample`] arrows using the unified
//! [`VectorSymbol`] glyph family, with optional magnitude colour mapping.

use std::cell::RefCell;

use rust_widgets::core::Color;

use crate::base::ColorMap;
pub use crate::base::VectorSample;
use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

pub use super::symbols::VectorSymbol;
use super::util::{bounds_from_points, format_number, nearest_point, BoundsAccumulator, DirtyFlag};

/// Cached finite samples and magnitude bounds for the current revision.
#[derive(Default)]
struct VectorFieldCache {
    revision: Option<u64>,
    finite: Vec<VectorSample>,
    magnitude_bounds: Option<(f64, f64)>,
    #[cfg(test)]
    rebuilds: usize,
}

/// A vector field item drawing one glyph per finite vector sample.
pub struct VectorFieldItem {
    title: String,
    visible: bool,
    samples: Vec<VectorSample>,
    symbol: VectorSymbol,
    scale: f64,
    color: Color,
    color_map: Option<Box<dyn ColorMap>>,
    magnitude_range: Option<(f64, f64)>,
    line_width: f32,
    dirty: DirtyFlag,
    /// Bumped by every setter whose output reaches the draw or bounds paths.
    revision: u64,
    cache: RefCell<VectorFieldCache>,
}

impl VectorFieldItem {
    /// Creates a vector field from samples.
    pub fn new(title: impl Into<String>, samples: Vec<VectorSample>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            samples,
            symbol: VectorSymbol::Arrow,
            scale: 1.0,
            color: Color::rgb(31, 119, 180),
            color_map: None,
            magnitude_range: None,
            line_width: 1.5,
            dirty: DirtyFlag::new(),
            revision: 0,
            cache: RefCell::new(VectorFieldCache::default()),
        }
    }

    /// Marks the item dirty and advances the cache revision.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// Ensures the cached finite samples and magnitude bounds are current.
    fn ensure_cache(&self) {
        let mut guard = self.cache.borrow_mut();
        let cache = &mut *guard;
        if cache.revision == Some(self.revision) {
            return;
        }
        cache.finite.clear();
        cache.finite.extend(self.samples.iter().copied().filter(|s| {
            s.x.is_finite()
                && s.y.is_finite()
                && s.vector_x.is_finite()
                && s.vector_y.is_finite()
                && (s.vector_x * self.scale).is_finite()
                && (s.vector_y * self.scale).is_finite()
        }));
        cache.magnitude_bounds = self.magnitude_bounds(&cache.finite);
        cache.revision = Some(self.revision);
        #[cfg(test)]
        {
            cache.rebuilds += 1;
        }
    }

    /// Replaces the samples.
    pub fn set_samples(&mut self, samples: Vec<VectorSample>) {
        self.samples = samples;
        self.touch();
    }

    /// The vector samples.
    pub fn samples(&self) -> &[VectorSample] {
        &self.samples
    }

    /// Sets the glyph used for each vector.
    pub fn set_symbol(&mut self, symbol: VectorSymbol) {
        self.symbol = symbol;
        self.touch();
    }

    /// Builder helper for the vector glyph.
    pub fn with_symbol(mut self, symbol: VectorSymbol) -> Self {
        self.set_symbol(symbol);
        self
    }

    /// Sets the data-space scale applied to vector components.
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = if scale.is_finite() { scale } else { 1.0 };
        self.touch();
    }

    /// The vector scale.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// Sets the uniform glyph colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.touch();
    }

    /// Builder helper for the uniform glyph colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Enables magnitude colouring through `color_map`.
    pub fn set_color_map(&mut self, color_map: Option<Box<dyn ColorMap>>) {
        self.color_map = color_map;
        self.touch();
    }

    /// Overrides the magnitude range used for colour normalisation.
    pub fn set_magnitude_range(&mut self, range: Option<(f64, f64)>) {
        self.magnitude_range = range.and_then(|(lo, hi)| {
            if lo.is_finite() && hi.is_finite() {
                Some(if lo <= hi { (lo, hi) } else { (hi, lo) })
            } else {
                None
            }
        });
        self.touch();
    }

    /// Sets the glyph stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.touch();
    }

    fn magnitude_bounds(&self, samples: &[VectorSample]) -> Option<(f64, f64)> {
        if let Some(range) = self.magnitude_range {
            return Some(range);
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut any = false;
        for sample in samples {
            let magnitude = sample.length();
            if magnitude.is_finite() {
                any = true;
                lo = lo.min(magnitude);
                hi = hi.max(magnitude);
            }
        }
        any.then_some((lo, hi))
    }

    fn normalized(value: f64, bounds: Option<(f64, f64)>) -> f64 {
        if !value.is_finite() {
            return 0.0;
        }
        let Some((lo, hi)) = bounds else {
            return 0.5;
        };
        let span = hi - lo;
        if span.is_finite() && span > 0.0 {
            ((value - lo) / span).clamp(0.0, 1.0)
        } else {
            0.5
        }
    }
}

impl PlotItem for VectorFieldItem {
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
        if cache.finite.is_empty() {
            return None;
        }
        let mut bounds = BoundsAccumulator::new();
        for sample in &cache.finite {
            bounds.add_point(sample.x, sample.y);
            bounds.add_point(
                sample.x + sample.vector_x * self.scale,
                sample.y + sample.vector_y * self.scale,
            );
        }
        bounds.finish()
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn legend_color(&self) -> Option<Color> {
        Some(self.color)
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        self.ensure_cache();
        let guard = self.cache.borrow();
        let finite = &guard.finite;
        if finite.is_empty() {
            return None;
        }
        let points: Vec<(f64, f64)> = finite.iter().map(|s| (s.x, s.y)).collect();
        let (index, distance) = nearest_point(&points, x, y)?;
        let bounds = bounds_from_points(&points)?;
        let span = bounds.2.abs().max(bounds.3.abs()).max(1.0);
        if distance > span * 0.05 {
            return None;
        }
        let sample = finite[index];
        let prefix = if self.title.is_empty() { "vector" } else { self.title.as_str() };
        Some(format!(
            "{}: ({}, {}) v=({}, {}) |v|={}",
            prefix,
            format_number(sample.x),
            format_number(sample.y),
            format_number(sample.vector_x),
            format_number(sample.vector_y),
            format_number(sample.length())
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
        let bounds = cache.magnitude_bounds;
        for sample in &cache.finite {
            let start = (sample.x, sample.y);
            let end =
                (sample.x + sample.vector_x * self.scale, sample.y + sample.vector_y * self.scale);
            let Some((p0, p1)) = mapper.clip_segment(start, end) else {
                continue;
            };
            let color = match &self.color_map {
                Some(map) => {
                    let magnitude = sample.length();
                    map.color(Self::normalized(magnitude, bounds))
                }
                None => self.color,
            };
            self.symbol.draw(ctx, p0, p1, self.line_width, color);
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for VectorFieldItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VectorFieldItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("samples", &self.samples)
            .field("symbol", &self.symbol)
            .field("scale", &self.scale)
            .field("color", &self.color)
            .field("has_color_map", &self.color_map.is_some())
            .field("magnitude_range", &self.magnitude_range)
            .field("line_width", &self.line_width)
            .field("dirty", &self.dirty)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{Interval, RgbColorMap};
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &VectorFieldItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = VectorFieldItem::new("empty", Vec::new());
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());

        let single = VectorFieldItem::new("single", vec![VectorSample::new(5.0, 5.0, 1.0, 1.0)]);
        assert!(!commands(&single).is_empty());
        assert!(single.bounding_rect().is_some());

        let zero = VectorFieldItem::new("zero", vec![VectorSample::new(5.0, 5.0, 0.0, 0.0)]);
        assert_eq!(commands(&zero).len(), 1, "zero vector draws a dot");

        let out = VectorFieldItem::new("out", vec![VectorSample::new(100.0, 100.0, 1.0, 1.0)]);
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn symbols_and_scale_and_bounds() {
        let samples =
            vec![VectorSample::new(2.0, 2.0, 2.0, 1.0), VectorSample::new(6.0, 4.0, -1.0, 2.0)];
        for symbol in [VectorSymbol::Arrow, VectorSymbol::Feather, VectorSymbol::Rectangle] {
            let item = VectorFieldItem::new("field", samples.clone()).with_symbol(symbol);
            assert!(!commands(&item).is_empty(), "{symbol:?} should draw");
        }
        let mut item = VectorFieldItem::new("field", samples).with_color(Color::rgb(1, 2, 3));
        item.set_scale(2.0);
        assert_eq!(item.scale(), 2.0);
        item.set_line_width(2.0);
        let (_, _, w, h) = item.bounding_rect().expect("bounds");
        assert!(w > 0.0 && h > 0.0);
        assert_eq!(item.legend_label(), Some("field"));
    }

    #[test]
    fn magnitude_colouring_and_tooltip() {
        let mut item = VectorFieldItem::new(
            "field",
            vec![VectorSample::new(2.0, 2.0, 1.0, 0.0), VectorSample::new(6.0, 4.0, 3.0, 4.0)],
        );
        item.set_color_map(Some(Box::new(RgbColorMap::new(
            Color::rgb(0, 0, 0),
            Color::rgb(255, 255, 255),
        ))));
        item.set_magnitude_range(Some((1.0, 5.0)));
        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let text = svg.to_svg_string();
        assert!(text.contains("#000000"), "{text}");
        assert!(text.contains("#FFFFFF"), "{text}");
        let tip = item.tooltip(2.0, 2.0).expect("near sample");
        assert!(tip.starts_with("field: (2, 2) v=(1, 0)"), "{tip}");
        item.set_samples(Vec::new());
        item.set_visible(false);
        assert!(commands(&item).is_empty());
        assert!(item.tooltip(0.0, 0.0).is_none());
    }

    #[test]
    fn cache_reuses_finite_samples_and_bounds() {
        let mut item = VectorFieldItem::new(
            "field",
            vec![VectorSample::new(2.0, 2.0, 1.0, 0.0), VectorSample::new(6.0, 4.0, 3.0, 4.0)],
        );
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        assert_eq!(item.cache.borrow().rebuilds, 1);
        assert_eq!(item.cache.borrow().finite.len(), 2);
        assert_eq!(item.cache.borrow().magnitude_bounds, Some((1.0, 5.0)));
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(first.commands, second.commands);
        assert_eq!(item.cache.borrow().rebuilds, 1, "unchanged redraw reuses cached samples");
        assert!(item.bounding_rect().is_some());
        assert!(item.tooltip(2.0, 2.0).is_some());
        assert_eq!(item.cache.borrow().rebuilds, 1);

        item.set_scale(2.0);
        let mut third = MemoryChartContext::default();
        item.draw(&map, &mut third);
        assert_eq!(item.cache.borrow().rebuilds, 2);
        assert_ne!(third.commands, first.commands);
        item.set_magnitude_range(Some((0.0, 10.0)));
        item.draw(&map, &mut MemoryChartContext::default());
        assert_eq!(item.cache.borrow().rebuilds, 3);
        assert_eq!(item.cache.borrow().magnitude_bounds, Some((0.0, 10.0)));
        item.set_samples(vec![VectorSample::new(1.0, 1.0, 2.0, 0.0)]);
        let _ = item.bounding_rect();
        assert_eq!(item.cache.borrow().rebuilds, 4);
    }
}
