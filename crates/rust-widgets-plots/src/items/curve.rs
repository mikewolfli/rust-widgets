// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Curve item supporting five drawing styles, baseline fill and curve fitters.

use rust_widgets::core::Color;

use crate::base::{CurveFitter, CurveSmoothingFitter};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

pub use super::symbols::MarkerSymbol;
use super::util::{
    bounds_from_points, draw_pixel_polyline, finite_points, is_finite_point, map_inside,
    point_tooltip, with_alpha, BoundsAccumulator, DirtyFlag,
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
    fitter: Option<Box<dyn CurveFitter>>,
    dirty: DirtyFlag,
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
            fitter: None,
            dirty: DirtyFlag::new(),
        }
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
        self.dirty.mark();
    }

    /// The sample points.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Sets the drawing style.
    pub fn set_style(&mut self, style: CurveStyle) {
        self.style = style;
        self.dirty.mark();
    }

    /// The current drawing style.
    pub fn style(&self) -> CurveStyle {
        self.style
    }

    /// Sets the stroke/marker color.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// The stroke/marker color.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the line/stick stroke width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    /// The line width in pixels.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Enables or disables baseline fill. `None` disables fill.
    pub fn set_baseline(&mut self, baseline: Option<f64>) {
        self.baseline = baseline.filter(|value| value.is_finite());
        self.dirty.mark();
    }

    /// The configured baseline.
    pub fn baseline(&self) -> Option<f64> {
        self.baseline
    }

    /// Sets the horizontal-stick x reference value; `None` uses `0.0`.
    pub fn set_x_baseline(&mut self, baseline: Option<f64>) {
        self.x_baseline = baseline.filter(|value| value.is_finite());
        self.dirty.mark();
    }

    /// The configured horizontal-stick x reference.
    pub fn x_baseline(&self) -> Option<f64> {
        self.x_baseline
    }

    /// Sets the baseline fill color. `None` derives a translucent tint of the line color.
    pub fn set_baseline_color(&mut self, color: Option<Color>) {
        self.baseline_color = color;
        self.dirty.mark();
    }

    /// Sets the marker used by [`CurveStyle::Symbols`].
    pub fn set_symbol(&mut self, symbol: MarkerSymbol) {
        self.symbol = symbol;
        self.dirty.mark();
    }

    /// The marker used by [`CurveStyle::Symbols`].
    pub fn symbol(&self) -> MarkerSymbol {
        self.symbol
    }

    /// Sets the marker diameter used by [`CurveStyle::Symbols`].
    pub fn set_symbol_size(&mut self, size: f32) {
        self.symbol_size = if size.is_finite() { size.max(1.0) } else { 5.0 };
        self.dirty.mark();
    }

    /// Attaches or removes a curve fitter.
    pub fn set_fitter(&mut self, fitter: Option<Box<dyn CurveFitter>>) {
        self.fitter = fitter;
        self.dirty.mark();
    }

    /// Whether a fitter is attached.
    pub fn has_fitter(&self) -> bool {
        self.fitter.is_some()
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
        match &self.fitter {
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

    fn draw_baseline_fill(
        &self,
        shape: &[(f64, f64)],
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let Some(baseline) = self.baseline.filter(|value| value.is_finite()) else {
            return;
        };
        if shape.len() < 2 {
            return;
        }
        let Some(first) = shape.first().copied() else { return };
        let Some(last) = shape.last().copied() else { return };
        let mut polygon = shape.to_vec();
        polygon.push((last.0, baseline));
        polygon.push((first.0, baseline));
        let clipped = mapper.clip_polygon(&polygon);
        if clipped.len() >= 3 {
            let points: Vec<_> = clipped.iter().map(|p| to_core_point(*p)).collect();
            ctx.draw_polygon(&points, self.fill_color());
        }
    }

    fn draw_lines(&self, points: &[(f64, f64)], mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        for segment in mapper.split_polyline(points) {
            draw_pixel_polyline(ctx, &segment, self.line_width, self.color);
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
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        if points.len() >= 3 {
            let clipped = mapper.clip_polygon(points);
            if clipped.len() >= 3 {
                let ring: Vec<_> = clipped.iter().map(|point| to_core_point(*point)).collect();
                ctx.draw_polygon(&ring, self.fill_color());
            }
        }
        self.draw_lines(points, mapper, ctx);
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
        self.dirty.mark();
    }

    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        let finite = finite_points(&self.points);
        let base = bounds_from_points(&finite)?;
        let Some(baseline) = self.baseline.filter(|value| value.is_finite()) else {
            return Some(base);
        };
        let first_x = finite.first().map(|p| p.0).unwrap_or(base.0);
        let last_x = finite.last().map(|p| p.0).unwrap_or(base.0 + base.2);
        let mut bounds = BoundsAccumulator::new();
        bounds.add_rect(base.0, base.1, base.2, base.3);
        bounds.add_point(first_x, baseline);
        bounds.add_point(last_x, baseline);
        bounds.finish()
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        point_tooltip(&self.title, &self.points, x, y)
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let segments = self.fitted_segments();
        if segments.is_empty() {
            self.dirty.clear();
            return;
        }
        match self.style {
            CurveStyle::Lines => {
                for segment in &segments {
                    self.draw_baseline_fill(segment, mapper, ctx);
                    self.draw_lines(segment, mapper, ctx);
                }
            }
            CurveStyle::Steps => {
                for segment in &segments {
                    let stepped = step_points_post(segment);
                    self.draw_baseline_fill(&stepped, mapper, ctx);
                    self.draw_lines(&stepped, mapper, ctx);
                }
            }
            CurveStyle::StepsPre => {
                for segment in &segments {
                    let stepped = step_points_pre(segment);
                    self.draw_baseline_fill(&stepped, mapper, ctx);
                    self.draw_lines(&stepped, mapper, ctx);
                }
            }
            CurveStyle::Sticks => {
                for segment in &segments {
                    self.draw_sticks(segment, mapper, ctx);
                }
            }
            CurveStyle::HorizontalSticks => {
                for segment in &segments {
                    self.draw_horizontal_sticks(segment, mapper, ctx);
                }
            }
            CurveStyle::ClosedLoop => {
                for segment in &segments {
                    self.draw_closed_loop(segment, mapper, ctx);
                }
            }
            CurveStyle::Dots | CurveStyle::Symbols => {
                for segment in &segments {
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
