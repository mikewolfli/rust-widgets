// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Contour item: draws iso-value lines over a scalar raster with marching squares.
//!
//! The input is a [`GridField`](crate::base::GridField) — the shared scalar-grid type
//! (uniform [`MatrixRaster`](crate::base::MatrixRaster) or explicit-coordinate
//! [`GridRaster`](crate::base::GridRaster)) used by contour, spectrogram and the
//! 2D histogram's grid adapter. Each configured level becomes a set of line
//! segments interpolated along the cell edges it crosses.

use rust_widgets::core::{Color, Point};

use crate::base::{GridField, Interval, RasterData};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::scale_draw::format_tick_label;
use crate::engine::types::ChartContext;

use super::util::{format_number, DirtyFlag};

/// One raster cell corner `(x, y, value)`.
type Corner = (f64, f64, f64);

/// An iso-value contour item over a scalar raster.
pub struct ContourItem {
    title: String,
    visible: bool,
    grid: Option<GridField>,
    levels: Vec<f64>,
    line_width: f32,
    labels: bool,
    color: Color,
    dirty: DirtyFlag,
}

impl ContourItem {
    /// Creates a contour item over `field` with no levels configured yet.
    pub fn new(title: impl Into<String>, field: impl Into<GridField>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            grid: Some(field.into()),
            levels: Vec::new(),
            line_width: 1.5,
            labels: false,
            color: Color::rgb(31, 119, 180),
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates a contour item without raster data.
    pub fn empty(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            grid: None,
            levels: Vec::new(),
            line_width: 1.5,
            labels: false,
            color: Color::rgb(31, 119, 180),
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates a contour item from a dense row-major matrix.
    pub fn from_matrix(
        title: impl Into<String>,
        rows: usize,
        columns: usize,
        values: Vec<f64>,
        x_interval: Interval,
        y_interval: Interval,
    ) -> Option<Self> {
        let field = GridField::new(rows, columns, values, x_interval, y_interval)?;
        Some(Self::new(title, field))
    }

    /// Creates a contour item from explicit x/y coordinates and row-major values.
    pub fn from_grid(
        title: impl Into<String>,
        x: Vec<f64>,
        y: Vec<f64>,
        values: Vec<f64>,
    ) -> Option<Self> {
        let field = GridField::from_coords(x, y, values)?;
        Some(Self::new(title, field))
    }

    /// Whether grid data is attached.
    pub fn has_raster(&self) -> bool {
        self.grid.is_some()
    }

    /// The attached shared grid field, when one is set.
    pub fn grid_field(&self) -> Option<&GridField> {
        self.grid.as_ref()
    }

    /// Replaces or clears the grid field.
    pub fn set_grid_field(&mut self, field: Option<GridField>) {
        self.grid = field;
        self.dirty.mark();
    }

    /// The configured contour levels.
    pub fn levels(&self) -> &[f64] {
        &self.levels
    }

    /// Replaces the contour levels; non-finite levels are ignored.
    pub fn set_levels(&mut self, levels: Vec<f64>) {
        self.levels = levels.into_iter().filter(|level| level.is_finite()).collect();
        self.dirty.mark();
    }

    /// Builder helper setting the contour levels.
    pub fn with_levels(mut self, levels: Vec<f64>) -> Self {
        self.set_levels(levels);
        self
    }

    /// The contour line width in pixels.
    pub fn line_width(&self) -> f32 {
        self.line_width
    }

    /// Sets the contour line width; a non-finite or non-positive width falls back to `1.0`.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() && width > 0.0 { width } else { 1.0 };
        self.dirty.mark();
    }

    /// Builder helper setting the line width.
    pub fn with_line_width(mut self, width: f32) -> Self {
        self.set_line_width(width);
        self
    }

    /// Whether a numeric label is painted for each level.
    pub fn labels(&self) -> bool {
        self.labels
    }

    /// Enables or disables numeric labels at the first segment of each level.
    pub fn set_labels(&mut self, labels: bool) {
        self.labels = labels;
        self.dirty.mark();
    }

    /// Builder helper enabling or disabling level labels.
    pub fn with_labels(mut self, labels: bool) -> Self {
        self.set_labels(labels);
        self
    }

    /// The contour line colour.
    pub fn color(&self) -> Color {
        self.color
    }

    /// Sets the contour line colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Builder helper setting the contour line colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// The raster bounds as `(min_x, min_y, width, height)`.
    fn data_bounds(&self) -> Option<(f64, f64, f64, f64)> {
        let raster = self.grid.as_ref()?;
        if raster.width() == 0 || raster.height() == 0 {
            return None;
        }
        let x = raster.x_interval();
        let y = raster.y_interval();
        if !x.is_valid() || !y.is_valid() {
            return None;
        }
        Some((x.min, y.min, x.max - x.min, y.max - y.min))
    }
}

/// Interpolated crossing of one cell edge with `level`.
fn edge_crossing(a: Corner, b: Corner, level: f64) -> Option<(f64, f64)> {
    let inside_a = a.2 >= level;
    let inside_b = b.2 >= level;
    if inside_a == inside_b {
        return None;
    }
    let dv = b.2 - a.2;
    let t = if dv.abs() > f64::EPSILON { ((level - a.2) / dv).clamp(0.0, 1.0) } else { 0.5 };
    Some((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t))
}

/// Marching-squares segments for one cell at `level`.
fn marching_squares(
    level: f64,
    c00: Corner,
    c10: Corner,
    c11: Corner,
    c01: Corner,
) -> Vec<((f64, f64), (f64, f64))> {
    let mut points: Vec<(f64, f64)> = Vec::with_capacity(4);
    if let Some(p) = edge_crossing(c00, c10, level) {
        points.push(p);
    }
    if let Some(p) = edge_crossing(c10, c11, level) {
        points.push(p);
    }
    if let Some(p) = edge_crossing(c11, c01, level) {
        points.push(p);
    }
    if let Some(p) = edge_crossing(c01, c00, level) {
        points.push(p);
    }
    match points.len() {
        2 => vec![(points[0], points[1])],
        4 => {
            let center = (c00.2 + c10.2 + c11.2 + c01.2) * 0.25;
            if center >= level {
                vec![(points[0], points[1]), (points[2], points[3])]
            } else {
                vec![(points[3], points[0]), (points[1], points[2])]
            }
        }
        _ => Vec::new(),
    }
}

impl PlotItem for ContourItem {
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
        self.data_bounds()
    }

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        let raster = self.grid.as_ref()?;
        let value = raster.sample(x, y)?;
        let prefix = if self.title.is_empty() { "value" } else { self.title.as_str() };
        Some(format!("{}: {}", prefix, format_number(value)))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            self.dirty.clear();
            return;
        }
        let Some(raster) = self.grid.as_ref() else {
            self.dirty.clear();
            return;
        };
        let (width, height) = (raster.width(), raster.height());
        if width < 2 || height < 2 {
            self.dirty.clear();
            return;
        }
        let x_int = raster.x_interval();
        let y_int = raster.y_interval();
        if !x_int.is_valid() || !y_int.is_valid() {
            self.dirty.clear();
            return;
        }
        let xs: Vec<f64> = (0..width)
            .map(|i| x_int.min + (x_int.max - x_int.min) * i as f64 / (width - 1) as f64)
            .collect();
        let ys: Vec<f64> = (0..height)
            .map(|j| y_int.min + (y_int.max - y_int.min) * j as f64 / (height - 1) as f64)
            .collect();
        for level in &self.levels {
            let level = *level;
            if !level.is_finite() {
                continue;
            }
            let mut label_drawn = false;
            for j in 0..height - 1 {
                for i in 0..width - 1 {
                    let (Some(v00), Some(v10), Some(v11), Some(v01)) = (
                        raster.value(i, j),
                        raster.value(i + 1, j),
                        raster.value(i + 1, j + 1),
                        raster.value(i, j + 1),
                    ) else {
                        continue;
                    };
                    if !v00.is_finite() || !v10.is_finite() || !v11.is_finite() || !v01.is_finite()
                    {
                        continue;
                    }
                    let c00 = (xs[i], ys[j], v00);
                    let c10 = (xs[i + 1], ys[j], v10);
                    let c11 = (xs[i + 1], ys[j + 1], v11);
                    let c01 = (xs[i], ys[j + 1], v01);
                    for (a, b) in marching_squares(level, c00, c10, c11, c01) {
                        let Some((p0, p1)) = mapper.clip_segment(a, b) else {
                            continue;
                        };
                        let start = to_core_point(p0);
                        let end = to_core_point(p1);
                        ctx.draw_line(start, end, self.line_width, self.color);
                        if self.labels && !label_drawn {
                            label_drawn = true;
                            let text = format_tick_label(level);
                            let mid = Point::from_f32((p0.0 + p1.0) * 0.5, (p0.1 + p1.1) * 0.5);
                            ctx.draw_text(&text, mid, 9.0, self.color);
                        }
                    }
                }
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for ContourItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContourItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("has_raster", &self.grid.is_some())
            .field("levels", &self.levels)
            .field("line_width", &self.line_width)
            .field("labels", &self.labels)
            .field("color", &self.color)
            .field("dirty", &self.dirty)
            .finish()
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
            Interval::new(0.0, 2.0),
            Interval::new(0.0, 2.0),
        )
    }

    fn grid() -> GridField {
        let mut values = Vec::new();
        for y in 0..5 {
            for x in 0..5 {
                let fx = x as f64 / 4.0;
                let fy = y as f64 / 4.0;
                values.push((fx * 6.0).sin() * (fy * 3.0).cos() * 5.0 + 5.0);
            }
        }
        GridField::new(5, 5, values, Interval::new(0.0, 2.0), Interval::new(0.0, 2.0))
            .expect("valid matrix")
    }

    #[test]
    fn contour_draws_iso_lines_for_configured_levels_and_labels() {
        let item = ContourItem::new("contour", grid())
            .with_levels(vec![2.5, 5.0, 7.5, f64::NAN])
            .with_labels(true)
            .with_line_width(2.0);
        assert_eq!(item.levels(), &[2.5, 5.0, 7.5]);
        assert!(item.has_raster());
        assert!(item.bounding_rect().is_some());
        assert_eq!(item.legend_label(), Some("contour"));
        assert!(item.tooltip(1.0, 1.0).is_some());
        assert!(item.grid_field().is_some());
        assert!(item.grid_field().expect("grid").as_matrix().is_some());
        let explicit = ContourItem::from_grid(
            "explicit",
            vec![0.0, 1.0, 2.0],
            vec![0.0, 1.0],
            vec![0.0, 1.0, 2.0, 1.0, 2.0, 3.0],
        )
        .expect("valid explicit grid");
        assert!(explicit.grid_field().expect("grid").as_explicit().is_some());

        // W9-12: the same GridField input feeds the spectrogram and the 2D histogram's grid.
        use crate::base::Bin2D;
        use crate::items::histogram2d::Histogram2DItem;
        use crate::items::spectrogram::SpectrogramItem;

        let spectrogram = SpectrogramItem::from_grid_field("spec", grid());
        assert!(spectrogram.has_raster());
        let mut settable = SpectrogramItem::empty("spec-set");
        settable.set_grid_field(Some(grid()));
        assert!(settable.has_raster());
        settable.set_grid_field(None);
        assert!(!settable.has_raster());

        let bins = Bin2D::from_points(
            2,
            2,
            Interval::new(0.0, 2.0),
            Interval::new(0.0, 2.0),
            &[(0.5, 0.5), (1.5, 1.5)],
        )
        .expect("valid bins");
        let histogram = Histogram2DItem::new("hist", bins);
        let shared = histogram.grid_field().expect("histogram exposes its grid");
        assert_eq!(shared.width(), 2);
        assert_eq!(shared.height(), 2);

        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        let lines = ctx.commands.iter().filter(|cmd| cmd.starts_with("line:")).count();
        let labels = ctx.commands.iter().filter(|cmd| cmd.starts_with("text:")).count();
        assert!(lines > 0, "expected contour line segments");
        assert_eq!(labels, 3, "one label per configured level");

        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        assert!(svg.to_svg_string().contains("<line"));
    }

    #[test]
    fn contour_without_levels_or_raster_draws_nothing() {
        let empty = ContourItem::empty("empty");
        assert!(!empty.has_raster());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(0.0, 0.0).is_none());
        let mut item = ContourItem::new("contour", grid());
        item.set_labels(false);
        item.set_color(Color::rgb(1, 2, 3));
        assert_eq!(item.color(), Color::rgb(1, 2, 3));
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
    }
}
