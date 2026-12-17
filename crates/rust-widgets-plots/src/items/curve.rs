// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Curve item supporting five drawing styles, baseline fill and curve fitters.

use std::cell::RefCell;

use rust_widgets::core::{Color, Point, Rect};

use crate::base::{CurveFitter, CurveSmoothingFitter, DownsamplePolicy};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

pub use super::symbols::MarkerSymbol;
use super::util::{
    finite_points, is_finite_point, map_inside, point_tooltip, with_alpha, BoundsAccumulator,
    DirtyFlag,
};

/// Drawing style of a [`CurveItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CurveStyle {
    /// Connected polyline.
    #[default]
    Lines,
    /// Horizontal-then-vertical staircase line (post-step).
    Steps,
    /// Vertical-then-horizontal staircase line (pre-step).
    StepsPre,
    /// Vertical sticks from the baseline to each sample.
    Sticks,
    /// Horizontal sticks from an x baseline to each sample.
    HorizontalSticks,
    /// Connected polyline closed back to the first sample with a filled ring.
    ClosedLoop,
    /// Small dots at each sample.
    Dots,
    /// Markers from [`MarkerSymbol`] at each sample.
    Symbols,
}

/// Bit-level identity of the mapper inputs that determine pixel geometry.
///
/// `PointMapper` does not expose its scale transforms, so the key records the canvas, the
/// source intervals and a few mapped probes that distinguish linear, logarithmic and power
/// transforms even when the source intervals and canvas are identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MapperKey {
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
struct GeometryKey {
    revision: u64,
    mapper: MapperKey,
}

/// Fitted segments and derived pixel-space geometry reused across frames.
///
/// `segments_revision` keys the data-space fitted segments, so an unchanged revision skips
/// the raw-segment split, the curve fitter and the downsampler. `geometry_key` additionally
/// records the mapper, so the clipped fills, closed-loop rings and split line runs are only
/// rebuilt when the item or the mapper changed.
#[derive(Debug, Default)]
struct CurveCache {
    segments_revision: Option<u64>,
    segments: Vec<Vec<(f64, f64)>>,
    geometry_key: Option<GeometryKey>,
    fills: Vec<Vec<Point>>,
    rings: Vec<Vec<Point>>,
    line_runs: Vec<Vec<Vec<Point>>>,
    polygon_scratch: Vec<(f64, f64)>,
    bounds_revision: Option<u64>,
    bounds: Option<(f64, f64, f64, f64)>,
}

/// A 2D curve item with selectable rendering style, optional baseline fill and an
/// optional [`CurveFitter`] applied before drawing.
pub struct CurveItem {
    title: String,
    visible: bool,
    points: Vec<(f64, f64)>,
    style: CurveStyle,
    color: Color,
    line_width: f32,
    baseline: Option<f64>,
    x_baseline: Option<f64>,
    baseline_color: Option<Color>,
    symbol: MarkerSymbol,
    symbol_size: f32,
    show_symbols: bool,
    fitter: Option<Box<dyn CurveFitter>>,
    downsample: Option<DownsamplePolicy>,
    dirty: DirtyFlag,
    /// Bumped by every setter whose output reaches the draw path, keying [`CurveCache`].
    revision: u64,
    cache: RefCell<CurveCache>,
}

fn probe_values(min: f64, max: f64) -> [f64; 3] {
    let span = max - min;
    if span.is_finite() && span != 0.0 {
        [min + span * 0.25, min + span * 0.5, min + span * 0.75]
    } else {
        [min, max, min]
    }
}

fn mapper_key(mapper: &PointMapper) -> MapperKey {
    let canvas = mapper.canvas();
    let xs = mapper.x_source();
    let ys = mapper.y_source();
    let x_values = probe_values(xs.min, xs.max);
    let y_values = probe_values(ys.min, ys.max);
    MapperKey {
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

impl CurveItem {
    /// Creates a line curve item from `(x, y)` samples.
    pub fn new(title: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            points,
            style: CurveStyle::Lines,
            color: Color::rgb(31, 119, 180),
            line_width: 1.5,
            baseline: None,
            x_baseline: None,
            baseline_color: None,
            symbol: MarkerSymbol::Circle,
            symbol_size: 5.0,
            show_symbols: false,
            fitter: None,
            downsample: Some(DownsamplePolicy::default()),
            dirty: DirtyFlag::new(),
            revision: 0,
            cache: RefCell::new(CurveCache::default()),
        }
    }

    /// Marks the item dirty and advances the draw-cache revision.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty.mark();
    }

    /// Builder helper that sets the curve style.
    pub fn with_style(mut self, style: CurveStyle) -> Self {
        self.set_style(style);
        self
    }

    /// Builder helper that sets the stroke color.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Builder helper that sets the symbol used by [`CurveStyle::Symbols`].
    pub fn with_symbol(mut self, symbol: MarkerSymbol) -> Self {
        self.set_symbol(symbol);
        self
    }

    /// Builder helper that sets the symbol diameter.
    pub fn with_symbol_size(mut self, size: f32) -> Self {
        self.set_symbol_size(size);
        self
    }

    /// Builder helper that overlays symbols on line-like styles.
    pub fn with_show_symbols(mut self, show: bool) -> Self {
        self.set_show_symbols(show);
        self
    }

    /// Builder helper that enables baseline fill.
    pub fn with_baseline(mut self, baseline: f64) -> Self {
        self.set_baseline(Some(baseline));
        self
    }

    /// Builder helper that sets the horizontal stick x baseline.
    pub fn with_x_baseline(mut self, baseline: f64) -> Self {
        self.set_x_baseline(Some(baseline));
        self
    }

    /// Builder helper that attaches a curve fitter.
    pub fn with_fitter(mut self, fitter: Box<dyn CurveFitter>) -> Self {
        self.set_fitter(Some(fitter));
        self
    }

    /// Builder helper that enables the smoothing fitter with `tolerance`.
    pub fn with_smoothing(mut self, tolerance: f64) -> Self {
        self.set_smoothing(tolerance);
        self
    }

    /// Explicit smoothing switch: attaches a [`CurveSmoothingFitter`].
    ///
    /// This is the dedicated switch for shape smoothing; [`Self::set_fitter`] remains
    /// the generic entry point for any [`CurveFitter`].
    pub fn set_smoothing(&mut self, tolerance: f64) {
        self.set_fitter(Some(Box::new(CurveSmoothingFitter::new(tolerance))));
    }

    /// Removes any attached fitter (including an enabled smoothing fitter).
    pub fn clear_fitter(&mut self) {
        self.set_fitter(None);
    }

    /// Replaces the sample points.
    pub fn set_points(&mut self, points: Vec<(f64, f64)>) {
        self.points = points;
        self.touch();
    }

    /// The sample points.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Sets the drawing style.
    pub fn set_style(&mut self, style: CurveStyle) {
        self.style = style;
        self.touch();
    }

    /// The current drawing style.
    pub fn style(&self) -> CurveStyle {
        self.style
    }

    /// Sets the stroke/marker color.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.touch();
    }

    /// The stroke/marker color.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the line/stick stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.touch();
    }

    /// The line width in pixels.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Enables or disables baseline fill. `None` disables fill.
    pub fn set_baseline(&mut self, baseline: Option<f64>) {
        self.baseline = baseline.filter(|value| value.is_finite());
        self.touch();
    }

    /// The configured baseline.
    pub fn baseline(&self) -> Option<f64> {
        self.baseline
    }

    /// Sets the horizontal-stick x reference value; `None` uses `0.0`.
    pub fn set_x_baseline(&mut self, baseline: Option<f64>) {
        self.x_baseline = baseline.filter(|value| value.is_finite());
        self.touch();
    }

    /// The configured horizontal-stick x reference.
    pub fn x_baseline(&self) -> Option<f64> {
        self.x_baseline
    }

    /// Sets the baseline fill color. `None` derives a translucent tint of the line color.
    pub fn set_baseline_color(&mut self, color: Option<Color>) {
        self.baseline_color = color;
        self.touch();
    }

    /// Sets the marker used by [`CurveStyle::Symbols`].
    pub fn set_symbol(&mut self, symbol: MarkerSymbol) {
        self.symbol = symbol;
        self.touch();
    }

    /// The marker used by [`CurveStyle::Symbols`].
    pub fn symbol(&self) -> MarkerSymbol {
        self.symbol
    }

    /// Sets the marker diameter used by [`CurveStyle::Symbols`].
    pub fn set_symbol_size(&mut self, size: f32) {
        self.symbol_size = if size.is_finite() { size.max(1.0) } else { 5.0 };
        self.touch();
    }

    /// Enables or disables symbol markers drawn on top of line-like styles.
    ///
    /// Defaults to `false`; [`CurveStyle::Dots`] and [`CurveStyle::Symbols`] always draw
    /// their markers regardless of this switch.
    pub fn set_show_symbols(&mut self, show: bool) {
        self.show_symbols = show;
        self.touch();
    }

    /// Whether symbols are overlaid on line-like styles.
    pub fn show_symbols(&self) -> bool {
        self.show_symbols
    }

    /// Attaches or removes a curve fitter.
    pub fn set_fitter(&mut self, fitter: Option<Box<dyn CurveFitter>>) {
        self.fitter = fitter;
        self.touch();
    }

    /// Whether a fitter is attached.
    pub fn has_fitter(&self) -> bool {
        self.fitter.is_some()
    }

    /// Sets or disables the downsampling policy.
    ///
    /// The default is [`DownsamplePolicy::default`] (LTTB above 4,000 samples).
    pub fn set_downsample(&mut self, policy: Option<DownsamplePolicy>) {
        self.downsample = policy;
        self.touch();
    }

    /// Builder helper setting the downsampling policy.
    pub fn with_downsample(mut self, policy: Option<DownsamplePolicy>) -> Self {
        self.set_downsample(policy);
        self
    }

    /// The active downsampling policy, when enabled.
    pub fn downsample(&self) -> Option<DownsamplePolicy> {
        self.downsample
    }

    /// Splits the raw samples at every non-finite coordinate, preserving NaN gaps
    /// as run boundaries instead of joining across them.
    fn raw_segments(&self) -> Vec<Vec<(f64, f64)>> {
        let mut segments = Vec::new();
        let mut current: Vec<(f64, f64)> = Vec::new();
        for &point in &self.points {
            if is_finite_point(point) {
                current.push(point);
            } else if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            segments.push(current);
        }
        segments
    }

    /// Segments after applying the optional fitter to each finite run.
    fn fitted_segments(&self) -> Vec<Vec<(f64, f64)>> {
        let segments = self.raw_segments();
        let fitted: Vec<Vec<(f64, f64)>> = match &self.fitter {
            Some(fitter) => segments
                .into_iter()
                .filter_map(|segment| {
                    let fitted = if segment.len() >= 2 {
                        finite_points(&fitter.fit(&segment))
                    } else {
                        segment
                    };
                    (!fitted.is_empty()).then_some(fitted)
                })
                .collect(),
            None => segments,
        };
        match self.downsample {
            Some(policy) => fitted
                .into_iter()
                .filter_map(|segment| {
                    if policy.should_downsample(segment.len()) {
                        let reduced = finite_points(&policy.downsample(&segment));
                        (!reduced.is_empty()).then_some(reduced)
                    } else {
                        (!segment.is_empty()).then_some(segment)
                    }
                })
                .collect(),
            None => fitted,
        }
    }

    /// Finite input points after applying the optional fitter (segments flattened).
    #[cfg(test)]
    fn fitted_points(&self) -> Vec<(f64, f64)> {
        self.fitted_segments().into_iter().flatten().collect()
    }

    fn fill_color(&self) -> Color {
        self.baseline_color.unwrap_or_else(|| with_alpha(self.color, 64))
    }

    /// Returns the data-space bounds, recomputed only when the revision changes.
    fn cached_bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let mut guard = self.cache.borrow_mut();
        let cache = &mut *guard;
        if cache.bounds_revision == Some(self.revision) {
            return cache.bounds;
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut any = false;
        let mut first_x = 0.0;
        let mut last_x = 0.0;
        for &(x, y) in &self.points {
            if !is_finite_point((x, y)) {
                continue;
            }
            if !any {
                first_x = x;
            }
            last_x = x;
            any = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        let bounds = if any {
            let base = (min_x, min_y, max_x - min_x, max_y - min_y);
            if let Some(baseline) = self.baseline.filter(|value| value.is_finite()) {
                let mut accumulator = BoundsAccumulator::new();
                accumulator.add_rect(base.0, base.1, base.2, base.3);
                accumulator.add_point(first_x, baseline);
                accumulator.add_point(last_x, baseline);
                accumulator.finish()
            } else {
                Some(base)
            }
        } else {
            None
        };
        cache.bounds = bounds;
        cache.bounds_revision = Some(self.revision);
        bounds
    }

    /// Rebuilds the fitted segments and pixel geometry when their keys changed.
    fn refresh_cache(&self, mapper: &PointMapper) {
        let mut guard = self.cache.borrow_mut();
        let cache = &mut *guard;
        if cache.segments_revision != Some(self.revision) {
            cache.segments = self.fitted_segments();
            cache.segments_revision = Some(self.revision);
            cache.geometry_key = None;
        }
        let key = GeometryKey { revision: self.revision, mapper: mapper_key(mapper) };
        if cache.geometry_key == Some(key) {
            return;
        }
        cache.fills.clear();
        cache.rings.clear();
        cache.line_runs.clear();
        if cache.segments.is_empty() {
            cache.geometry_key = Some(key);
            return;
        }
        let style = self.style;
        let wants_fill = self.baseline.is_some_and(|value| value.is_finite())
            && matches!(style, CurveStyle::Lines | CurveStyle::Steps | CurveStyle::StepsPre);
        let wants_lines = matches!(
            style,
            CurveStyle::Lines | CurveStyle::Steps | CurveStyle::StepsPre | CurveStyle::ClosedLoop
        );
        let wants_ring = style == CurveStyle::ClosedLoop;
        let segments = std::mem::take(&mut cache.segments);
        let mut scratch = std::mem::take(&mut cache.polygon_scratch);
        if wants_fill {
            cache.fills.reserve(segments.len());
        }
        if wants_ring {
            cache.rings.reserve(segments.len());
        }
        if wants_lines {
            cache.line_runs.reserve(segments.len());
        }
        for segment in &segments {
            let stepped = match style {
                CurveStyle::Steps => Some(step_points_post(segment)),
                CurveStyle::StepsPre => Some(step_points_pre(segment)),
                _ => None,
            };
            let shape = stepped.as_deref().unwrap_or(segment.as_slice());
            if wants_fill {
                cache.fills.push(self.clipped_fill_polygon(shape, mapper, &mut scratch));
            }
            if wants_lines {
                let runs = mapper.split_polyline(shape);
                cache.line_runs.push(
                    runs.into_iter()
                        .map(|run| run.into_iter().map(to_core_point).collect())
                        .collect(),
                );
            }
            if wants_ring {
                cache.rings.push(self.clipped_ring(shape, mapper));
            }
        }
        cache.segments = segments;
        cache.polygon_scratch = scratch;
        cache.geometry_key = Some(key);
    }

    /// Clips the baseline-filled polygon for one geometry shape into cached core points.
    fn clipped_fill_polygon(
        &self,
        shape: &[(f64, f64)],
        mapper: &PointMapper,
        scratch: &mut Vec<(f64, f64)>,
    ) -> Vec<Point> {
        let Some(baseline) = self.baseline.filter(|value| value.is_finite()) else {
            return Vec::new();
        };
        if shape.len() < 2 {
            return Vec::new();
        }
        let Some(first) = shape.first().copied() else { return Vec::new() };
        let Some(last) = shape.last().copied() else { return Vec::new() };
        scratch.clear();
        scratch.extend_from_slice(shape);
        scratch.push((last.0, baseline));
        scratch.push((first.0, baseline));
        let clipped = mapper.clip_polygon(scratch);
        if clipped.len() < 3 {
            return Vec::new();
        }
        clipped.iter().map(|point| to_core_point(*point)).collect()
    }

    /// Clips a closed-loop polygon into cached core points.
    fn clipped_ring(&self, points: &[(f64, f64)], mapper: &PointMapper) -> Vec<Point> {
        if points.len() < 3 {
            return Vec::new();
        }
        let clipped = mapper.clip_polygon(points);
        if clipped.len() < 3 {
            return Vec::new();
        }
        clipped.iter().map(|point| to_core_point(*point)).collect()
    }

    fn draw_baseline_fill(&self, fill: &[Point], ctx: &mut dyn ChartContext) {
        if fill.len() >= 3 {
            ctx.draw_polygon(fill, self.fill_color());
        }
    }

    fn draw_line_runs(&self, runs: &[Vec<Point>], ctx: &mut dyn ChartContext) {
        for run in runs {
            if run.len() >= 2 {
                ctx.draw_path(run, self.line_width, self.color);
            }
        }
    }

    fn draw_horizontal_sticks(
        &self,
        points: &[(f64, f64)],
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let baseline = self.x_baseline.unwrap_or(0.0);
        if !baseline.is_finite() {
            return;
        }
        for (x, y) in points {
            if !is_finite_point((*x, *y)) {
                continue;
            }
            if let Some((start, end)) = mapper.clip_segment((baseline, *y), (*x, *y)) {
                ctx.draw_line(
                    to_core_point(start),
                    to_core_point(end),
                    self.line_width,
                    self.color,
                );
            }
        }
    }

    fn draw_closed_loop(
        &self,
        points: &[(f64, f64)],
        ring: &[Point],
        runs: &[Vec<Point>],
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        if ring.len() >= 3 {
            ctx.draw_polygon(ring, self.fill_color());
        }
        self.draw_line_runs(runs, ctx);
        if points.len() >= 2 {
            let first = points[0];
            let last = points[points.len() - 1];
            if let Some((start, end)) = mapper.clip_segment(last, first) {
                ctx.draw_line(
                    to_core_point(start),
                    to_core_point(end),
                    self.line_width,
                    self.color,
                );
            }
        }
    }

    fn draw_sticks(&self, points: &[(f64, f64)], mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        let baseline = self.baseline.unwrap_or(0.0);
        if !baseline.is_finite() {
            return;
        }
        for (x, y) in points {
            if !is_finite_point((*x, *y)) {
                continue;
            }
            if let Some((start, end)) = mapper.clip_segment((*x, baseline), (*x, *y)) {
                ctx.draw_line(
                    to_core_point(start),
                    to_core_point(end),
                    self.line_width,
                    self.color,
                );
            }
        }
    }

    fn draw_points(&self, points: &[(f64, f64)], mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        for (x, y) in points {
            let Some(mapped) = map_inside(mapper, *x, *y) else {
                continue;
            };
            if self.style == CurveStyle::Dots {
                let radius = (self.symbol_size * 0.4).max(1.0);
                ctx.draw_circle(to_core_point(mapped), radius, self.color);
            } else {
                self.symbol.draw(ctx, mapped, self.symbol_size, self.color);
            }
        }
    }
}

impl PlotItem for CurveItem {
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
        self.cached_bounds()
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn legend_color(&self) -> Option<rust_widgets::core::Color> {
        Some(self.color)
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        point_tooltip(&self.title, &self.points, x, y)
    }

    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        let name = if self.title.is_empty() { "curve".to_string() } else { self.title.clone() };
        vec![(name, self.points.clone())]
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        self.refresh_cache(mapper);
        let cache_ref = self.cache.borrow();
        let cache = &*cache_ref;
        if cache.segments.is_empty() {
            self.dirty.clear();
            return;
        }
        match self.style {
            CurveStyle::Lines | CurveStyle::Steps | CurveStyle::StepsPre => {
                for index in 0..cache.segments.len() {
                    let fill = cache.fills.get(index).map(Vec::as_slice).unwrap_or(&[]);
                    self.draw_baseline_fill(fill, ctx);
                    let runs = cache.line_runs.get(index).map(Vec::as_slice).unwrap_or(&[]);
                    self.draw_line_runs(runs, ctx);
                    if self.show_symbols {
                        self.draw_points(&cache.segments[index], mapper, ctx);
                    }
                }
            }
            CurveStyle::Sticks => {
                for segment in &cache.segments {
                    self.draw_sticks(segment, mapper, ctx);
                    if self.show_symbols {
                        self.draw_points(segment, mapper, ctx);
                    }
                }
            }
            CurveStyle::HorizontalSticks => {
                for segment in &cache.segments {
                    self.draw_horizontal_sticks(segment, mapper, ctx);
                    if self.show_symbols {
                        self.draw_points(segment, mapper, ctx);
                    }
                }
            }
            CurveStyle::ClosedLoop => {
                for index in 0..cache.segments.len() {
                    let segment = &cache.segments[index];
                    let ring = cache.rings.get(index).map(Vec::as_slice).unwrap_or(&[]);
                    let runs = cache.line_runs.get(index).map(Vec::as_slice).unwrap_or(&[]);
                    self.draw_closed_loop(segment, ring, runs, mapper, ctx);
                    if self.show_symbols {
                        self.draw_points(segment, mapper, ctx);
                    }
                }
            }
            CurveStyle::Dots | CurveStyle::Symbols => {
                for segment in &cache.segments {
                    self.draw_points(segment, mapper, ctx);
                }
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

/// Converts a polyline into a horizontal-then-vertical (post) staircase polyline.
fn step_points_post(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut result = Vec::with_capacity(points.len() * 2 - 1);
    result.push(points[0]);
    for pair in points.windows(2) {
        let (_, y0) = pair[0];
        let (x1, y1) = pair[1];
        result.push((x1, y0));
        result.push((x1, y1));
    }
    result
}

/// Converts a polyline into a vertical-then-horizontal (pre) staircase polyline.
fn step_points_pre(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut result = Vec::with_capacity(points.len() * 2 - 1);
    result.push(points[0]);
    for pair in points.windows(2) {
        let (x0, _) = pair[0];
        let (_, y1) = pair[1];
        result.push((x0, y1));
        result.push(pair[1]);
    }
    result
}

impl std::fmt::Debug for CurveItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CurveItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("points", &self.points)
            .field("style", &self.style)
            .field("color", &self.color)
            .field("line_width", &self.line_width)
            .field("baseline", &self.baseline)
            .field("baseline_color", &self.baseline_color)
            .field("symbol", &self.symbol)
            .field("symbol_size", &self.symbol_size)
            .field("show_symbols", &self.show_symbols)
            .field("has_fitter", &self.fitter.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::WeedingFitter;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            crate::base::Interval::new(0.0, 10.0),
            crate::base::Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn empty_single_and_out_of_range_do_not_panic() {
        let mut ctx = MemoryChartContext::default();
        let map = mapper();
        let empty = CurveItem::new("empty", vec![]);
        empty.draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());
        assert!(empty.bounding_rect().is_none());

        let single = CurveItem::new("single", vec![(5.0, 5.0)]).with_style(CurveStyle::Symbols);
        single.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 1, "single symbol draws once");
        assert!(single.bounding_rect().is_some());

        let mut ctx = MemoryChartContext::default();
        let out = CurveItem::new("out", vec![(100.0, 100.0), (200.0, 200.0)])
            .with_style(CurveStyle::Symbols);
        out.draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());
    }

    #[test]
    fn five_styles_draw_geometry() {
        let points = vec![(1.0, 2.0), (4.0, 7.0), (8.0, 3.0)];
        for style in [
            CurveStyle::Lines,
            CurveStyle::Steps,
            CurveStyle::StepsPre,
            CurveStyle::Sticks,
            CurveStyle::HorizontalSticks,
            CurveStyle::ClosedLoop,
            CurveStyle::Dots,
            CurveStyle::Symbols,
        ] {
            let item = CurveItem::new("c", points.clone()).with_style(style);
            let mut ctx = MemoryChartContext::default();
            item.draw(&mapper(), &mut ctx);
            assert!(!ctx.commands.is_empty(), "{style:?} should draw");
        }
    }

    #[test]
    fn baseline_fill_uses_polygon_and_fitter_is_applied() {
        let item = CurveItem::new("c", vec![(1.0, 2.0), (4.0, 7.0), (8.0, 3.0)]).with_baseline(0.0);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("polygon:")));

        let many: Vec<(f64, f64)> =
            (0..=20).map(|i| (i as f64 * 0.4, 2.0 * i as f64 * 0.4)).collect();
        let plain = CurveItem::new("plain", many.clone());
        let fitted = CurveItem::new("fit", many).with_fitter(Box::new(WeedingFitter::new(0.001)));
        assert!(fitted.has_fitter());
        assert!(fitted.fitted_points().len() < plain.fitted_points().len());
    }

    #[test]
    fn nan_samples_break_the_line_into_separate_runs() {
        let map = mapper();
        let item = CurveItem::new(
            "nan",
            vec![(1.0, 1.0), (2.0, 2.0), (f64::NAN, f64::NAN), (5.0, 5.0), (6.0, 6.0)],
        );
        let mut ctx = MemoryChartContext::default();
        item.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 2, "NaN splits the curve into two runs: {:?}", ctx.commands);
        for command in &ctx.commands {
            assert!(command.starts_with("path:["), "{command}");
            let inner = command.trim_start_matches("path:[");
            let points = inner.split(']').next().unwrap_or_default();
            assert_eq!(points.split_whitespace().count(), 2, "each run has two points: {command}");
        }
        // A single NaN coordinate is enough to split; the point itself is not drawn.
        let mut ctx = MemoryChartContext::default();
        let partial =
            CurveItem::new("partial", vec![(1.0, 1.0), (2.0, f64::NAN), (3.0, 3.0), (4.0, 4.0)]);
        partial.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 1, "leading singleton is dropped, trailing pair drawn");
        assert!(
            ctx.commands[0].contains("30,70") && ctx.commands[0].contains("40,60"),
            "{:?}",
            ctx.commands
        );

        let mut ctx = MemoryChartContext::default();
        CurveItem::new("all-nan", vec![(f64::NAN, 1.0), (2.0, f64::NAN)]).draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());
    }

    #[test]
    fn smoothing_switch_attaches_and_clears_a_fitter() {
        let points: Vec<(f64, f64)> = (0..=12)
            .map(|index| {
                let x = index as f64 * 0.5;
                (x, (x * 1.7).sin())
            })
            .collect();
        let mut item = CurveItem::new("smooth", points.clone());
        assert!(!item.has_fitter());
        let plain_len = item.fitted_points().len();
        item.set_smoothing(0.05);
        assert!(item.has_fitter());
        let smoothed = item.fitted_points();
        assert_eq!(smoothed.first(), points.first());
        assert_eq!(smoothed.last(), points.last());
        assert_ne!(smoothed, points, "smoothing must change the interior shape");
        assert!(smoothed.len() <= plain_len);
        item.clear_fitter();
        assert!(!item.has_fitter());
        let built = CurveItem::new("built", points.clone()).with_smoothing(0.05);
        assert!(built.has_fitter());
    }

    #[test]
    fn style_variants_produce_expected_geometry() {
        let points = vec![(1.0, 2.0), (4.0, 7.0), (8.0, 3.0)];
        let map = mapper();
        assert_eq!(
            step_points_post(&points),
            vec![(1.0, 2.0), (4.0, 2.0), (4.0, 7.0), (8.0, 7.0), (8.0, 3.0)]
        );
        assert_eq!(
            step_points_pre(&points),
            vec![(1.0, 2.0), (1.0, 7.0), (4.0, 7.0), (4.0, 3.0), (8.0, 3.0)]
        );
        assert_eq!(step_points_post(&[(1.0, 2.0)]), vec![(1.0, 2.0)]);
        assert_eq!(step_points_pre(&[]), Vec::<(f64, f64)>::new());

        let mut ctx = MemoryChartContext::default();
        CurveItem::new("closed", points.clone())
            .with_style(CurveStyle::ClosedLoop)
            .draw(&map, &mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("polygon:")));
        assert!(ctx.commands.iter().filter(|c| c.starts_with("path:")).count() >= 1);
        assert!(ctx.commands.iter().any(|c| c.starts_with("line:")), "closing segment");

        let mut ctx = MemoryChartContext::default();
        CurveItem::new("hsticks", points.clone())
            .with_style(CurveStyle::HorizontalSticks)
            .with_x_baseline(2.0)
            .draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 3, "one stick per point: {:?}", ctx.commands);
        let item = CurveItem::new("hsticks", points.clone())
            .with_style(CurveStyle::HorizontalSticks)
            .with_x_baseline(2.0);
        assert_eq!(item.x_baseline(), Some(2.0));

        // Degenerate inputs draw nothing for the new variants.
        for style in [CurveStyle::StepsPre, CurveStyle::HorizontalSticks, CurveStyle::ClosedLoop] {
            for input in [Vec::new(), vec![(100.0, 100.0), (200.0, 200.0)]] {
                let mut ctx = MemoryChartContext::default();
                CurveItem::new("degenerate", input).with_style(style).draw(&map, &mut ctx);
                assert!(ctx.commands.is_empty(), "{style:?} must not draw degenerate input");
            }
        }
    }

    #[test]
    fn repeated_draws_reuse_cached_segments_without_refitting() {
        use std::cell::Cell;
        use std::rc::Rc;

        struct CountingFitter {
            calls: Rc<Cell<usize>>,
        }

        impl CurveFitter for CountingFitter {
            fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
                self.calls.set(self.calls.get() + 1);
                points.to_vec()
            }
        }

        let calls = Rc::new(Cell::new(0));
        let mut item =
            CurveItem::new("cached", vec![(1.0, 1.0), (2.0, 2.0), (3.0, 3.0), (4.0, 4.0)])
                .with_baseline(0.0);
        item.set_fitter(Some(Box::new(CountingFitter { calls: calls.clone() })));
        let map = mapper();
        let mut first = MemoryChartContext::default();
        item.draw(&map, &mut first);
        assert_eq!(calls.get(), 1, "first draw fits the segment once");
        let mut second = MemoryChartContext::default();
        item.draw(&map, &mut second);
        assert_eq!(calls.get(), 1, "unchanged redraw must not refit");
        assert_eq!(first.commands, second.commands, "cached geometry matches the first frame");

        let resized = PointMapper::new(
            Rect::new(0, 0, 200, 100),
            crate::base::Interval::new(0.0, 10.0),
            crate::base::Interval::new(0.0, 10.0),
        );
        let mut third = MemoryChartContext::default();
        item.draw(&resized, &mut third);
        assert_eq!(calls.get(), 1, "mapper change reuses fitted data-space segments");
        assert!(!third.commands.is_empty());

        item.set_points(vec![(1.0, 1.0), (5.0, 5.0), (9.0, 2.0)]);
        let mut fourth = MemoryChartContext::default();
        item.draw(&map, &mut fourth);
        assert_eq!(calls.get(), 2, "set_points invalidates the cached segments");
    }

    #[test]
    fn bounding_rect_cache_tracks_revision() {
        let mut item = CurveItem::new("c", vec![(1.0, 2.0), (4.0, 7.0), (8.0, 3.0)]);
        assert_eq!(item.bounding_rect(), Some((1.0, 2.0, 7.0, 5.0)));
        assert_eq!(item.bounding_rect(), Some((1.0, 2.0, 7.0, 5.0)));
        assert_eq!(item.cache.borrow().bounds_revision, Some(item.revision));
        item.set_baseline(Some(0.0));
        assert_eq!(item.bounding_rect(), Some((1.0, 0.0, 7.0, 7.0)));
        item.set_points(vec![(2.0, 3.0), (6.0, 5.0)]);
        assert_eq!(item.bounding_rect(), Some((2.0, 0.0, 4.0, 5.0)));
    }

    #[test]
    fn visibility_and_tooltip() {
        let mut item = CurveItem::new("curve", vec![(5.0, 5.0)]);
        assert_eq!(item.title(), "curve");
        assert_eq!(item.legend_label(), Some("curve"));
        assert!(item.dirty_notify());
        assert_eq!(item.tooltip(5.0, 5.0).as_deref(), Some("curve: (5, 5)"));
        item.set_visible(false);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
    }
}
