// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Spectrogram item: raster data drawn as a colour-mapped image or as contour
//! lines, reusing [`RasterData`] and [`ColorMap`] from the base layer.

use std::cell::RefCell;

use rust_widgets::core::Color;

use crate::base::{ColorMap, ColorMapPreset, GridField, Interval, RasterData};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{format_number, pixel_rect, with_alpha, DirtyFlag};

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

/// Cached contour grid coordinates, levels and data-space iso segments.
#[derive(Default)]
struct SpectrogramCache {
    revision: Option<u64>,
    xs: Vec<f64>,
    ys: Vec<f64>,
    levels: Vec<f64>,
    segments: Vec<((f64, f64), (f64, f64))>,
    segment_levels: Vec<usize>,
    #[cfg(test)]
    rebuilds: usize,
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
    contour_colors: Vec<Color>,
    contour_width: f32,
    raster_alpha: f32,
    dirty: DirtyFlag,
    /// Bumped by every setter whose output reaches the draw paths.
    revision: u64,
    cache: RefCell<SpectrogramCache>,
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
            contour_colors: Vec::new(),
            contour_width: 1.0,
            raster_alpha: 1.0,
            dirty: DirtyFlag::new(),
            revision: 0,
            cache: RefCell::new(SpectrogramCache::default()),
        }
    }

    /// Marks the item dirty and advances the cache revision.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.dirty.mark();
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
        self.touch();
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
        self.touch();
    }

    /// Builder helper for the colour map.
    pub fn with_color_map(mut self, color_map: Box<dyn ColorMap>) -> Self {
        self.set_color_map(color_map);
        self
    }

    /// Sets a preset colour map.
    pub fn set_preset(&mut self, preset: ColorMapPreset) {
        self.color_map = Box::new(preset.linear());
        self.touch();
    }

    /// Sets the rendering mode.
    pub fn set_mode(&mut self, mode: SpectrogramMode) {
        self.mode = mode;
        self.touch();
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
        self.touch();
    }

    /// Sets explicit contour levels. An empty list restores automatic levels.
    pub fn set_contour_levels(&mut self, levels: Vec<f64>) {
        self.contour_levels = levels.into_iter().filter(|v| v.is_finite()).collect();
        self.touch();
    }

    /// Sets how many evenly spaced automatic contour levels to derive from the data.
    pub fn set_automatic_contours(&mut self, count: usize) {
        self.automatic_contours = count;
        self.touch();
    }

    /// Sets the contour line colour.
    pub fn set_contour_color(&mut self, color: Color) {
        self.contour_color = color;
        self.touch();
    }

    /// Sets per-level contour colours, cycling by level index.
    ///
    /// An empty list falls back to [`Self::contour_color`].
    pub fn set_contour_colors(&mut self, colors: Vec<Color>) {
        self.contour_colors = colors;
        self.touch();
    }

    /// Per-level contour colours.
    pub fn contour_colors(&self) -> &[Color] {
        &self.contour_colors
    }

    /// Sets the contour line width in pixels.
    pub fn set_contour_width(&mut self, width: f32) {
        self.contour_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.touch();
    }

    /// Sets the raster layer alpha in `0.0..=1.0` (non-finite values restore `1.0`).
    pub fn set_raster_alpha(&mut self, alpha: f32) {
        self.raster_alpha = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 1.0 };
        self.touch();
    }

    /// The raster layer alpha.
    pub fn raster_alpha(&self) -> f32 {
        self.raster_alpha
    }

    fn level_color(&self, level_index: usize) -> Color {
        if self.contour_colors.is_empty() {
            self.contour_color
        } else {
            self.contour_colors[level_index % self.contour_colors.len()]
        }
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
                let base = self.color_map.color(Self::normalized(value, Some(bounds)));
                let alpha = (base.a as f32 * self.raster_alpha).round().clamp(0.0, 255.0) as u8;
                ctx.draw_rect(rect, with_alpha(base, alpha));
            }
        }
    }

    /// Rebuilds the cached contour coordinates, levels and segments when the revision changed.
    fn refresh_contour_cache(&self, raster: &dyn RasterData) {
        {
            let cache = self.cache.borrow();
            if cache.revision == Some(self.revision) {
                return;
            }
        }
        let w = raster.width();
        let h = raster.height();
        let x_int = raster.x_interval();
        let y_int = raster.y_interval();
        let mut guard = self.cache.borrow_mut();
        guard.xs.clear();
        guard.ys.clear();
        guard.levels.clear();
        guard.segments.clear();
        guard.segment_levels.clear();
        if w >= 2 && h >= 2 && x_int.is_valid() && y_int.is_valid() {
            guard.xs.extend(
                (0..w).map(|i| x_int.min + (x_int.max - x_int.min) * i as f64 / (w - 1) as f64),
            );
            guard.ys.extend(
                (0..h).map(|j| y_int.min + (y_int.max - y_int.min) * j as f64 / (h - 1) as f64),
            );
            let bounds = self.value_bounds(raster);
            guard.levels.extend(self.resolved_levels(bounds));
            let mut segments = Vec::new();
            let mut segment_levels = Vec::new();
            for level_index in 0..guard.levels.len() {
                let level = guard.levels[level_index];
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
                        if !v00.is_finite()
                            || !v10.is_finite()
                            || !v11.is_finite()
                            || !v01.is_finite()
                        {
                            continue;
                        }
                        let c00 = (guard.xs[i], guard.ys[j], v00);
                        let c10 = (guard.xs[i + 1], guard.ys[j], v10);
                        let c11 = (guard.xs[i + 1], guard.ys[j + 1], v11);
                        let c01 = (guard.xs[i], guard.ys[j + 1], v01);
                        let produced = marching_squares(level, c00, c10, c11, c01);
                        segment_levels
                            .extend(std::iter::repeat_n(level_index, produced.len()));
                        segments.extend(produced);
                    }
                }
            }
            guard.segments = segments;
            guard.segment_levels = segment_levels;
        }
        guard.revision = Some(self.revision);
        #[cfg(test)]
        {
            guard.rebuilds += 1;
        }
    }

    fn draw_contours(
        &self,
        raster: &dyn RasterData,
        mapper: &PointMapper,
        ctx: &mut dyn ChartContext,
    ) {
        self.refresh_contour_cache(raster);
        let guard = self.cache.borrow();
        for (index, &(a, b)) in guard.segments.iter().enumerate() {
            if let Some((p0, p1)) = mapper.clip_segment(a, b) {
                let level_index = guard.segment_levels.get(index).copied().unwrap_or(0);
                ctx.draw_line(
                    to_core_point(p0),
                    to_core_point(p1),
                    self.contour_width,
                    self.level_color(level_index),
                );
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
        self.touch();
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
            .field("contour_colors", &self.contour_colors)
            .field("contour_width", &self.contour_width)
            .field("raster_alpha", &self.raster_alpha)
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
    fn contour_cache_reuses_geometry_and_invalidates_on_setters() {
        let mut item = two_by_two(vec![0.0, 10.0, 0.0, 10.0]).with_mode(SpectrogramMode::Contours);
        item.set_automatic_contours(1);
        let first = commands(&item);
        assert_eq!(item.cache.borrow().rebuilds, 1);
        assert_eq!(item.cache.borrow().xs.len(), 2);
        assert_eq!(item.cache.borrow().levels.len(), 1);
        let second = commands(&item);
        assert_eq!(first, second);
        assert_eq!(item.cache.borrow().rebuilds, 1, "unchanged redraw reuses contours");

        item.set_contour_levels(vec![2.5, 5.0, 7.5]);
        let third = commands(&item);
        assert_eq!(item.cache.borrow().rebuilds, 2);
        assert_eq!(third.len(), 3);
        assert_eq!(item.cache.borrow().levels.len(), 3);

        item.set_contour_width(2.0);
        let fourth = commands(&item);
        assert_eq!(item.cache.borrow().rebuilds, 3);
        assert!(
            fourth.iter().all(|command| command.starts_with("line:") && command.ends_with(":2")),
            "{fourth:?}"
        );

        item.set_mode(SpectrogramMode::Image);
        let _ = commands(&item);
        assert_eq!(item.cache.borrow().rebuilds, 3, "image mode does not touch contour cache");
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

    #[test]
    fn contour_colors_cycle_by_level_and_fallback() {
        use crate::engine::svg::SvgChartContext;

        let mut item = two_by_two(vec![0.0, 10.0, 0.0, 10.0])
            .with_mode(SpectrogramMode::Contours);
        item.set_contour_levels(vec![2.5, 5.0, 7.5]);
        assert!(item.contour_colors().is_empty());
        item.set_contour_color(Color::rgb(10, 20, 30));
        let mut fallback = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut fallback);
        let fallback_text = fallback.to_svg_string();
        assert_eq!(fallback_text.matches("stroke=\"#0A141E\"").count(), 3);

        item.set_contour_colors(vec![Color::rgb(255, 0, 0), Color::rgb(0, 255, 0)]);
        assert_eq!(item.contour_colors().len(), 2);
        let mut svg = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut svg);
        let text = svg.to_svg_string();
        assert_eq!(text.matches("stroke=\"#FF0000\"").count(), 2, "levels 0 and 2 use colour 0");
        assert_eq!(text.matches("stroke=\"#00FF00\"").count(), 1, "level 1 uses colour 1");
        assert!(!text.contains("#0A141E"), "per-level colours replace the fallback");
    }

    #[test]
    fn raster_alpha_scales_rect_opacity_and_clamps() {
        use crate::engine::svg::SvgChartContext;

        let item = two_by_two(vec![0.0, 1.0, 2.0, 3.0]);
        assert_eq!(item.raster_alpha(), 1.0);
        let mut opaque = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut opaque);
        assert!(opaque.to_svg_string().contains("fill-opacity=\"1.000\""));

        let mut item = item;
        item.set_raster_alpha(0.5);
        assert_eq!(item.raster_alpha(), 0.5);
        let mut half = SvgChartContext::new(100, 100);
        item.draw(&mapper(), &mut half);
        assert!(half.to_svg_string().contains("fill-opacity=\"0.502\""));

        item.set_raster_alpha(2.0);
        assert_eq!(item.raster_alpha(), 1.0);
        item.set_raster_alpha(-1.0);
        assert_eq!(item.raster_alpha(), 0.0);
        item.set_raster_alpha(f32::NAN);
        assert_eq!(item.raster_alpha(), 1.0);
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
