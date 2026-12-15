// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar grid item: concentric circles and radial spokes.

use rust_widgets::core::Color;

use crate::engine::mapper::to_core_point;
use crate::engine::types::ChartContext;

use super::item::PolarItem;
use super::layout::PolarLayout;

const CIRCLE_SEGMENTS: usize = 64;

/// Polar grid drawing concentric circles and radial spokes.
pub struct PolarGrid {
    title: String,
    visible: bool,
    radial_ticks: usize,
    angular_ticks: usize,
    color: Color,
    width: f32,
    show_circles: bool,
    show_spokes: bool,
    dirty: bool,
}

impl PolarGrid {
    /// Creates a grid with five radial ticks and twelve angular spokes.
    pub fn new() -> Self {
        Self {
            title: "PolarGrid".to_string(),
            visible: true,
            radial_ticks: 5,
            angular_ticks: 12,
            color: Color::rgb(180, 180, 180),
            width: 1.0,
            show_circles: true,
            show_spokes: true,
            dirty: true,
        }
    }

    /// Sets the item title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Sets the radial circle and angular spoke counts.
    pub fn with_ticks(mut self, radial_ticks: usize, angular_ticks: usize) -> Self {
        self.radial_ticks = radial_ticks;
        self.angular_ticks = angular_ticks;
        self
    }

    /// Sets the grid colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Sets the stroke width.
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = if width.is_finite() && width > 0.0 { width } else { 1.0 };
        self
    }

    /// Enables or disables circles and spokes separately.
    pub fn with_parts(mut self, circles: bool, spokes: bool) -> Self {
        self.show_circles = circles;
        self.show_spokes = spokes;
        self
    }

    /// The radial tick count.
    pub fn radial_ticks(&self) -> usize {
        self.radial_ticks
    }

    /// The angular tick count.
    pub fn angular_ticks(&self) -> usize {
        self.angular_ticks
    }

    /// Pixel radii of the concentric circles in `layout`.
    pub fn circle_radii(&self, layout: &PolarLayout) -> Vec<f32> {
        let radius_px = layout.radius_px();
        layout
            .radial_tick_values(self.radial_ticks)
            .into_iter()
            .filter_map(|value| layout.radial_fraction(value))
            .map(|fraction| (fraction * radius_px as f64) as f32)
            .filter(|radius| radius.is_finite() && *radius > 0.0)
            .collect()
    }

    /// Pixel endpoints `(center, outer)` of the radial spokes in `layout`.
    pub fn spokes(&self, layout: &PolarLayout) -> Vec<((f32, f32), (f32, f32))> {
        let center = layout.center();
        let mut spokes = Vec::new();
        for angle in layout.angular_tick_values(self.angular_ticks) {
            if let Some(end) = layout.map_fraction(1.0, angle) {
                spokes.push((center, end));
            }
        }
        spokes
    }
}

impl Default for PolarGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl PolarItem for PolarGrid {
    fn title(&self) -> &str {
        &self.title
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn draw(&self, layout: &PolarLayout, ctx: &mut dyn ChartContext) {
        let width = self.width.max(0.1);
        if self.show_circles {
            for value in layout.radial_tick_values(self.radial_ticks) {
                let Some(fraction) = layout.radial_fraction(value) else {
                    continue;
                };
                let mut points = Vec::with_capacity(CIRCLE_SEGMENTS + 1);
                let mut complete = true;
                for step in 0..=CIRCLE_SEGMENTS {
                    let angle = std::f64::consts::TAU * step as f64 / CIRCLE_SEGMENTS as f64;
                    match layout.map_fraction(fraction, angle) {
                        Some(pixel) => points.push(to_core_point(pixel)),
                        None => {
                            complete = false;
                            break;
                        }
                    }
                }
                if complete && points.len() >= 2 {
                    ctx.draw_path(&points, width, self.color);
                }
            }
        }
        if self.show_spokes {
            for (start, end) in self.spokes(layout) {
                ctx.draw_line(to_core_point(start), to_core_point(end), width, self.color);
            }
        }
    }

    fn dirty_notify(&self) -> bool {
        self.dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::Rect;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn layout() -> PolarLayout {
        PolarLayout::new(
            Rect::new(0, 0, 200, 200),
            0.0,
            Interval::new(0.0, 10.0),
            Interval::new(-PI, PI),
        )
    }

    #[test]
    fn grid_geometry_has_concentric_circles_and_spokes() {
        let grid = PolarGrid::new().with_ticks(4, 4);
        let layout = layout();
        let radii = grid.circle_radii(&layout);
        assert_eq!(radii.len(), 4);
        let expected = [25.0, 50.0, 75.0, 100.0];
        for (radius, want) in radii.iter().zip(expected) {
            assert!((radius - want).abs() < 1e-3, "{radius} vs {want}");
        }

        let spokes = grid.spokes(&layout);
        assert_eq!(spokes.len(), 4);
        for (start, _) in &spokes {
            assert_eq!(*start, (100.0, 100.0));
        }
        let ends: Vec<(f32, f32)> = spokes.iter().map(|(_, end)| *end).collect();
        let expected_ends = [(0.0, 100.0), (100.0, 200.0), (200.0, 100.0), (100.0, 0.0)];
        for ((x, y), (ex, ey)) in ends.iter().zip(expected_ends) {
            assert!((x - ex).abs() < 1e-3 && (y - ey).abs() < 1e-3, "({x},{y}) vs ({ex},{ey})");
        }

        let mut ctx = MemoryChartContext::default();
        grid.draw(&layout, &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("path:")).count(), 4);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("line:")).count(), 4);
    }

    #[test]
    fn grid_parts_toggle_and_degenerate_layout_are_safe() {
        let layout = layout();
        let no_circles = PolarGrid::new().with_ticks(2, 4).with_parts(false, true);
        let mut ctx = MemoryChartContext::default();
        no_circles.draw(&layout, &mut ctx);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("line:")).count(), 4);
        assert_eq!(ctx.commands.iter().filter(|c| c.starts_with("path:")).count(), 0);

        let empty = PolarLayout::new(
            Rect::new(0, 0, 10, 10),
            10.0,
            Interval::new(0.0, 1.0),
            Interval::new(-PI, PI),
        );
        let grid = PolarGrid::new().with_ticks(2, 4);
        let mut ctx = MemoryChartContext::default();
        grid.draw(&empty, &mut ctx);
        assert!(ctx.commands.is_empty());
        assert!(grid.circle_radii(&empty).is_empty());
        assert!(grid.spokes(&empty).is_empty());

        // A partial angular sweep still maps the expected spoke count.
        let partial = PolarLayout::new(
            Rect::new(0, 0, 200, 200),
            0.0,
            Interval::new(0.0, 10.0),
            Interval::new(0.0, FRAC_PI_2),
        );
        let grid = PolarGrid::new().with_ticks(1, 2).with_parts(false, true);
        let spokes = grid.spokes(&partial);
        assert_eq!(spokes.len(), 2);
    }
}
