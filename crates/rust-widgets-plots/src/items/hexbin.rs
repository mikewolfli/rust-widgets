// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Hexbin item: aggregates dense scatter points into hexagonal cells.

use super::util::{bounds_from_points, draw_filled_polygon, DirtyFlag};
use crate::base::{polygon_clip, ColorMap, ColorMapPreset};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;
use rust_widgets::core::Color;
use std::collections::BTreeMap;

pub struct HexbinItem {
    title: String,
    visible: bool,
    points: Vec<(f64, f64)>,
    columns: usize,
    color_map: Box<dyn ColorMap>,
    count_range: Option<(f64, f64)>,
    border_color: Option<Color>,
    dirty: DirtyFlag,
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
        }
    }
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }
    pub fn set_points(&mut self, points: Vec<(f64, f64)>) {
        self.points = points;
        self.dirty.mark();
    }
    pub fn set_columns(&mut self, columns: usize) {
        self.columns = columns.max(1);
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
    pub fn bin_counts(&self, mapper: &PointMapper) -> Vec<((i32, i32), usize)> {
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

fn hexagon(center: (f32, f32), radius: f32, origin: (f32, f32)) -> [(f32, f32); 6] {
    let mut points = [(0.0, 0.0); 6];
    for (index, point) in points.iter_mut().enumerate() {
        let angle = core::f32::consts::FRAC_PI_6 + core::f32::consts::FRAC_PI_3 * index as f32;
        *point = (
            origin.0 + center.0 + radius * angle.cos(),
            origin.1 + center.1 + radius * angle.sin(),
        );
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
        let counts = self.bin_counts(mapper);
        if counts.is_empty() {
            self.dirty.clear();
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
        for (axial, count) in counts {
            let center = axial_center(axial, radius);
            let hex = hexagon(center, radius * 0.96, origin);
            let polygon: Vec<(f64, f64)> =
                hex.iter().map(|(x, y)| (*x as f64, *y as f64)).collect();
            let clipped = polygon_clip(&polygon, bounds);
            if clipped.len() < 3 {
                continue;
            }
            let clipped_px: Vec<(f32, f32)> =
                clipped.into_iter().map(|(x, y)| (x as f32, y as f32)).collect();
            let t = ((count as f64 - low) / (high - low).max(f64::EPSILON)).clamp(0.0, 1.0);
            draw_filled_polygon(ctx, &clipped_px, self.color_map.color(t));
            if let Some(border) = self.border_color {
                let mut ring: Vec<rust_widgets::core::Point> =
                    clipped_px.iter().map(|p| to_core_point(*p)).collect();
                if let Some(first) = ring.first().copied() {
                    ring.push(first);
                }
                ctx.draw_path(&ring, 1.0, border);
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
