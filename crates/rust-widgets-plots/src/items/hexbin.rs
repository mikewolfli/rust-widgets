// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Hexbin item: aggregates dense scatter points into hexagonal cells.

use super::util::{bounds_from_points, draw_filled_polygon, DirtyFlag};
use crate::base::{polygon_clip, ColorMap, ColorMapPreset};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;
use rust_widgets::core::Color;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// Inputs that determine a bin count result: data revision, cell configuration and the
/// mapper state that affects where points land (canvas, source ranges and transform probes).
#[derive(Clone, Copy, PartialEq, Eq)]
struct BinCountKey {
    revision: u64,
    columns: usize,
    canvas: rust_widgets::core::Rect,
    x_min_bits: u64,
    x_max_bits: u64,
    y_min_bits: u64,
    y_max_bits: u64,
    x_probe_bits: Option<u32>,
    y_probe_bits: Option<u32>,
}

/// Cached bin counts and the key they were computed for.
struct BinCountCache {
    key: BinCountKey,
    counts: Vec<((i32, i32), usize)>,
}

/// Unit hexagon vertex offsets for one cell size.
#[derive(Clone, Copy)]
struct HexTemplate {
    radius_bits: u32,
    offsets: [(f32, f32); 6],
}

pub struct HexbinItem {
    title: String,
    visible: bool,
    points: Vec<(f64, f64)>,
    columns: usize,
    color_map: Box<dyn ColorMap>,
    count_range: Option<(f64, f64)>,
    border_color: Option<Color>,
    dirty: DirtyFlag,
    /// Bumped whenever the points or column count change.
    data_revision: u64,
    /// Cached bin counts, rebuilt only when the key changes.
    bin_counts_cache: RefCell<Option<BinCountCache>>,
    /// Cached unit hexagon offsets, rebuilt only when the cell radius changes.
    hex_template: RefCell<Option<HexTemplate>>,
}

impl HexbinItem {
    pub fn new(title: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            points,
            columns: 16,
            color_map: Box::new(ColorMapPreset::Viridis.linear()),
            count_range: None,
            border_color: None,
            dirty: DirtyFlag::new(),
            data_revision: 0,
            bin_counts_cache: RefCell::new(None),
            hex_template: RefCell::new(None),
        }
    }
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }
    pub fn set_points(&mut self, points: Vec<(f64, f64)>) {
        self.points = points;
        self.invalidate_cache();
        self.dirty.mark();
    }
    pub fn set_columns(&mut self, columns: usize) {
        self.columns = columns.max(1);
        self.invalidate_cache();
        self.dirty.mark();
    }
    pub fn with_columns(mut self, columns: usize) -> Self {
        self.set_columns(columns);
        self
    }
    pub fn set_color_map(&mut self, map: Box<dyn ColorMap>) {
        self.color_map = map;
        self.dirty.mark();
    }
    pub fn with_color_map(mut self, map: Box<dyn ColorMap>) -> Self {
        self.set_color_map(map);
        self
    }
    pub fn set_count_range(&mut self, range: Option<(f64, f64)>) {
        self.count_range = range
            .and_then(|(lo, hi)| (lo.is_finite() && hi.is_finite() && hi > lo).then_some((lo, hi)));
        self.dirty.mark();
    }
    pub fn with_count_range(mut self, range: (f64, f64)) -> Self {
        self.set_count_range(Some(range));
        self
    }
    pub fn set_border_color(&mut self, color: Option<Color>) {
        self.border_color = color;
        self.dirty.mark();
    }
    pub fn with_border_color(mut self, color: Option<Color>) -> Self {
        self.set_border_color(color);
        self
    }
    pub fn cell_radius(&self, mapper: &PointMapper) -> f32 {
        let width = mapper.canvas().width as f32;
        if width <= 0.0 {
            return 0.0;
        }
        (width / (self.columns.max(1) as f32 * 3.0_f32.sqrt())).max(1.0)
    }
    /// Advances the data revision so cached bin counts are rebuilt on the next read.
    fn invalidate_cache(&mut self) {
        self.data_revision = self.data_revision.wrapping_add(1);
    }

    /// Builds the cache key from the data revision, column count and mapper state.
    fn bin_count_key(&self, mapper: &PointMapper) -> BinCountKey {
        let x = mapper.x_source();
        let y = mapper.y_source();
        let x_mid = if x.min.is_finite() && x.max.is_finite() {
            Some(x.min + (x.max - x.min) * 0.5)
        } else {
            None
        };
        let y_mid = if y.min.is_finite() && y.max.is_finite() {
            Some(y.min + (y.max - y.min) * 0.5)
        } else {
            None
        };
        BinCountKey {
            revision: self.data_revision,
            columns: self.columns.max(1),
            canvas: mapper.canvas(),
            x_min_bits: x.min.to_bits(),
            x_max_bits: x.max.to_bits(),
            y_min_bits: y.min.to_bits(),
            y_max_bits: y.max.to_bits(),
            x_probe_bits: x_mid.and_then(|value| mapper.map_x(value)).map(f32::to_bits),
            y_probe_bits: y_mid.and_then(|value| mapper.map_y(value)).map(f32::to_bits),
        }
    }

    /// Runs `f` with the cached bin counts for `mapper`, rebuilding only when the key changes.
    fn with_bin_counts<R>(
        &self,
        mapper: &PointMapper,
        f: impl FnOnce(&[((i32, i32), usize)]) -> R,
    ) -> R {
        let key = self.bin_count_key(mapper);
        {
            let cache = self.bin_counts_cache.borrow();
            if let Some(cached) = cache.as_ref() {
                if cached.key == key {
                    return f(&cached.counts);
                }
            }
        }
        let counts = self.compute_bin_counts(mapper);
        let result = f(&counts);
        *self.bin_counts_cache.borrow_mut() = Some(BinCountCache { key, counts });
        result
    }

    /// Recomputes the histogram of axial bin counts for `mapper`.
    fn compute_bin_counts(&self, mapper: &PointMapper) -> Vec<((i32, i32), usize)> {
        let radius = self.cell_radius(mapper);
        if radius <= 0.0 {
            return Vec::new();
        }
        let canvas = mapper.canvas();
        let mut counts: BTreeMap<(i32, i32), usize> = BTreeMap::new();
        for &(x, y) in &self.points {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let Some((px, py)) = mapper.map(x, y) else { continue };
            let cell = pixel_to_axial(px - canvas.x as f32, py - canvas.y as f32, radius);
            *counts.entry(cell).or_insert(0) += 1;
        }
        counts.into_iter().collect()
    }

    /// Returns the unit hexagon offsets for `radius`, reusing the cached template when
    /// the cell size has not changed.
    fn hex_offsets(&self, radius: f32) -> [(f32, f32); 6] {
        let key = radius.to_bits();
        let cached = {
            let borrow = self.hex_template.borrow();
            borrow
                .as_ref()
                .filter(|template| template.radius_bits == key)
                .map(|template| template.offsets)
        };
        if let Some(offsets) = cached {
            return offsets;
        }
        let offsets = unit_hexagon(radius);
        *self.hex_template.borrow_mut() = Some(HexTemplate { radius_bits: key, offsets });
        offsets
    }

    pub fn bin_counts(&self, mapper: &PointMapper) -> Vec<((i32, i32), usize)> {
        self.with_bin_counts(mapper, |counts| counts.to_vec())
    }
}

fn pixel_to_axial(px: f32, py: f32, radius: f32) -> (i32, i32) {
    let q = (3.0_f32.sqrt() / 3.0 * px - py / 3.0) / radius;
    let r = (2.0 / 3.0 * py) / radius;
    let x = q;
    let z = r;
    let y = -x - z;
    let (rx, ry, rz) = (x.round(), y.round(), z.round());
    let (dx, dy, dz) = ((rx - x).abs(), (ry - y).abs(), (rz - z).abs());
    if dx > dy && dx > dz {
        ((-ry - rz) as i32, rz as i32)
    } else if dz > dy && dz > dx {
        (rx as i32, (-rx - ry) as i32)
    } else {
        (rx as i32, rz as i32)
    }
}

fn axial_center(axial: (i32, i32), radius: f32) -> (f32, f32) {
    let (q, r) = (axial.0 as f32, axial.1 as f32);
    (radius * 3.0_f32.sqrt() * (q + r / 2.0), radius * 1.5 * r)
}

fn unit_hexagon(radius: f32) -> [(f32, f32); 6] {
    let mut points = [(0.0, 0.0); 6];
    for (index, point) in points.iter_mut().enumerate() {
        let angle = core::f32::consts::FRAC_PI_6 + core::f32::consts::FRAC_PI_3 * index as f32;
        *point = (radius * angle.cos(), radius * angle.sin());
    }
    points
}

impl PlotItem for HexbinItem {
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
        bounds_from_points(&self.points)
    }
    fn legend_label(&self) -> Option<&str> {
        (!self.title.is_empty()).then_some(self.title.as_str())
    }
    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let canvas = mapper.canvas();
        let radius = self.cell_radius(mapper);
        if radius <= 0.0 || canvas.width == 0 || canvas.height == 0 {
            self.dirty.clear();
            return;
        }
        self.with_bin_counts(mapper, |counts| {
            if counts.is_empty() {
                return;
            }
            let max_count = counts.iter().map(|(_, c)| *c as f64).fold(0.0_f64, f64::max);
            let (low, high) = self.count_range.unwrap_or((0.0, max_count.max(1.0)));
            let bounds = (
                canvas.x as f64,
                canvas.y as f64,
                (canvas.x + canvas.width as i32) as f64,
                (canvas.y + canvas.height as i32) as f64,
            );
            let origin = (canvas.x as f32, canvas.y as f32);
            let offsets = self.hex_offsets(radius * 0.96);
            let mut clipped_px: Vec<(f32, f32)> = Vec::with_capacity(8);
            let mut ring: Vec<rust_widgets::core::Point> = Vec::with_capacity(9);
            for &(axial, count) in counts {
                let center = axial_center(axial, radius);
                let mut polygon = [(0.0_f64, 0.0_f64); 6];
                for (slot, (dx, dy)) in polygon.iter_mut().zip(offsets.iter()) {
                    *slot =
                        ((origin.0 + center.0 + *dx) as f64, (origin.1 + center.1 + *dy) as f64);
                }
                let clipped = polygon_clip(&polygon, bounds);
                if clipped.len() < 3 {
                    continue;
                }
                clipped_px.clear();
                clipped_px.extend(clipped.into_iter().map(|(x, y)| (x as f32, y as f32)));
                let t = ((count as f64 - low) / (high - low).max(f64::EPSILON)).clamp(0.0, 1.0);
                draw_filled_polygon(ctx, &clipped_px, self.color_map.color(t));
                if let Some(border) = self.border_color {
                    ring.clear();
                    ring.extend(clipped_px.iter().map(|p| to_core_point(*p)));
                    if let Some(first) = ring.first().copied() {
                        ring.push(first);
                    }
                    ctx.draw_path(&ring, 1.0, border);
                }
            }
        });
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
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn hexbin_counts_points_and_draws_polygons() {
        let points = vec![(1.0, 1.0), (1.2, 1.1), (2.0, 2.0), (8.0, 8.0), (f64::NAN, 1.0)];
        let item =
            HexbinItem::new("hex", points).with_columns(8).with_border_color(Some(Color::BLACK));
        assert_eq!(item.points().len(), 5);
        let counts = item.bin_counts(&mapper());
        assert_eq!(counts.iter().map(|(_, c)| *c).sum::<usize>(), 4);
        assert!(counts.iter().any(|(_, c)| *c >= 2));
        assert_eq!(item.bounding_rect().unwrap().2, 7.0);
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().filter(|c| c.starts_with("polygon:")).count() >= 3);
        assert!(ctx.commands.iter().any(|c| c.starts_with("path:")));
        assert!(!item.dirty_notify());
    }

    #[test]
    fn hexbin_degenerate_inputs() {
        let empty = HexbinItem::new("empty", Vec::new());
        assert!(empty.bin_counts(&mapper()).is_empty());
        let mut ctx = MemoryChartContext::default();
        empty.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.is_empty());
        let mut item = HexbinItem::new("one", vec![(1.0, 1.0)]);
        item.set_columns(0);
        assert_eq!(item.columns, 1);
        item.set_count_range(Some((5.0, 5.0)));
        assert_eq!(item.count_range, None);
        item.set_points(vec![(2.0, 2.0)]);
        item.set_visible(false);
        assert!(!item.is_visible());
        let zero = PointMapper::new(
            Rect::new(0, 0, 0, 0),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        );
        assert_eq!(item.cell_radius(&zero), 0.0);
    }
}
