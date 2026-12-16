// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Two-dimensional histogram item: renders a [`Bin2D`] grid through a colour map.

use rust_widgets::core::Color;

use crate::base::{Bin2D, ColorMap, ColorMapPreset, GridField, Interval};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::DirtyFlag;

/// A 2D histogram item backed by a [`Bin2D`] grid.
pub struct Histogram2DItem {
    title: String,
    visible: bool,
    bins: Option<Bin2D>,
    color_map: Box<dyn ColorMap>,
    normalized: bool,
    dirty: DirtyFlag,
}

impl Histogram2DItem {
    /// Creates a 2D histogram from an existing bin grid.
    pub fn new(title: impl Into<String>, bins: Bin2D) -> Self {
        Self {
            title: title.into(),
            visible: true,
            bins: Some(bins),
            color_map: Box::new(ColorMapPreset::Viridis.linear()),
            normalized: false,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates a 2D histogram by binning `points`.
    pub fn from_points(
        title: impl Into<String>,
        x_bins: usize,
        y_bins: usize,
        x_range: Interval,
        y_range: Interval,
        points: &[(f64, f64)],
    ) -> Option<Self> {
        let bins = Bin2D::from_points(x_bins, y_bins, x_range, y_range, points)?;
        Some(Self::new(title, bins))
    }

    /// Creates a 2D histogram without bin data.
    pub fn empty(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            bins: None,
            color_map: Box::new(ColorMapPreset::Viridis.linear()),
            normalized: false,
            dirty: DirtyFlag::new(),
        }
    }

    /// Whether bin data is present.
    pub fn has_bins(&self) -> bool {
        self.bins.is_some()
    }

    /// The backing bin grid.
    pub fn bins(&self) -> Option<&Bin2D> {
        self.bins.as_ref()
    }

    /// The histogram grid as the shared [`GridField`] (raw counts, or density when
    /// [`Self::is_normalized`] is set).
    pub fn grid_field(&self) -> Option<GridField> {
        GridField::from_bin2d(self.bins.as_ref()?, self.normalized)
    }

    /// Replaces or clears the bin grid.
    pub fn set_bins(&mut self, bins: Option<Bin2D>) {
        self.bins = bins;
        self.dirty.mark();
    }

    /// Sets the colour map.
    pub fn set_color_map(&mut self, color_map: Box<dyn ColorMap>) {
        self.color_map = color_map;
        self.dirty.mark();
    }

    /// Builder helper setting the colour map.
    pub fn with_color_map(mut self, color_map: Box<dyn ColorMap>) -> Self {
        self.set_color_map(color_map);
        self
    }

    /// Sets a preset colour map.
    pub fn set_preset(&mut self, preset: ColorMapPreset) {
        self.color_map = Box::new(preset.linear());
        self.dirty.mark();
    }

    /// Whether cell colours use density-normalized counts instead of raw counts.
    pub fn is_normalized(&self) -> bool {
        self.normalized
    }

    /// Enables or disables density normalization for colouring.
    pub fn set_normalized(&mut self, normalized: bool) {
        self.normalized = normalized;
        self.dirty.mark();
    }

    /// Value of each cell in row-major order, honouring [`Self::is_normalized`].
    fn cell_values(&self) -> Vec<f64> {
        let Some(bins) = &self.bins else { return Vec::new() };
        if self.normalized {
            bins.density()
        } else {
            bins.counts().iter().map(|count| *count as f64).collect()
        }
    }

    /// Colour for a cell value given the maximum value in the grid.
    fn cell_color(&self, value: f64, max_value: f64) -> Color {
        if !value.is_finite() || value <= 0.0 {
            return Color::rgba(0, 0, 0, 0);
        }
        let t = if max_value > 0.0 { value / max_value } else { 1.0 };
        self.color_map.color(t)
    }
}

impl PlotItem for Histogram2DItem {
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
        let bins = self.bins.as_ref()?;
        if bins.total_count() == 0 {
            return None;
        }
        let x = bins.x_range();
        let y = bins.y_range();
        Some((x.min, y.min, x.width(), y.width()))
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let Some(bins) = &self.bins else {
            self.dirty.clear();
            return;
        };
        if bins.total_count() == 0 {
            self.dirty.clear();
            return;
        }
        let values = self.cell_values();
        let max_value =
            values.iter().copied().filter(|value| value.is_finite()).fold(0.0, f64::max);
        let x_range = bins.x_range();
        let y_range = bins.y_range();
        let cell_width = x_range.width() / bins.x_bins() as f64;
        let cell_height = y_range.width() / bins.y_bins() as f64;
        for y_index in 0..bins.y_bins() {
            for x_index in 0..bins.x_bins() {
                let index = y_index * bins.x_bins() + x_index;
                let Some(&value) = values.get(index) else { continue };
                if !value.is_finite() || value <= 0.0 {
                    continue;
                }
                let x0 = x_range.min + cell_width * x_index as f64;
                let y0 = y_range.min + cell_height * y_index as f64;
                let polygon = [
                    (x0, y0),
                    (x0 + cell_width, y0),
                    (x0 + cell_width, y0 + cell_height),
                    (x0, y0 + cell_height),
                ];
                let clipped = mapper.clip_polygon(&polygon);
                if clipped.len() >= 3 {
                    let points: Vec<_> =
                        clipped.iter().map(|point| to_core_point(*point)).collect();
                    ctx.draw_polygon(&points, self.cell_color(value, max_value));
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
    fn binning_boundaries_and_density_normalization() {
        let points = [(0.0, 0.0), (4.9, 4.9), (5.0, 5.0), (9.9, 9.9), (10.0, 10.0)];
        let item = Histogram2DItem::from_points(
            "hist2d",
            2,
            2,
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
            &points,
        )
        .expect("valid bins");
        let bins = item.bins().expect("bins");
        assert_eq!(bins.total_count(), 5);
        assert_eq!(bins.outlier_count(), 0);
        assert_eq!(bins.count_at(0, 0), Some(2));
        assert_eq!(bins.count_at(1, 1), Some(3));
        assert_eq!(item.title(), "hist2d");
        assert!(item.bounding_rect().is_some());

        let mut normalized = Histogram2DItem::from_points(
            "norm",
            2,
            2,
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
            &points,
        )
        .expect("valid bins");
        normalized.set_normalized(true);
        assert!(normalized.is_normalized());
        let values = normalized.cell_values();
        let density_sum: f64 = normalized.bins().expect("bins").density().iter().sum();
        assert!(density_sum > 0.0);
        assert_eq!(values.len(), 4);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let map = mapper();
        let mut ctx = MemoryChartContext::default();
        Histogram2DItem::empty("empty").draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());
        assert!(Histogram2DItem::empty("empty").bounding_rect().is_none());

        let single = Histogram2DItem::from_points(
            "single",
            2,
            2,
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
            &[(5.0, 5.0)],
        )
        .expect("bins");
        let mut ctx = MemoryChartContext::default();
        single.draw(&map, &mut ctx);
        assert_eq!(ctx.commands.len(), 1);

        let out = Histogram2DItem::from_points(
            "out",
            2,
            2,
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
            &[(100.0, 100.0)],
        )
        .expect("bins");
        let mut ctx = MemoryChartContext::default();
        out.draw(&map, &mut ctx);
        assert!(ctx.commands.is_empty());
        assert!(out.bounding_rect().is_none());
        assert!(Histogram2DItem::from_points(
            "bad",
            0,
            1,
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
            &[]
        )
        .is_none());
    }

    #[test]
    fn snapshot_renders_colour_mapped_cells() {
        let points = [(1.0, 1.0), (1.5, 1.5), (8.0, 8.0), (2.0, 8.0)];
        let item = Histogram2DItem::from_points(
            "hist2d",
            4,
            4,
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
            &points,
        )
        .expect("bins");
        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let output = svg.to_svg_string();
        assert!(output.contains("<polygon"));
        assert!(!item.dirty_notify());
    }
}
