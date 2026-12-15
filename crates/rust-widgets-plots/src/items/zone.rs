// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Zone item highlighting an x and/or y interval band.

use rust_widgets::core::Color;

use crate::base::Interval;
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{
    data_x_interval, data_y_interval, draw_closed_polyline, draw_filled_polygon, format_number,
    DirtyFlag,
};

/// A zone item that fills a data-space rectangle defined by optional x and y intervals.
///
/// A missing interval extends to the visible mapper canvas on that axis, so setting only
/// the x interval paints a full-height vertical band and setting only the y interval paints
/// a full-width horizontal band.
pub struct ZoneItem {
    title: String,
    visible: bool,
    x_interval: Option<Interval>,
    y_interval: Option<Interval>,
    color: Color,
    border_color: Option<Color>,
    border_width: f32,
    dirty: DirtyFlag,
}

impl ZoneItem {
    /// Creates a zone with optional x and y intervals.
    pub fn new(
        title: impl Into<String>,
        x_interval: Option<Interval>,
        y_interval: Option<Interval>,
    ) -> Self {
        Self {
            title: title.into(),
            visible: true,
            x_interval,
            y_interval,
            color: Color::rgba(255, 196, 0, 64),
            border_color: Some(Color::rgba(180, 130, 0, 220)),
            border_width: 1.0,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates a vertical band spanning an x interval over the full canvas height.
    pub fn vertical(title: impl Into<String>, x_interval: Interval) -> Self {
        Self::new(title, Some(x_interval), None)
    }

    /// Creates a horizontal band spanning a y interval over the full canvas width.
    pub fn horizontal(title: impl Into<String>, y_interval: Interval) -> Self {
        Self::new(title, None, Some(y_interval))
    }

    /// Creates a rectangular zone from explicit x and y intervals.
    pub fn rectangle(title: impl Into<String>, x_interval: Interval, y_interval: Interval) -> Self {
        Self::new(title, Some(x_interval), Some(y_interval))
    }

    /// Sets or clears the x interval.
    pub fn set_x_interval(&mut self, interval: Option<Interval>) {
        self.x_interval = interval;
        self.dirty.mark();
    }

    /// Sets or clears the y interval.
    pub fn set_y_interval(&mut self, interval: Option<Interval>) {
        self.y_interval = interval;
        self.dirty.mark();
    }

    /// The x interval, if set.
    pub fn x_interval(&self) -> Option<Interval> {
        self.x_interval
    }

    /// The y interval, if set.
    pub fn y_interval(&self) -> Option<Interval> {
        self.y_interval
    }

    /// Sets the fill colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Builder helper for the fill colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Sets or clears the border colour.
    pub fn set_border_color(&mut self, color: Option<Color>) {
        self.border_color = color;
        self.dirty.mark();
    }

    /// Sets the border width in pixels.
    pub fn set_border_width(&mut self, width: f32) {
        self.border_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }
}

impl PlotItem for ZoneItem {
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
        let x = self.x_interval.filter(Interval::is_valid)?;
        let y = self.y_interval.filter(Interval::is_valid)?;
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
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let x_interval = self.x_interval.filter(Interval::is_valid);
        let y_interval = self.y_interval.filter(Interval::is_valid);
        if x_interval.is_none() && y_interval.is_none() {
            return None;
        }
        if let Some(interval) = x_interval {
            if !interval.contains(x) {
                return None;
            }
        }
        if let Some(interval) = y_interval {
            if !interval.contains(y) {
                return None;
            }
        }
        let prefix = if self.title.is_empty() { "zone" } else { self.title.as_str() };
        Some(format!("{}: x={} y={}", prefix, format_number(x), format_number(y)))
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let x_explicit = self.x_interval.filter(Interval::is_valid);
        let y_explicit = self.y_interval.filter(Interval::is_valid);
        if x_explicit.is_none() && y_explicit.is_none() {
            return;
        }
        let Some(x) = x_explicit.or_else(|| data_x_interval(mapper)) else {
            return;
        };
        let Some(y) = y_explicit.or_else(|| data_y_interval(mapper)) else {
            return;
        };
        if x.min == x.max || y.min == y.max {
            if let Some(border) = self.border_color {
                let (a, b) = if x.min == x.max {
                    ((x.min, y.min), (x.min, y.max))
                } else {
                    ((x.min, y.min), (x.max, y.min))
                };
                if let Some((p0, p1)) = mapper.clip_segment(a, b) {
                    ctx.draw_line(to_core_point(p0), to_core_point(p1), self.border_width, border);
                }
            }
            return;
        }
        let polygon = [(x.min, y.min), (x.max, y.min), (x.max, y.max), (x.min, y.max)];
        let clipped = mapper.clip_polygon(&polygon);
        if clipped.len() >= 3 {
            draw_filled_polygon(ctx, &clipped, self.color);
        }
        if let Some(border) = self.border_color {
            if self.border_width > 0.0 && clipped.len() >= 2 {
                draw_closed_polyline(ctx, &clipped, self.border_width, border);
            }
        }
        self.dirty.clear();
    }

    fn dirty_notify(&self) -> bool {
        self.dirty.get()
    }
}

impl std::fmt::Debug for ZoneItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZoneItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("x_interval", &self.x_interval)
            .field("y_interval", &self.y_interval)
            .field("color", &self.color)
            .field("border_color", &self.border_color)
            .field("border_width", &self.border_width)
            .field("dirty", &self.dirty)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;
    use rust_widgets::core::Rect;

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 100, 100),
            Interval::new(0.0, 10.0),
            Interval::new(0.0, 10.0),
        )
    }

    fn commands(item: &ZoneItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn empty_single_and_out_of_range() {
        let empty = ZoneItem::new("empty", None, None);
        assert!(commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());
        assert!(empty.tooltip(1.0, 1.0).is_none());

        let single =
            ZoneItem::rectangle("single", Interval::new(5.0, 5.0), Interval::new(2.0, 8.0));
        assert_eq!(commands(&single).len(), 1, "degenerate zone draws a line");
        assert_eq!(single.bounding_rect(), Some((5.0, 2.0, 0.0, 6.0)));

        let out =
            ZoneItem::rectangle("out", Interval::new(100.0, 101.0), Interval::new(100.0, 101.0));
        assert!(commands(&out).is_empty());
    }

    #[test]
    fn vertical_horizontal_and_rect_zones() {
        let vertical = ZoneItem::vertical("v", Interval::new(2.0, 4.0));
        let v_cmds = commands(&vertical);
        assert!(v_cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(v_cmds.iter().any(|c| c.starts_with("path:")));
        assert!(vertical.bounding_rect().is_none());
        assert!(vertical.tooltip(3.0, 9.0).is_some());
        assert!(vertical.tooltip(8.0, 5.0).is_none());

        let horizontal = ZoneItem::horizontal("h", Interval::new(1.0, 3.0))
            .with_color(Color::rgba(10, 20, 30, 90));
        let h_cmds = commands(&horizontal);
        assert!(h_cmds.iter().any(|c| c.starts_with("polygon:")));
        assert!(horizontal.bounding_rect().is_none());

        let rect = ZoneItem::rectangle("r", Interval::new(1.0, 4.0), Interval::new(2.0, 6.0));
        assert_eq!(rect.bounding_rect(), Some((1.0, 2.0, 3.0, 4.0)));
        assert_eq!(rect.tooltip(2.0, 3.0).as_deref(), Some("r: x=2 y=3"));
        assert_eq!(rect.x_interval(), Some(Interval::new(1.0, 4.0)));
        assert_eq!(rect.y_interval(), Some(Interval::new(2.0, 6.0)));
    }

    #[test]
    fn toggles_and_visibility() {
        let mut item = ZoneItem::rectangle("z", Interval::new(1.0, 4.0), Interval::new(1.0, 4.0));
        item.set_border_color(None);
        assert!(!commands(&item).iter().any(|c| c.starts_with("path:")));
        item.set_border_color(Some(Color::BLACK));
        item.set_border_width(2.0);
        assert!(commands(&item).iter().any(|c| c.starts_with("path:")));
        item.set_x_interval(None);
        assert!(item.bounding_rect().is_none());
        assert!(item.tooltip(5.0, 5.0).is_none());
        item.set_y_interval(None);
        assert!(commands(&item).is_empty());
        item.set_visible(false);
        assert_eq!(item.legend_label(), Some("z"));
    }
}
