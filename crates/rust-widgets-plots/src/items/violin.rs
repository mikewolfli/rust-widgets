// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Violin item: mirrored kernel-density shapes with an optional median line.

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
        }
    }
    pub fn samples(&self) -> &[ViolinSample] {
        &self.samples
    }
    pub fn set_samples(&mut self, samples: Vec<ViolinSample>) {
        self.samples = samples;
        self.dirty.mark();
    }
    pub fn set_half_width(&mut self, fraction: f64) {
        self.half_width = if fraction.is_finite() { fraction.clamp(0.05, 1.0) } else { 0.35 };
        self.dirty.mark();
    }
    pub fn with_half_width(mut self, fraction: f64) -> Self {
        self.set_half_width(fraction);
        self
    }
    pub fn set_bandwidth(&mut self, bandwidth: Option<f64>) {
        self.bandwidth = bandwidth.filter(|b| b.is_finite() && *b > 0.0);
        self.dirty.mark();
    }
    pub fn with_bandwidth(mut self, bandwidth: f64) -> Self {
        self.set_bandwidth(Some(bandwidth));
        self
    }
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }
    pub fn set_show_median(&mut self, show: bool) {
        self.show_median = show;
        self.dirty.mark();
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
        self.dirty.mark();
    }
    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }
    fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
        let positions: Vec<f64> =
            self.samples.iter().filter(|s| s.position.is_finite()).map(|s| s.position).collect();
        if positions.is_empty() {
            return None;
        }
        let half = category_half_width(&positions, self.half_width);
        let mut bounds = BoundsAccumulator::new();
        for sample in &self.samples {
            let values = Self::finite_values(sample);
            if values.is_empty() {
                continue;
            }
            bounds.add_rect(
                sample.position - half,
                values[0],
                half * 2.0,
                values[values.len() - 1] - values[0],
            );
        }
        bounds.finish()
    }
    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let positions: Vec<f64> =
            self.samples.iter().filter(|s| s.position.is_finite()).map(|s| s.position).collect();
        let half = category_half_width(&positions, self.half_width);
        if half <= 0.0 {
            self.dirty.clear();
            return;
        }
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
                if let Some((a, b)) = mapper.clip_segment((pos - half, min), (pos + half, min)) {
                    ctx.draw_line(to_core_point(a), to_core_point(b), self.line_width, self.color);
                }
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
            let mut right: Vec<(f64, f64)> =
                densities.iter().map(|(y, d)| (pos + half * d / max_density, *y)).collect();
            let mut left: Vec<(f64, f64)> =
                densities.iter().rev().map(|(y, d)| (pos - half * d / max_density, *y)).collect();
            let mut polygon = Vec::with_capacity(right.len() + left.len());
            polygon.append(&mut right);
            polygon.append(&mut left);
            let clipped = mapper.clip_polygon(&polygon);
            if clipped.len() >= 3 {
                draw_filled_polygon(ctx, &clipped, with_alpha(self.color, self.fill_alpha));
                let mut ring = clipped.clone();
                ring.push(clipped[0]);
                let path: Vec<rust_widgets::core::Point> =
                    ring.iter().map(|p| to_core_point(*p)).collect();
                ctx.draw_path(&path, self.line_width, self.color);
            }
            if self.show_median {
                let median = Self::median(&values);
                if let Some((a, b)) =
                    mapper.clip_segment((pos - half, median), (pos + half, median))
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
}
