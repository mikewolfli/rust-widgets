// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Cartesian grid and mirrored scale-axis items.

use rust_widgets::core::{Color, Point};

use crate::base::{Interval, LinearScaleEngine, ScaleEngine};
use crate::engine::item::PlotItem;
use crate::engine::mapper::{to_core_point, PointMapper};
use crate::engine::types::ChartContext;

use super::util::{data_x_interval, data_y_interval, format_number, DirtyFlag};

/// A Cartesian grid item drawing vertical and horizontal grid lines at scale ticks.
pub struct GridItem {
    title: String,
    visible: bool,
    x_interval: Option<Interval>,
    y_interval: Option<Interval>,
    x_tick_count: usize,
    y_tick_count: usize,
    color: Color,
    line_width: f32,
    minor_per_major: u32,
    minor_color: Option<Color>,
    show_vertical: bool,
    show_horizontal: bool,
    dirty: DirtyFlag,
}

impl GridItem {
    /// Creates a grid item that derives its intervals from the mapper canvas.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            x_interval: None,
            y_interval: None,
            x_tick_count: 5,
            y_tick_count: 5,
            color: Color::rgba(120, 120, 120, 80),
            line_width: 1.0,
            minor_per_major: 0,
            minor_color: None,
            show_vertical: true,
            show_horizontal: true,
            dirty: DirtyFlag::new(),
        }
    }

    /// Creates a grid item with explicit data intervals.
    pub fn with_intervals(
        title: impl Into<String>,
        x_interval: Interval,
        y_interval: Interval,
    ) -> Self {
        let mut item = Self::new(title);
        item.x_interval = Some(x_interval);
        item.y_interval = Some(y_interval);
        item
    }

    /// The explicit x interval, if configured.
    pub fn x_interval(&self) -> Option<Interval> {
        self.x_interval
    }

    /// The explicit y interval, if configured.
    pub fn y_interval(&self) -> Option<Interval> {
        self.y_interval
    }

    /// Sets or clears the x interval (`None` derives it from the mapper).
    pub fn set_x_interval(&mut self, interval: Option<Interval>) {
        self.x_interval = interval;
        self.dirty.mark();
    }

    /// Sets or clears the y interval (`None` derives it from the mapper).
    pub fn set_y_interval(&mut self, interval: Option<Interval>) {
        self.y_interval = interval;
        self.dirty.mark();
    }

    /// Sets the requested number of x ticks (at least two).
    pub fn set_x_tick_count(&mut self, count: usize) {
        self.x_tick_count = count.max(2);
        self.dirty.mark();
    }

    /// Sets the requested number of y ticks (at least two).
    pub fn set_y_tick_count(&mut self, count: usize) {
        self.y_tick_count = count.max(2);
        self.dirty.mark();
    }

    /// Sets the grid line colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Builder helper for the grid line colour.
    pub fn with_color(mut self, color: Color) -> Self {
        self.set_color(color);
        self
    }

    /// Sets the grid line width in pixels.
    pub fn set_line_width(&mut self, width: f32) {
        self.line_width = if width.is_finite() { width.max(0.1) } else { 1.0 };
        self.dirty.mark();
    }

    /// Enables or disables vertical grid lines.
    pub fn set_show_vertical(&mut self, show: bool) {
        self.show_vertical = show;
        self.dirty.mark();
    }

    /// Enables or disables horizontal grid lines.
    pub fn set_show_horizontal(&mut self, show: bool) {
        self.show_horizontal = show;
        self.dirty.mark();
    }

    /// Sets how many minor intervals each major interval is split into.
    ///
    /// `0` (the default) and `1` draw no minor lines, preserving the existing grid.
    pub fn set_minor_per_major(&mut self, count: u32) {
        self.minor_per_major = count;
        self.dirty.mark();
    }

    /// Number of minor intervals per major interval.
    pub fn minor_per_major(&self) -> u32 {
        self.minor_per_major
    }

    /// Sets an optional minor line colour (`None` falls back to the major colour).
    pub fn set_minor_color(&mut self, color: Option<Color>) {
        self.minor_color = color;
        self.dirty.mark();
    }

    /// The minor line colour override, if any.
    pub fn minor_color(&self) -> Option<Color> {
        self.minor_color
    }

    fn resolve_x(&self, mapper: &PointMapper) -> Option<Interval> {
        match self.x_interval {
            Some(interval) => interval.is_valid().then_some(interval),
            None => data_x_interval(mapper),
        }
    }

    fn resolve_y(&self, mapper: &PointMapper) -> Option<Interval> {
        match self.y_interval {
            Some(interval) => interval.is_valid().then_some(interval),
            None => data_y_interval(mapper),
        }
    }
}

fn division_ticks(interval: Interval, max_ticks: usize) -> Vec<f64> {
    if !interval.is_valid() {
        return Vec::new();
    }
    if (interval.max - interval.min).abs() <= f64::EPSILON {
        return vec![interval.min];
    }
    let engine = LinearScaleEngine::new();
    let division = engine.divide_scale(&interval, max_ticks.max(2));
    if division.major.is_empty() {
        division.all_ticks()
    } else {
        division.major
    }
}

fn minor_ticks(major: &[f64], per_major: u32) -> Vec<f64> {
    if per_major <= 1 || major.len() < 2 {
        return Vec::new();
    }
    let mut ticks = Vec::with_capacity((major.len() - 1) * (per_major as usize - 1));
    for pair in major.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if !start.is_finite() || !end.is_finite() {
            continue;
        }
        for step in 1..per_major {
            let value = start + (end - start) * step as f64 / per_major as f64;
            if value.is_finite() {
                ticks.push(value);
            }
        }
    }
    ticks
}

impl PlotItem for GridItem {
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

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible {
            return;
        }
        let x = self.resolve_x(mapper);
        let y = self.resolve_y(mapper);
        if let (Some(x), Some(y)) = (x, y) {
            let x_major = division_ticks(x, self.x_tick_count);
            let y_major = division_ticks(y, self.y_tick_count);
            let minor_color = self.minor_color.unwrap_or(self.color);
            if self.show_vertical {
                for tick in &x_major {
                    if !tick.is_finite() {
                        continue;
                    }
                    if let Some((p0, p1)) = mapper.clip_segment((*tick, y.min), (*tick, y.max)) {
                        ctx.draw_line(
                            to_core_point(p0),
                            to_core_point(p1),
                            self.line_width,
                            self.color,
                        );
                    }
                }
                for tick in minor_ticks(&x_major, self.minor_per_major) {
                    if let Some((p0, p1)) = mapper.clip_segment((tick, y.min), (tick, y.max)) {
                        ctx.draw_line(
                            to_core_point(p0),
                            to_core_point(p1),
                            self.line_width,
                            minor_color,
                        );
                    }
                }
            }
            if self.show_horizontal {
                for tick in &y_major {
                    if !tick.is_finite() {
                        continue;
                    }
                    if let Some((p0, p1)) = mapper.clip_segment((x.min, *tick), (x.max, *tick)) {
                        ctx.draw_line(
                            to_core_point(p0),
                            to_core_point(p1),
                            self.line_width,
                            self.color,
                        );
                    }
                }
                for tick in minor_ticks(&y_major, self.minor_per_major) {
                    if let Some((p0, p1)) = mapper.clip_segment((x.min, tick), (x.max, tick)) {
                        ctx.draw_line(
                            to_core_point(p0),
                            to_core_point(p1),
                            self.line_width,
                            minor_color,
                        );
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

impl std::fmt::Debug for GridItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GridItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("x_interval", &self.x_interval)
            .field("y_interval", &self.y_interval)
            .field("x_tick_count", &self.x_tick_count)
            .field("y_tick_count", &self.y_tick_count)
            .field("color", &self.color)
            .field("line_width", &self.line_width)
            .field("minor_per_major", &self.minor_per_major)
            .field("minor_color", &self.minor_color)
            .field("show_vertical", &self.show_vertical)
            .field("show_horizontal", &self.show_horizontal)
            .field("dirty", &self.dirty)
            .finish()
    }
}

/// Orientation of an [`AxisScaleItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisOrientation {
    /// Horizontal axis along the bottom or top edge.
    Horizontal,
    /// Vertical axis along the left or right edge.
    Vertical,
}

/// A scale axis item drawing a line, ticks and formatted labels inside the canvas.
///
/// `mirrored` places the axis on the opposite edge (top for horizontal, right for
/// vertical), with tick marks pointing into the canvas.
pub struct AxisScaleItem {
    title: String,
    visible: bool,
    orientation: AxisOrientation,
    interval: Option<Interval>,
    mirrored: bool,
    tick_count: usize,
    color: Color,
    label_color: Color,
    font_size: f32,
    tick_length: f32,
    show_labels: bool,
    dirty: DirtyFlag,
}

impl AxisScaleItem {
    /// Creates an axis item over an explicit interval.
    pub fn new(title: impl Into<String>, orientation: AxisOrientation, interval: Interval) -> Self {
        let mut item = Self::auto(title, orientation);
        item.interval = Some(interval);
        item
    }

    /// Creates an axis item whose interval is derived from the mapper canvas.
    pub fn auto(title: impl Into<String>, orientation: AxisOrientation) -> Self {
        Self {
            title: title.into(),
            visible: true,
            orientation,
            interval: None,
            mirrored: false,
            tick_count: 5,
            color: Color::rgb(80, 80, 80),
            label_color: Color::rgb(40, 40, 40),
            font_size: 10.0,
            tick_length: 5.0,
            show_labels: true,
            dirty: DirtyFlag::new(),
        }
    }

    /// The explicit interval, if configured.
    pub fn interval(&self) -> Option<Interval> {
        self.interval
    }

    /// Sets or clears the explicit interval.
    pub fn set_interval(&mut self, interval: Option<Interval>) {
        self.interval = interval;
        self.dirty.mark();
    }

    /// Sets the axis orientation.
    pub fn set_orientation(&mut self, orientation: AxisOrientation) {
        self.orientation = orientation;
        self.dirty.mark();
    }

    /// The axis orientation.
    pub fn orientation(&self) -> AxisOrientation {
        self.orientation
    }

    /// Places the axis on the opposite edge when enabled.
    pub fn set_mirrored(&mut self, mirrored: bool) {
        self.mirrored = mirrored;
        self.dirty.mark();
    }

    /// Builder helper for mirrored placement.
    pub fn with_mirrored(mut self, mirrored: bool) -> Self {
        self.set_mirrored(mirrored);
        self
    }

    /// Whether the axis is mirrored.
    pub fn is_mirrored(&self) -> bool {
        self.mirrored
    }

    /// Sets the requested number of ticks (at least two).
    pub fn set_tick_count(&mut self, count: usize) {
        self.tick_count = count.max(2);
        self.dirty.mark();
    }

    /// Sets the axis/tick colour.
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.dirty.mark();
    }

    /// Sets the label colour.
    pub fn set_label_color(&mut self, color: Color) {
        self.label_color = color;
        self.dirty.mark();
    }

    /// Sets the label font size.
    pub fn set_font_size(&mut self, size: f32) {
        self.font_size = if size.is_finite() { size.max(1.0) } else { 10.0 };
        self.dirty.mark();
    }

    /// Sets the tick length in pixels.
    pub fn set_tick_length(&mut self, length: f32) {
        self.tick_length = if length.is_finite() { length.max(0.0) } else { 5.0 };
        self.dirty.mark();
    }

    /// Enables or disables tick labels.
    pub fn set_show_labels(&mut self, show: bool) {
        self.show_labels = show;
        self.dirty.mark();
    }

    fn resolve_interval(&self, mapper: &PointMapper) -> Option<Interval> {
        match self.interval {
            Some(interval) => interval.is_valid().then_some(interval),
            None => match self.orientation {
                AxisOrientation::Horizontal => data_x_interval(mapper),
                AxisOrientation::Vertical => data_y_interval(mapper),
            },
        }
    }
}

impl PlotItem for AxisScaleItem {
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
        None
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
        let canvas = mapper.canvas();
        if canvas.width == 0 || canvas.height == 0 {
            return;
        }
        let Some(interval) = self.resolve_interval(mapper) else {
            return;
        };
        let left = canvas.x as f32;
        let top = canvas.y as f32;
        let right = left + canvas.width as f32;
        let bottom = top + canvas.height as f32;
        let ticks = division_ticks(interval, self.tick_count);
        match self.orientation {
            AxisOrientation::Horizontal => {
                let base_y = if self.mirrored { top } else { bottom };
                let dir = if self.mirrored { 1.0 } else { -1.0 };
                ctx.draw_line(
                    Point::from_f32(left, base_y),
                    Point::from_f32(right, base_y),
                    1.0,
                    self.color,
                );
                for value in ticks {
                    let Some(px) = mapper.map_x(value) else { continue };
                    if !px.is_finite() || px < left || px > right {
                        continue;
                    }
                    let tick_end = base_y + dir * self.tick_length;
                    ctx.draw_line(
                        Point::from_f32(px, base_y),
                        Point::from_f32(px, tick_end),
                        1.0,
                        self.color,
                    );
                    if self.show_labels {
                        let text = format_number(value);
                        let width = ctx.measure_text(&text, self.font_size);
                        let label_x = (px - width * 0.5).clamp(left, (right - width).max(left));
                        let label_y = if self.mirrored {
                            (tick_end + 2.0).clamp(top, bottom - self.font_size)
                        } else {
                            (tick_end - self.font_size - 2.0).clamp(top, bottom - self.font_size)
                        };
                        ctx.draw_text(
                            &text,
                            Point::from_f32(label_x, label_y),
                            self.font_size,
                            self.label_color,
                        );
                    }
                }
            }
            AxisOrientation::Vertical => {
                let base_x = if self.mirrored { right } else { left };
                let dir = if self.mirrored { -1.0 } else { 1.0 };
                ctx.draw_line(
                    Point::from_f32(base_x, top),
                    Point::from_f32(base_x, bottom),
                    1.0,
                    self.color,
                );
                for value in ticks {
                    let Some(py) = mapper.map_y(value) else { continue };
                    if !py.is_finite() || py < top || py > bottom {
                        continue;
                    }
                    let tick_end = base_x + dir * self.tick_length;
                    ctx.draw_line(
                        Point::from_f32(base_x, py),
                        Point::from_f32(tick_end, py),
                        1.0,
                        self.color,
                    );
                    if self.show_labels {
                        let text = format_number(value);
                        let width = ctx.measure_text(&text, self.font_size);
                        let label_x = if self.mirrored {
                            (tick_end - width - 2.0).clamp(left, (right - width).max(left))
                        } else {
                            (tick_end + 2.0).clamp(left, (right - width).max(left))
                        };
                        let label_y = (py - self.font_size * 0.5)
                            .clamp(top, (bottom - self.font_size).max(top));
                        ctx.draw_text(
                            &text,
                            Point::from_f32(label_x, label_y),
                            self.font_size,
                            self.label_color,
                        );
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

impl std::fmt::Debug for AxisScaleItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AxisScaleItem")
            .field("title", &self.title)
            .field("visible", &self.visible)
            .field("orientation", &self.orientation)
            .field("interval", &self.interval)
            .field("mirrored", &self.mirrored)
            .field("tick_count", &self.tick_count)
            .field("color", &self.color)
            .field("label_color", &self.label_color)
            .field("font_size", &self.font_size)
            .field("tick_length", &self.tick_length)
            .field("show_labels", &self.show_labels)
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

    fn grid_commands(item: &GridItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    fn axis_commands(item: &AxisScaleItem) -> Vec<String> {
        let mut ctx = MemoryChartContext::default();
        item.draw(&mapper(), &mut ctx);
        ctx.commands
    }

    #[test]
    fn grid_empty_single_and_out_of_range() {
        let empty = GridItem::with_intervals("empty", Interval::empty(), Interval::empty());
        assert!(grid_commands(&empty).is_empty());
        assert!(empty.bounding_rect().is_none());

        let single =
            GridItem::with_intervals("single", Interval::new(5.0, 5.0), Interval::new(5.0, 5.0));
        let cmds = grid_commands(&single);
        assert_eq!(cmds.len(), 2, "one vertical and one horizontal line");
        assert_eq!(single.bounding_rect(), Some((5.0, 5.0, 0.0, 0.0)));

        let out = GridItem::with_intervals(
            "out",
            Interval::new(100.0, 110.0),
            Interval::new(100.0, 110.0),
        );
        assert!(grid_commands(&out).is_empty());
    }

    #[test]
    fn grid_derived_ticks_and_flags() {
        let mut item = GridItem::new("grid").with_color(Color::rgba(0, 0, 0, 60));
        item.set_x_tick_count(4);
        item.set_y_tick_count(4);
        item.set_line_width(1.5);
        let cmds = grid_commands(&item);
        assert!(cmds.iter().filter(|c| c.starts_with("line:")).count() >= 4);
        item.set_show_vertical(false);
        assert!(!grid_commands(&item).is_empty());
        item.set_show_horizontal(false);
        assert!(grid_commands(&item).is_empty());
        assert_eq!(item.legend_label(), Some("grid"));
        item.set_visible(false);
        assert!(grid_commands(&item).is_empty());
    }

    #[test]
    fn grid_minor_lines_honour_defaults_and_minor_color() {
        let item =
            GridItem::with_intervals("grid", Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        assert_eq!(item.minor_per_major(), 0);
        assert_eq!(item.minor_color(), None);
        let base = grid_commands(&item);

        let mut one =
            GridItem::with_intervals("grid", Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        one.set_minor_per_major(1);
        assert_eq!(grid_commands(&one), base, "one minor interval per major is a no-op");

        let mut item =
            GridItem::with_intervals("grid", Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        item.set_x_tick_count(3);
        item.set_y_tick_count(3);
        let major_only = grid_commands(&item);
        item.set_minor_per_major(2);
        assert_eq!(item.minor_per_major(), 2);
        assert!(item.dirty_notify(), "setter marks the grid dirty");
        let with_minor = grid_commands(&item);
        assert!(with_minor.len() > major_only.len(), "minor lines are inserted between majors");

        let mut svg = crate::engine::svg::SvgChartContext::new(100, 100);
        item.set_color(Color::rgb(10, 20, 30));
        item.set_minor_color(Some(Color::rgb(200, 100, 50)));
        assert_eq!(item.minor_color(), Some(Color::rgb(200, 100, 50)));
        item.draw(&mapper(), &mut svg);
        let text = svg.to_svg_string();
        assert!(text.contains("stroke=\"#0A141E\""), "major lines keep the main colour");
        assert!(text.contains("stroke=\"#C86432\""), "minor lines use the override colour");
    }

    #[test]
    fn axis_empty_single_and_out_of_range() {
        let empty = AxisScaleItem::new("empty", AxisOrientation::Horizontal, Interval::empty());
        assert!(axis_commands(&empty).is_empty());

        let single =
            AxisScaleItem::new("single", AxisOrientation::Horizontal, Interval::new(5.0, 5.0));
        let cmds = axis_commands(&single);
        assert!(cmds.iter().any(|c| c.starts_with("line:")));
        assert!(cmds.iter().any(|c| c.starts_with("text:5@")));

        let out =
            AxisScaleItem::new("out", AxisOrientation::Horizontal, Interval::new(100.0, 110.0));
        let cmds = axis_commands(&out);
        assert_eq!(cmds.len(), 1, "only the axis line is drawn");
        assert!(!cmds.iter().any(|c| c.starts_with("text:")));
        let out_v =
            AxisScaleItem::new("out-v", AxisOrientation::Vertical, Interval::new(100.0, 110.0));
        let v_cmds = axis_commands(&out_v);
        assert_eq!(v_cmds.len(), 1, "only the axis line is drawn");
        assert!(!v_cmds.iter().any(|c| c.starts_with("text:")));
    }

    #[test]
    fn axis_orientations_mirroring_and_labels() {
        let horizontal =
            AxisScaleItem::new("x", AxisOrientation::Horizontal, Interval::new(0.0, 10.0));
        let h_cmds = axis_commands(&horizontal);
        assert!(h_cmds.iter().filter(|c| c.starts_with("line:")).count() >= 2);
        assert!(h_cmds.iter().any(|c| c.starts_with("text:")));

        let mirrored = horizontal.with_mirrored(true);
        assert!(mirrored.is_mirrored());
        assert_ne!(axis_commands(&mirrored), h_cmds);

        let mut vertical = AxisScaleItem::auto("y", AxisOrientation::Vertical);
        vertical.set_tick_count(3);
        vertical.set_color(Color::rgb(1, 2, 3));
        vertical.set_label_color(Color::rgb(4, 5, 6));
        vertical.set_font_size(12.0);
        vertical.set_tick_length(8.0);
        vertical.set_orientation(AxisOrientation::Vertical);
        let v_cmds = axis_commands(&vertical);
        assert!(v_cmds.iter().any(|c| c.starts_with("text:")));
        vertical.set_show_labels(false);
        assert!(!axis_commands(&vertical).iter().any(|c| c.starts_with("text:")));
        assert!(vertical.bounding_rect().is_none());
        vertical.set_interval(Some(Interval::new(1.0, 2.0)));
        assert_eq!(vertical.legend_label(), Some("y"));
        vertical.set_visible(false);
        assert!(axis_commands(&vertical).is_empty());
    }
}
