// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Cross-series hover tracker that samples every grouped item at one x coordinate.

use std::cell::RefCell;

use rust_widgets::core::{Color, Point, Rect};
use rust_widgets::signal::Signal1;

use crate::engine::item::PlotItem;
use crate::engine::mapper::PointMapper;
use crate::engine::types::ChartContext;

use super::util::{format_number, DirtyFlag};

const DEFAULT_INDICATOR_COLOR: Color = Color::rgb(31, 119, 180);
const DEFAULT_BACKGROUND: Color = Color::rgba(255, 255, 255, 235);
const DEFAULT_TEXT_COLOR: Color = Color::rgb(30, 30, 30);
const DEFAULT_FONT_SIZE: f32 = 10.0;
const BOX_PADDING: f32 = 4.0;
const DEFAULT_AUTO_WIDTH: f32 = 120.0;

/// Cached readout rows and measured widths for the current hover key.
#[derive(Default)]
struct ValueTrackerCache {
    revision: u64,
    hover_x_bits: Option<u64>,
    lines: Vec<(String, f64)>,
    texts: Vec<String>,
    measured_key: Option<(u32, Option<u32>)>,
    widths: Vec<f32>,
    #[cfg(test)]
    rebuilds: usize,
}

/// Hover tracker that reads one y value per series at a shared x coordinate.
///
/// The tracker borrows its grouped items for `'a` because [`PlotItem`] is a
/// draw-time trait object and the tracker does not own the plotted data. Hosts
/// that box a tracker into a `PlotItemRegistry` need the referenced items to
/// outlive that box (`'static`); local tests and plots that keep items beside
/// the tracker can use a shorter lifetime.
pub struct ValueTracker<'a> {
    title: String,
    visible: bool,
    group: Vec<&'a dyn PlotItem>,
    hover_x: Option<f64>,
    active: bool,
    data_revision: u64,
    fixed_width: Option<f32>,
    auto_width: bool,
    indicator_color: Color,
    background: Color,
    text_color: Color,
    font_size: f32,
    dirty: DirtyFlag,
    cache: RefCell<ValueTrackerCache>,
    /// Emitted whenever the tracker enters or leaves an active hover state.
    pub active_changed: Signal1<bool>,
}

impl<'a> ValueTracker<'a> {
    /// Creates an inactive tracker with no grouped items.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            visible: true,
            group: Vec::new(),
            hover_x: None,
            active: false,
            data_revision: 0,
            fixed_width: None,
            auto_width: true,
            indicator_color: DEFAULT_INDICATOR_COLOR,
            background: DEFAULT_BACKGROUND,
            text_color: DEFAULT_TEXT_COLOR,
            font_size: DEFAULT_FONT_SIZE,
            dirty: DirtyFlag::new(),
            cache: RefCell::new(ValueTrackerCache::default()),
            active_changed: Signal1::new(),
        }
    }

    /// Builder helper replacing the tracked group.
    pub fn with_group(mut self, group: Vec<&'a dyn PlotItem>) -> Self {
        self.set_group(group);
        self
    }

    /// Builder helper setting a fixed readout width.
    pub fn with_fixed_width(mut self, width: f32) -> Self {
        self.set_fixed_width(width);
        self
    }

    /// Builder helper enabling or disabling automatic readout width.
    pub fn with_auto_width(mut self, auto_width: bool) -> Self {
        self.set_auto_width(auto_width);
        self
    }

    /// Replaces the tracked item group and bumps the cache revision.
    pub fn set_group(&mut self, group: Vec<&'a dyn PlotItem>) {
        self.group = group;
        self.data_revision = self.data_revision.wrapping_add(1);
        self.dirty.mark();
        if let Some(x) = self.hover_x {
            let lines = self.collect_lines(x);
            self.apply_lines(x, lines);
        } else {
            self.cache.borrow_mut().lines.clear();
            self.cache.borrow_mut().texts.clear();
            self.cache.borrow_mut().measured_key = None;
        }
    }

    /// The tracked item group.
    pub fn group(&self) -> &[&'a dyn PlotItem] {
        &self.group
    }

    /// The configured fixed readout width, if any.
    pub fn fixed_width(&self) -> Option<f32> {
        self.fixed_width
    }

    /// Sets a fixed readout width; non-positive or non-finite values clear it.
    pub fn set_fixed_width(&mut self, width: f32) {
        self.fixed_width = (width.is_finite() && width > 0.0).then_some(width);
        self.dirty.mark();
    }

    /// Whether the readout width is derived from the measured text.
    pub fn auto_width(&self) -> bool {
        self.auto_width
    }

    /// Enables or disables automatic readout width.
    pub fn set_auto_width(&mut self, auto_width: bool) {
        self.auto_width = auto_width;
        self.dirty.mark();
    }

    /// The vertical indicator colour.
    pub fn indicator_color(&self) -> Color {
        self.indicator_color
    }

    /// Sets the vertical indicator colour.
    pub fn set_indicator_color(&mut self, color: Color) {
        self.indicator_color = color;
        self.dirty.mark();
    }

    /// The readout font size.
    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Sets the readout font size, clamped to at least one pixel.
    pub fn set_font_size(&mut self, font_size: f32) {
        self.font_size = if font_size.is_finite() { font_size.max(1.0) } else { DEFAULT_FONT_SIZE };
        self.dirty.mark();
    }

    /// Whether a hover readout is currently active.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The data-space x coordinate last hovered.
    pub fn hover_x(&self) -> Option<f64> {
        self.hover_x
    }

    /// The cached `(label, y)` readout rows.
    pub fn readout_lines(&self) -> Vec<(String, f64)> {
        self.cache.borrow().lines.clone()
    }

    /// The cached formatted readout text, one row per line.
    pub fn readout_text(&self) -> String {
        self.cache.borrow().texts.join("\n")
    }

    fn collect_lines(&self, x: f64) -> Vec<(String, f64)> {
        let mut lines = Vec::new();
        for item in &self.group {
            if !item.is_visible() {
                continue;
            }
            let item_title = item.title();
            for (name, points) in item.series_data() {
                let Some(y) = sample_at_x(&points, x) else {
                    continue;
                };
                let label = if !name.is_empty() {
                    name
                } else if !item_title.is_empty() {
                    item_title.to_string()
                } else {
                    "series".to_string()
                };
                lines.push((label, y));
            }
        }
        lines
    }

    fn apply_lines(&mut self, x: f64, lines: Vec<(String, f64)>) -> bool {
        let hover_x_bits = x.to_bits();
        let previous_active = self.active;
        let previous_hover = self.hover_x;
        let mut cache = self.cache.borrow_mut();
        let revision_changed = cache.revision != self.data_revision;
        let hover_changed = cache.hover_x_bits != Some(hover_x_bits);
        let lines_changed = cache.lines != lines;
        if revision_changed || hover_changed || lines_changed {
            cache.revision = self.data_revision;
            cache.hover_x_bits = Some(hover_x_bits);
            cache.lines = lines;
            cache.texts = cache
                .lines
                .iter()
                .map(|(label, y)| format!("{label}: {}", format_number(*y)))
                .collect();
            cache.measured_key = None;
            #[cfg(test)]
            {
                cache.rebuilds += 1;
            }
        }
        let active = !cache.lines.is_empty();
        drop(cache);
        self.hover_x = Some(x);
        self.active = active;
        if active != previous_active {
            self.active_changed.emit(active);
        }
        let changed = active != previous_active
            || previous_hover != Some(x)
            || lines_changed
            || revision_changed;
        if changed {
            self.dirty.mark();
        }
        changed
    }

    /// Updates the hover x coordinate, recomputing the per-series readout.
    ///
    /// Returns whether the active state, coordinate or readout changed. The
    /// `active_changed` signal fires only on an inactive/active transition.
    pub fn hover(&mut self, x: f64) -> bool {
        if !x.is_finite() {
            return false;
        }
        let lines = self.collect_lines(x);
        self.apply_lines(x, lines)
    }

    /// Clears the hover coordinate and deactivates the readout.
    pub fn clear_hover(&mut self) -> bool {
        if self.hover_x.is_none() && !self.active {
            return false;
        }
        let was_active = self.active;
        self.hover_x = None;
        self.active = false;
        {
            let mut cache = self.cache.borrow_mut();
            cache.hover_x_bits = None;
            cache.lines.clear();
            cache.texts.clear();
            cache.measured_key = None;
        }
        if was_active {
            self.active_changed.emit(false);
        }
        self.dirty.mark();
        true
    }
}

fn sample_at_x(points: &[(f64, f64)], x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    let mut lower: Option<(f64, f64)> = None;
    let mut upper: Option<(f64, f64)> = None;
    let mut any = false;
    for &(px, py) in points {
        if !px.is_finite() || !py.is_finite() {
            continue;
        }
        any = true;
        if px == x {
            return Some(py);
        }
        if px < x {
            if lower.is_none_or(|(best, _)| px > best) {
                lower = Some((px, py));
            }
        } else if upper.is_none_or(|(best, _)| px < best) {
            upper = Some((px, py));
        }
    }
    if !any {
        return None;
    }
    match (lower, upper) {
        (Some((x0, y0)), Some((x1, y1))) => {
            let span = x1 - x0;
            if span > 0.0 {
                Some(y0 + (y1 - y0) * (x - x0) / span)
            } else {
                Some(y0)
            }
        }
        _ => None,
    }
}

impl PlotItem for ValueTracker<'_> {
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
        (!self.title.is_empty()).then_some(self.title.as_str())
    }

    fn tooltip(&self, _x: f64, _y: f64) -> Option<String> {
        if !self.active {
            return None;
        }
        let text = self.readout_text();
        (!text.is_empty()).then_some(text)
    }

    fn draw(&self, mapper: &PointMapper, ctx: &mut dyn ChartContext) {
        if !self.visible || !self.active {
            return;
        }
        let Some(hover_x) = self.hover_x else {
            return;
        };
        let Some(px) = mapper.map_x(hover_x) else {
            return;
        };
        let canvas = mapper.canvas();
        let left = canvas.x as f32;
        let top = canvas.y as f32;
        let right = left + canvas.width as f32;
        let bottom = top + canvas.height as f32;
        let line_height = (self.font_size * 1.25).max(1.0);
        let (copy, texts, box_width) = {
            let mut cache = self.cache.borrow_mut();
            if cache.lines.is_empty() {
                return;
            }
            let key = (self.font_size.to_bits(), self.fixed_width.map(f32::to_bits));
            if cache.measured_key != Some(key) || cache.widths.len() != cache.texts.len() {
                cache.widths =
                    cache.texts.iter().map(|text| ctx.measure_text(text, self.font_size)).collect();
                cache.measured_key = Some(key);
            }
            let max_width = cache.widths.iter().copied().fold(0.0_f32, f32::max);
            let box_width = match self.fixed_width {
                Some(width) => width,
                None if self.auto_width => max_width + BOX_PADDING * 2.0,
                None => DEFAULT_AUTO_WIDTH,
            };
            (cache.lines.clone(), cache.texts.clone(), box_width)
        };
        ctx.draw_line(
            Point::from_f32(px, top),
            Point::from_f32(px, bottom),
            1.0,
            self.indicator_color,
        );
        for (_, y) in &copy {
            if let Some(point) = mapper.map(hover_x, *y) {
                ctx.draw_circle(Point::from_f32(point.0, point.1), 2.5, self.indicator_color);
            }
        }
        let box_height = texts.len() as f32 * line_height + BOX_PADDING * 2.0;
        let mut box_x = px + 8.0;
        if box_x + box_width > right {
            box_x = px - box_width - 8.0;
        }
        box_x = box_x.clamp(left, (right - box_width).max(left));
        let box_y = top.clamp(top, (bottom - box_height).max(top));
        let rect = Rect::new(
            box_x.floor() as i32,
            box_y.floor() as i32,
            box_width.ceil().max(1.0) as u32,
            box_height.ceil().max(1.0) as u32,
        );
        ctx.draw_rect(rect, self.background);
        ctx.draw_line(
            Point::from_f32(box_x, box_y),
            Point::from_f32(box_x + box_width, box_y),
            1.0,
            self.indicator_color,
        );
        for (index, text) in texts.iter().enumerate() {
            let ty = box_y + BOX_PADDING + index as f32 * line_height;
            ctx.draw_text(
                text,
                Point::from_f32(box_x + BOX_PADDING, ty),
                self.font_size,
                self.text_color,
            );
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
    use crate::items::CurveItem;
    use rust_widgets::compat::{lock, Arc, Mutex};

    fn mapper() -> PointMapper {
        PointMapper::new(
            Rect::new(0, 0, 200, 100),
            Interval::new(0.0, 4.0),
            Interval::new(0.0, 10.0),
        )
    }

    #[test]
    fn hover_samples_every_series_and_emits_active_changes() {
        let a = CurveItem::new("first", vec![(0.0, 0.0), (2.0, 2.0)]);
        let b = CurveItem::new("second", vec![(0.0, 0.0), (2.0, 4.0)]);
        let mut tracker = ValueTracker::new("tracker").with_group(vec![&a, &b]);
        let active = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&active);
        tracker.active_changed.connect(move |value| {
            lock(&sink).push(*value);
        });

        assert!(!tracker.is_active());
        assert!(tracker.hover(1.0));
        assert!(tracker.is_active());
        assert_eq!(tracker.hover_x(), Some(1.0));
        let lines = tracker.readout_lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].0, "first");
        assert!((lines[0].1 - 1.0).abs() < 1e-9);
        assert_eq!(lines[1].0, "second");
        assert!((lines[1].1 - 2.0).abs() < 1e-9);
        let text = tracker.readout_text();
        assert!(text.contains("first: 1"));
        assert!(text.contains("second: 2"));
        assert_eq!(*lock(&active), vec![true]);

        let rebuilds = tracker.cache.borrow().rebuilds;
        assert!(!tracker.hover(1.0), "same hover is unchanged");
        assert_eq!(tracker.cache.borrow().rebuilds, rebuilds, "cached readout is reused");
        assert_eq!(*lock(&active), vec![true], "no duplicate active transition");

        // Outside every series range the tracker deactivates.
        assert!(tracker.hover(5.0));
        assert!(!tracker.is_active());
        assert!(tracker.readout_lines().is_empty());
        assert_eq!(*lock(&active), vec![true, false]);

        assert!(tracker.hover(1.0));
        assert!(tracker.clear_hover());
        assert!(!tracker.is_active());
        assert_eq!(*lock(&active), vec![true, false, true, false]);
        assert!(!tracker.clear_hover());
    }

    #[test]
    fn group_changes_and_readout_drawing_update_cache() {
        let a = CurveItem::new("first", vec![(0.0, 0.0), (2.0, 2.0)]);
        let b = CurveItem::new("second", vec![(0.0, 0.0), (2.0, 4.0)]);
        let mut tracker = ValueTracker::new("tracker").with_group(vec![&a]).with_fixed_width(90.0);
        assert_eq!(tracker.fixed_width(), Some(90.0));
        assert!(tracker.auto_width());
        tracker.set_auto_width(false);
        assert!(!tracker.auto_width());
        assert_eq!(tracker.title(), "tracker");
        assert!(tracker.bounding_rect().is_none());

        assert!(tracker.hover(1.0));
        let mut ctx = MemoryChartContext::default();
        tracker.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("line:")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("circle:")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:first:")));
        assert!(ctx.commands.iter().any(|c| c.starts_with("rect:")));

        let rebuilds = tracker.cache.borrow().rebuilds;
        tracker.set_group(vec![&a, &b]);
        assert_eq!(tracker.readout_lines().len(), 2, "set_group refreshes at the hovered x");
        assert_eq!(tracker.cache.borrow().rebuilds, rebuilds + 1);
        let mut ctx = MemoryChartContext::default();
        tracker.draw(&mapper(), &mut ctx);
        assert!(ctx.commands.iter().any(|c| c.starts_with("text:second:")));

        tracker.set_visible(false);
        let mut hidden = MemoryChartContext::default();
        tracker.draw(&mapper(), &mut hidden);
        assert!(hidden.commands.is_empty());
        tracker.set_visible(true);
        tracker.clear_hover();
        let mut inactive = MemoryChartContext::default();
        tracker.draw(&mapper(), &mut inactive);
        assert!(inactive.commands.is_empty(), "inactive tracker draws nothing");
        assert!(tracker.tooltip(0.0, 0.0).is_none());
    }
}
