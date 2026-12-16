// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Spectrogram item: raster data drawn as a colour-mapped image or as contour
//! lines, reusing [`RasterData`] and [`ColorMap`] from the base layer.

use rust_widgets::core::Color;

use crate::base::{ColorMap, ColorMapPreset, GridField, Interval, RasterData};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{format_number, pixel_rect, DirtyFlag};

/// Rendering mode of a [`SpectrogramItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpectrogramMode {
    /// Draw one colour-mapped rectangle per raster cell.
    #[default]
    Image,
    /// Draw iso-value contour polylines.
    Contours,
    /// Draw the image and overlay contour lines.
    Both,
}

/// A 2D spectrogram backed by any [`RasterData`] implementation.
pub struct SpectrogramItem {
    title: String,
    visible: bool,
    raster: Option<Box<dyn RasterData>>,
    color_map: Box<dyn ColorMap>,
    mode: SpectrogramMode,
    value_range: Option<(f64, f64)>,
    contour_levels: Vec<f64>,
    automatic_contours: usize,
    contour_color: Color,
    contour_width: f32,
    dirty: DirtyFlag,
}

impl SpectrogramItem {
    /// Creates a spectrogram over `field` using the viridis colour map.
    pub fn new(title: impl Into<String>, field: impl Into<GridField>) -> Self {
        Self::from_grid_field(title, field.into())
    }

    /// Creates a spectrogram without raster data.
    pub fn empty(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            raster: None,
            color_map: Box::new(ColorMapPreset::Viridis.linear()),
            mode: SpectrogramMode::Image,
            value_range: None,
            contour_levels: Vec::new(),
            automatic_contours: 5,
            contour_color: Color::rgb(20, 20, 20),
            contour_width: 1.0,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates a spectrogram from the shared [`GridField`] input.
    pub fn from_grid_field(title: impl Into<String>, field: GridField) -> Self {
        let mut item = Self::empty(title);
        item.raster = Some(field.into_raster());
        item
    }

    /// Creates a spectrogram from a dense matrix raster.
    pub fn from_matrix(
        title: impl Into<String>,
        rows: usize,
        columns: usize,
        values: Vec<f64>,
        x_interval: Interval,
        y_interval: Interval,
    ) -> Option<Self> {
        let field = GridField::new(rows, columns, values, x_interval, y_interval)?;
        Some(Self::from_grid_field(title, field))
    }

    /// Creates a spectrogram from explicit grid coordinates and values.
    pub fn from_grid(
        title: impl Into<String>,
        x: Vec<f64>,
        y: Vec<f64>,
        values: Vec<f64>,
    ) -> Option<Self> {
        let field = GridField::from_coords(x, y, values)?;
        Some(Self::from_grid_field(title, field))
    }

    /// Replaces or clears the raster data.
    pub fn set_raster(&mut self, raster: Option<Box<dyn RasterData>>) {
        self.raster = raster;
        self.dirty.mark();
    }

    /// Replaces or clears the raster through the shared [`GridField`] input.
    pub fn set_grid_field(&mut self, field: Option<GridField>) {
        self.set_raster(field.map(GridField::into_raster));
    }

    /// Whether raster data is present.
    pub fn has_raster(&self) -> bool {
        self.raster.is_some()
    }

    /// Borrowed raster data, if present.
    pub(crate) fn raster_ref(&self) -> Option<&dyn RasterData> {
        self.raster.as_deref()
    }

    /// Sets the colour map.
    pub fn set_color_map(&mut self, color_map: Box<dyn ColorMap>) {
        self.color_map = color_map;
        self.dirty.mark();
    }

    /// Builder helper for the colour map.
    pub fn with_color_map(mut self, color_map: Box<dyn ColorMap>) -> Self {
        self.set_color_map(color_map);
        self
    }

    /// Sets a preset colour map.
    pub fn set_preset(&mut self, preset: ColorMapPreset) {
        self.color_map = Box::new(preset.linear());
        self.dirty.mark();
    }

    /// Sets the rendering mode.
    pub fn set_mode(&mut self, mode: SpectrogramMode) {
        self.mode = mode;
        self.dirty.mark();
    }

    /// Builder helper for the rendering mode.
    pub fn with_mode(mut self, mode: SpectrogramMode) -> Self {
        self.set_mode(mode);
        self
    }

    /// Overrides the value range used for colour normalisation and automatic levels.
    pub fn set_value_range(&mut self, range: Option<(f64, f64)>) {
        self.value_range = range.and_then(|(lo, hi)| {
            if lo.is_finite() && hi.is_finite() {
                Some(if lo <= hi { (lo, hi) } else { (hi, lo) })
            } else {
                None
            }
        });
        self.dirty.mark();
    }

    /// Sets explicit contour levels. An empty list restores automatic levels.
    pub fn set_contour_levels(&mut self, levels: Vec<f64>) {
        self.contour_levels = levels.into_iter().filter(|v| v.is_finite()).collect();
        self.dirty.mark();
    }

    /// Sets how many evenly spaced automatic contour levels to derive from the data.
    pub fn set_automatic_contours(&mut self, count: usize) {
        self.automatic_contours = count;
        self.dirty.mark();
    }

    /// Sets the contour line colour.
    pub fn set_contour_color(&mut self, color: Color) {
        self.contour_color = color;
        self.dirty.mark();
    }

    /// Sets the contour line width in pixels.
    pub fn set_contour_width(&mut self, width: f32) {
        self.contour_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    fn value_bounds(&self, raster: &dyn RasterData) -> Option<(f64, f64)> {
        if let Some((lo, hi)) = self.value_range {
            return Some((lo, hi));
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut any = false;
        for y in 0..raster.height() {
            for x in 0..raster.width() {
                if let Some(value) = raster.value(x, y).filter(|v| v.is_finite()) {
                    any = true;
                    lo = lo.min(value);
                    hi = hi.max(value);
                }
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

    fn resolved_levels(&self, bounds: Option<(f64, f64)>) -> Vec<f64> {
        if !self.contour_levels.is_empty() {
            return self.contour_levels.clone();
        }
        let Some((lo, hi)) = bounds else {
            return Vec::new();
        };
        let span = hi - lo;
        if !span.is_finite() || span <= 0.0 || self.automatic_contours == 0 {
            return Vec::new();
        }
        let count = self.automatic_contours;
        (1..=count).map(|i| lo + span * i as f64 / (count + 1) as f64).collect()
    }

    fn cell_bounds(
        raster: &dyn RasterData,
        x_int: Interval,
        y_int: Interval,
        xi: usize,
        yi: usize,
    ) -> Option<(f64, f64, f64, f64)> {
        let w = raster.width();
        let h = raster.height();
        if w == 0 || h == 0 {
            return None;
        }
        let cell_w = (x_int.max - x_int.min) / w as f64;
        let cell_h = (y_int.max - y_int.min) / h as f64;
        let x0 = x_int.min + cell_w * xi as f64;
        let y0 = y_int.min + cell_h * yi as f64;
        Some((x0, y0, x0 + cell_w, y0 + cell_h))
    }

    fn draw_image(
        &self,
        raster: &dyn RasterData,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let x_int = raster.x_interval();
        let y_int = raster.y_interval();
        if !x_int.is_valid() || !y_int.is_valid() {
            return;
        }
        let Some(bounds) = self.value_bounds(raster) else {
            return;
        };
        let canvas = mapper.canvas();
        let w = raster.width();
        let h = raster.height();
        if w == 0 || h == 0 {
            return;
        }
        for yi in 0..h {
            for xi in 0..w {
                let Some(value) = raster.value(xi, yi).filter(|v| v.is_finite()) else {
                    continue;
                };
                let Some((x0, y0, x1, y1)) = Self::cell_bounds(raster, x_int, y_int, xi, yi) else {
                    continue;
                };
                let Some(a) = mapper.map(x0, y0) else { continue };
                let Some(b) = mapper.map(x1, y1) else { continue };
                let Some(rect) = pixel_rect(canvas, a.0, a.1, b.0, b.1) else {
                    continue;
                };
                let color = self.color_map.color(Self::normalized(value, Some(bounds)));
                ctx.draw_rect(rect, color);
            }
        }
    }

    fn draw_contours(
        &self,
        raster: &dyn RasterData,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        let w = raster.width();
        let h = raster.height();
        if w < 2 || h < 2 {
            return;
        }
        let x_int = raster.x_interval();
        let y_int = raster.y_interval();
        if !x_int.is_valid() || !y_int.is_valid() {
            return;
        }
        let bounds = self.value_bounds(raster);
        let levels = self.resolved_levels(bounds);
        if levels.is_empty() {
            return;
        }
        let xs: Vec<f64> = (0..w)
            .map(|i| x_int.min + (x_int.max - x_int.min) * i as f64 / (w - 1) as f64)
            .collect();
        let ys: Vec<f64> = (0..h)
            .map(|j| y_int.min + (y_int.max - y_int.min) * j as f64 / (h - 1) as f64)
            .collect();
        for level in levels {
            for j in 0..h - 1 {
                for i in 0..w - 1 {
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
                        if let Some((p0, p1)) = mapper.clip_segment(a, b) {
                            ctx.draw_line(
                                to_core_point(p0),
                                to_core_point(p1),
                                self.contour_width,
                                self.contour_color,
                            );
                        }
                    }
                }
            }
        }
    }
}

type Corner = (f64, f64, f64);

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

impl PlotItem for SpectrogramItem {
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
        let raster = self.raster.as_deref()?;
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

    fn legend_label(&self) -> Option<&str> {
        if self.title.is_empty() {
            None
        } else {
            Some(&self.title)
        }
    }

    fn tooltip(&self, x: f64, y: f64) -> Option<String> {
        let raster = self.raster.as_deref()?;
        let value = raster.sample(x, y)?;
        let prefix = if self.title.is_empty() { "value" } else { self.title.as_str() };
        Some(format!("{}: {}", prefix, format_number(value)))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        if let Some(raster) = self.raster.as_deref() {
            match self.mode {
                SpectrogramMode::Image => self.draw_image(raster, mapper, ctx),
                SpectrogramMode::Contours => self.draw_contours(raster, mapper, ctx),
                SpectrogramMode::Both => {
                    self.draw_image(raster, mapper, ctx);
                    self.draw_contours(raster, mapper, ctx);
                }
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for SpectrogramItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpectrogramItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("has_raster", &self.raster.is_some())
            .field("mode", &self.mode)
            .field("value_range", &self.value_range)
            .field("contour_levels", &self.contour_levels)
            .field("automatic_contours", &self.automatic_contours)
            .field("contour_color", &self.contour_color)
            .field("contour_width", &self.contour_width)
            .field("dirty", &self.dirty)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::RgbColorMap;
    use crate::engine::svg::{MemoryChartContext, SvgChartContext};
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 2.0),
            Interval::new(0.0, 2.0),
        )
    }

    fn commands(item: &SpectrogramItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    fn two_by_two(values: Vec<f64>) -> SpectrogramItem {
        SpectrogramItem::from_matrix(
            "spec",
            2,
            2,
            values,
            Interval::new(0.0, 2.0),
            Interval::new(0.0, 2.0),
        )
        .expect("valid matrix")
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = SpectrogramItem::empty("empty");
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(1.0, 1.0).is_none());

        let single = SpectrogramItem::from_matrix(
            "single",
            1,
            1,
            vec![4.0],
            Interval::new(0.0, 1.0),
            Interval::new(0.0, 1.0),
        )
        .expect("valid single cell");
        assert_eq!(commands(&single).len(), 1);
        assert!(single.bounding_rect().is_some());
        assert_eq!(single.tooltip(0.5, 0.5).as_deref(), Some("single: 4"));

        let out = SpectrogramItem::from_matrix(
            "out",
            2,
            2,
            vec![0.0, 1.0, 2.0, 3.0],
            Interval::new(100.0, 102.0),
            Interval::new(100.0, 102.0),
        )
        .expect("valid matrix");
        assert!(commands(&out).is_empty());
        let contours = out.clone_mode(SpectrogramMode::Contours);
        assert!(commands(&contours).is_empty());
    }

    #[test]
    fn image_colour_mapping_uses_color_map() {
        let item = two_by_two(vec![0.0, 1.0, 2.0, 3.0]).with_color_map(Box::new(RgbColorMap::new(
            Color::rgb(0, 0, 0),
            Color::rgb(255, 255, 255),
        )));
        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let text = svg.to_svg_string();
        assert!(text.contains("#000000"), "{text}");
        assert!(text.contains("#FFFFFF"), "{text}");
        assert_eq!(commands(&item).len(), 4);
    }

    #[test]
    fn contour_mode_draws_iso_lines() {
        // Vertical gradient in x: row 0 = [0, 10], row 1 = [0, 10].
        let mut item = two_by_two(vec![0.0, 10.0, 0.0, 10.0]).with_mode(SpectrogramMode::Contours);
        item.set_automatic_contours(1);
        let cmds = commands(&item);
        assert_eq!(cmds.len(), 1, "one contour crossing at level 5: {cmds:?}");

        let mut explicit = item;
        explicit.set_contour_levels(vec![2.5, 5.0, 7.5]);
        assert_eq!(commands(&explicit).len(), 3);
        explicit.set_contour_color(Color::rgb(1, 2, 3));
        explicit.set_contour_width(2.0);
        explicit.set_automatic_contours(3);
        explicit.set_contour_levels(Vec::new());
        assert!(commands(&explicit).len() >= 2);

        let mut both = two_by_two(vec![0.0, 10.0, 0.0, 10.0]).with_mode(SpectrogramMode::Both);
        both.set_automatic_contours(1);
        let both_cmds = commands(&both);
        assert!(both_cmds.iter().filter(|c| c.starts_with("rect:")).count() == 4);
        assert!(both_cmds.iter().filter(|c| c.starts_with("line:")).count() == 1);
    }

    #[test]
    fn constructors_range_and_visibility() {
        let grid = SpectrogramItem::from_grid(
            "grid",
            vec![0.0, 1.0],
            vec![0.0, 1.0],
            vec![1.0, 2.0, 3.0, 4.0],
        )
        .expect("valid grid");
        assert!(grid.has_raster());
        assert!(SpectrogramItem::from_grid("bad", vec![], vec![1.0], vec![1.0]).is_none());
        let mut item = two_by_two(vec![1.0, 2.0, 3.0, 4.0]);
        item.set_value_range(Some((4.0, 0.0)));
        item.set_preset(ColorMapPreset::Plasma);
        item.set_visible(false);
        assert!(commands(&item).is_empty());
        item.set_visible(true);
        assert_eq!(item.legend_label(), Some("spec"));
        item.set_raster(None);
        assert!(!item.has_raster());
    }

    impl SpectrogramItem {
        fn clone_mode(&self, mode: SpectrogramMode) -> Self {
            let mut item = SpectrogramItem::from_matrix(
                "out",
                2,
                2,
                vec![0.0, 1.0, 2.0, 3.0],
                Interval::new(100.0, 102.0),
                Interval::new(100.0, 102.0),
            )
            .expect("valid matrix");
            item.set_mode(mode);
            item
        }
    }
}
