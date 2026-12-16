// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Digital (logic-level) waveform item: draws 0/1 state steps with optional baseline.

use rust_widgets::core::Color;

use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{
    bounds_from_points, draw_pixel_polyline, finite_points, point_tooltip, DirtyFlag,
};

/// A digital logic waveform item.
///
/// Samples are classified as high (`value >= threshold`) or low; consecutive
/// samples with the same level are compressed and level changes become vertical
/// transitions at the sample x position.
pub struct DigitalCurveItem {
    title: String,
    visible: bool,
    points: Vec<(f64, f64)>,
    threshold: f64,
    low_level: f64,
    high_level: f64,
    color: Color,
    line_width: f32,
    baseline: Option<f64>,
    dirty: DirtyFlag,
}

impl DigitalCurveItem {
    /// Creates a digital waveform at levels `0` (low) and `1` (high).
    pub fn new(title: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            points,
            threshold: 0.5,
            low_level: 0.0,
            high_level: 1.0,
            color: Color::rgb(31, 119, 180),
            line_width: 1.5,
            baseline: Some(0.0),
            dirty: DirtyFlag::new(),
        }
    }

    /// Builder helper that sets the (x, value) samples.
    pub fn with_points(mut self, points: Vec<(f64, f64)>) -> Self {
        self.set_points(points);
        self
    }

    /// Builder helper setting the stroke colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Replaces the samples.
    pub fn set_points(&mut self, points: Vec<(f64, f64)>) {
        self.points = points;
        self.dirty.mark();
    }

    /// The samples.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Sets the stroke colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// The stroke colour.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the line width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.5 };
        self.dirty.mark();
    }

    /// Sets the classification threshold (non-finite falls back to `0.5`).
    pub fn set_threshold(&mut self, threshold: f64) {
        self.threshold = if threshold.is_finite() { threshold } else { 0.5 };
        self.dirty.mark();
    }

    /// The classification threshold.
    pub fn threshold(&self) -> f64 {
        self.threshold
    }

    /// Sets the low and high drawing levels (non-finite values fall back to `0`/`1`).
    pub fn set_levels(&mut self, low: f64, high: f64) {
        self.low_level = if low.is_finite() { low } else { 0.0 };
        self.high_level = if high.is_finite() { high } else { 1.0 };
        self.dirty.mark();
    }

    /// The configured `(low, high)` drawing levels.
    pub fn levels(&self) -> (f64, f64) {
        (self.low_level, self.high_level)
    }

    /// Sets or clears the horizontal baseline.
    pub fn set_baseline(&mut self, baseline: Option<f64>) {
        self.baseline = baseline.filter(|value| value.is_finite());
        self.dirty.mark();
    }

    /// Compresses consecutive equal states into `(x, level)` samples.
    ///
    /// The returned list contains the first sample of every run; no vertical
    /// transitions are included.
    pub fn compressed_states(&self) -> Vec<(f64, f64)> {
        let threshold = self.threshold;
        let mut states: Vec<(f64, f64)> = Vec::new();
        for &(x, value) in &self.points {
            if !x.is_finite() || !value.is_finite() {
                continue;
            }
            let level = if value >= threshold { self.high_level } else { self.low_level };
            if states.last().is_none_or(|(_, last)| *last != level) {
                states.push((x, level));
            }
        }
        states
    }

    /// Full step polyline in data space: horizontal runs joined by vertical transitions.
    pub fn step_points(&self) -> Vec<(f64, f64)> {
        let states = self.compressed_states();
        if states.len() < 2 {
            return states;
        }
        let mut result = Vec::with_capacity(states.len() * 2 - 1);
        result.push(states[0]);
        for pair in states.windows(2) {
            let (x0, y0) = pair[0];
            let (x1, y1) = pair[1];
            result.push((x1, y0));
            result.push((x1, y1));
            let _ = x0;
        }
        result
    }
}

impl PlotItem for DigitalCurveItem {
    fn title(&self) -> &str {
        &self.title
    }

    fn series_data(&self) -> Vec<(String, Vec<(f64, f64)>)> {
        let name = if self.title.is_empty() { "digital".to_string() } else { self.title.clone() };
        vec![(name, self.points.clone())]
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
        bounds_from_points(&finite)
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
        let steps = self.step_points();
        if steps.len() >= 2 {
            for run in mapper.split_polyline(&steps) {
                draw_pixel_polyline(ctx, &run, self.line_width, self.color);
            }
        }
        if let Some(baseline) = self.baseline {
            if steps.len() < 2 {
                self.dirty.clear();
                return;
            }
            if let (Some(first), Some(last)) = (steps.first(), steps.last()) {
                if let Some((start, end)) =
                    mapper.clip_segment((first.0, baseline), (last.0, baseline))
                {
                    ctx.draw_line(
                        to_core_point(start),
                        to_core_point(end),
                        self.line_width.max(0.5),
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
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn state_compression_and_transition_points() {
        let item = DigitalCurveItem::new(
            "digital",
            vec![(0.0, 0.0), (1.0, 0.2), (2.0, 0.9), (3.0, 1.0), (4.0, 0.1), (5.0, 0.8)],
        );
        let states = item.compressed_states();
        assert_eq!(states, vec![(0.0, 0.0), (2.0, 1.0), (4.0, 0.0), (5.0, 1.0)]);
        let steps = item.step_points();
        // 2 horizontal + 1 vertical per transition => 2*4 - 1 = 7 points.
        assert_eq!(steps.len(), 7);
        assert_eq!(steps[0], (0.0, 0.0));
        assert_eq!(steps[1], (2.0, 0.0));
        assert_eq!(steps[2], (2.0, 1.0));
        assert_eq!(steps[3], (4.0, 1.0));
        assert_eq!(steps[4], (4.0, 0.0));
        assert_eq!(steps[5], (5.0, 0.0));
        assert_eq!(steps[6], (5.0, 1.0));
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let map = mapper();
        let mut ctx = MemoryChartContext::default();
        DigitalCurveItem::new("empty", Vec::new()).draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());

        let mut ctx = MemoryChartContext::default();
        let single = DigitalCurveItem::new("single", vec![(5.0, 1.0)]);
        single.draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty(), "a single state has no step line");

        let mut ctx = MemoryChartContext::default();
        let out = DigitalCurveItem::new("out", vec![(100.0, 0.0), (200.0, 1.0), (300.0, 0.0)]);
        out.draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty(), "all-out-of-range draws nothing");

        let mut item = DigitalCurveItem::new("levels", vec![(0.0, 0.0), (1.0, 1.0)]);
        item.set_levels(f64::NAN, 5.0);
        item.set_threshold(f64::NAN);
        assert_eq!(item.threshold(), 0.5);
        assert_eq!(item.levels(), (0.0, 5.0));
        item.set_baseline(None);
        assert!(item.bounding_rect().is_some());
    }

    #[test]
    fn snapshot_contains_step_path_and_baseline() {
        let item = DigitalCurveItem::new(
            "clock",
            vec![(0.5, 0.0), (2.0, 1.0), (4.0, 1.0), (5.0, 0.0), (8.0, 1.0)],
        )
        .with_color(Color::rgb(40, 120, 220));
        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let output = svg.to_svg_string();
        assert!(output.contains("<path"));
        assert!(output.contains("<line"), "baseline is drawn as a line");
        assert_eq!(item.legend_label(), Some("clock"));
    }
}
