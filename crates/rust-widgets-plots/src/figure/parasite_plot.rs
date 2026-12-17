// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Parasite plot — a shared canvas hosting an unrestricted number of extra axes.
//!
//! A host plot owns the shared drawing area; parasite axes attach to any edge of that area and
//! stack outward in attachment order. The host-parasite relationship is explicit: every attached
//! axis has an id, can be inspected, and can be removed independently.

use core::cell::RefCell;
use core::fmt::Write as _;

use rust_widgets::core::{Point, Rect};

use crate::engine::charts::axis_chrome_color;
use crate::engine::types::ChartContext;

thread_local! {
    /// Reused tick label buffer for the per-axis numeric labels.
    static PARASITE_TICK_LABEL: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Clamps a tick label's top edge to the axis rectangle without panicking on short gutters.
fn clamp_label_y(y: f32, rect: Rect) -> f32 {
    let min = rect.y as f32;
    let max = (rect.y + rect.height as i32).saturating_sub(10) as f32;
    if max < min {
        min
    } else {
        y.clamp(min, max)
    }
}

/// Which edge of the shared canvas a parasite axis sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParasiteEdge {
    /// Left edge.
    #[default]
    Left,
    /// Right edge.
    Right,
    /// Top edge.
    Top,
    /// Bottom edge.
    Bottom,
}

impl ParasiteEdge {
    /// The published token for the edge.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

/// One extra axis attached to a [`ParasitePlot`].
#[derive(Debug, Clone, PartialEq)]
pub struct ParasiteAxis {
    /// Stable id assigned on attachment.
    pub id: usize,
    /// Edge the axis sits on.
    pub edge: ParasiteEdge,
    /// Axis caption.
    pub label: String,
    /// Lower data bound.
    pub minimum: f64,
    /// Upper data bound.
    pub maximum: f64,
}

impl ParasiteAxis {
    /// Whether the axis has a finite, non-empty numeric range.
    pub fn has_finite_range(&self) -> bool {
        self.minimum.is_finite() && self.maximum.is_finite() && self.minimum <= self.maximum
    }
}

/// One axis rectangle produced by [`ParasitePlot::layout`].
#[derive(Debug, Clone, PartialEq)]
pub struct ParasiteAxisRect {
    /// Id of the attached axis.
    pub id: usize,
    /// Edge of the axis.
    pub edge: ParasiteEdge,
    /// Allocated rectangle beside the shared canvas.
    pub rect: Rect,
}

/// The shared canvas plus every parasite axis rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct ParasiteLayout {
    /// The shared drawing area all plots draw into.
    pub canvas: Rect,
    /// One rectangle per attached axis, in attachment order.
    pub axes: Vec<ParasiteAxisRect>,
}

/// A host canvas with any number of attached parasite axes.
#[derive(Debug, Clone, PartialEq)]
pub struct ParasitePlot {
    host_rect: Rect,
    axes: Vec<ParasiteAxis>,
    next_id: usize,
    gutter: u32,
}

impl ParasitePlot {
    /// Creates an empty parasite plot over `host_rect` with a `32` px axis gutter.
    pub fn new(host_rect: Rect) -> Self {
        Self { host_rect, axes: Vec::new(), next_id: 0, gutter: 32 }
    }

    /// The host rectangle (canvas plus all axis gutters).
    pub fn host_rect(&self) -> Rect {
        self.host_rect
    }

    /// Replaces the host rectangle.
    pub fn set_host_rect(&mut self, host_rect: Rect) {
        self.host_rect = host_rect;
    }

    /// The width reserved for each axis gutter, in pixels.
    pub fn gutter_width(&self) -> u32 {
        self.gutter
    }

    /// Sets the width reserved for each axis gutter, raised to at least one.
    pub fn set_gutter_width(&mut self, gutter: u32) {
        self.gutter = gutter.max(1);
    }

    /// Attaches an axis with the default `0.0 ..= 1.0` range and returns its id.
    pub fn attach_axis(&mut self, edge: ParasiteEdge, label: impl Into<String>) -> usize {
        self.attach_axis_with_range(edge, label, 0.0, 1.0)
    }

    /// Attaches an axis with an explicit range and returns its id.
    ///
    /// Non-finite bounds fall back to `0.0`/`1.0`; reversed finite bounds are ordered so the
    /// stored range always has `minimum <= maximum`.
    pub fn attach_axis_with_range(
        &mut self,
        edge: ParasiteEdge,
        label: impl Into<String>,
        minimum: f64,
        maximum: f64,
    ) -> usize {
        let minimum = if minimum.is_finite() { minimum } else { 0.0 };
        let maximum = if maximum.is_finite() { maximum } else { 1.0 };
        let (minimum, maximum) =
            if minimum <= maximum { (minimum, maximum) } else { (maximum, minimum) };
        let id = self.next_id;
        self.next_id += 1;
        self.axes.push(ParasiteAxis { id, edge, label: label.into(), minimum, maximum });
        id
    }

    /// Removes the axis with `id`, returning whether it existed.
    pub fn remove_axis(&mut self, id: usize) -> bool {
        let before = self.axes.len();
        self.axes.retain(|axis| axis.id != id);
        self.axes.len() != before
    }

    /// Detaches every axis.
    pub fn clear_axes(&mut self) {
        self.axes.clear();
    }

    /// All attached axes in attachment order.
    pub fn axes(&self) -> &[ParasiteAxis] {
        &self.axes
    }

    /// Looks up an attached axis by id.
    pub fn axis(&self, id: usize) -> Option<&ParasiteAxis> {
        self.axes.iter().find(|axis| axis.id == id)
    }

    /// Mutable access to an attached axis by id.
    pub fn axis_mut(&mut self, id: usize) -> Option<&mut ParasiteAxis> {
        self.axes.iter_mut().find(|axis| axis.id == id)
    }

    /// Number of attached axes.
    pub fn axis_count(&self) -> usize {
        self.axes.len()
    }

    /// Whether an axis with `id` is attached.
    pub fn has_axis(&self, id: usize) -> bool {
        self.axis(id).is_some()
    }

    fn count_on_edge(&self, edge: ParasiteEdge) -> u32 {
        self.axes.iter().filter(|axis| axis.edge == edge).count() as u32
    }

    /// The shared canvas left after reserving one gutter per attached axis.
    pub fn canvas_rect(&self) -> Rect {
        let left = self.count_on_edge(ParasiteEdge::Left) * self.gutter;
        let right = self.count_on_edge(ParasiteEdge::Right) * self.gutter;
        let top = self.count_on_edge(ParasiteEdge::Top) * self.gutter;
        let bottom = self.count_on_edge(ParasiteEdge::Bottom) * self.gutter;
        let x = self.host_rect.x.saturating_add(left as i32);
        let y = self.host_rect.y.saturating_add(top as i32);
        let width = self.host_rect.width.saturating_sub(left.saturating_add(right));
        let height = self.host_rect.height.saturating_sub(top.saturating_add(bottom));
        Rect::new(x, y, width, height)
    }

    /// Computes the shared canvas and the rectangle of every parasite axis.
    pub fn layout(&self) -> ParasiteLayout {
        let canvas = self.canvas_rect();
        let mut counters = [0u32; 4];
        let mut axes = Vec::with_capacity(self.axes.len());
        for axis in &self.axes {
            let rect = match axis.edge {
                ParasiteEdge::Left => {
                    let index = counters[0];
                    counters[0] += 1;
                    let offset = (index + 1) * self.gutter;
                    Rect::new(
                        canvas.x.saturating_sub(offset as i32),
                        canvas.y,
                        self.gutter,
                        canvas.height,
                    )
                }
                ParasiteEdge::Right => {
                    let index = counters[1];
                    counters[1] += 1;
                    Rect::new(
                        canvas
                            .x
                            .saturating_add(canvas.width as i32)
                            .saturating_add((index * self.gutter) as i32),
                        canvas.y,
                        self.gutter,
                        canvas.height,
                    )
                }
                ParasiteEdge::Top => {
                    let index = counters[2];
                    counters[2] += 1;
                    let offset = (index + 1) * self.gutter;
                    Rect::new(
                        canvas.x,
                        canvas.y.saturating_sub(offset as i32),
                        canvas.width,
                        self.gutter,
                    )
                }
                ParasiteEdge::Bottom => {
                    let index = counters[3];
                    counters[3] += 1;
                    Rect::new(
                        canvas.x,
                        canvas
                            .y
                            .saturating_add(canvas.height as i32)
                            .saturating_add((index * self.gutter) as i32),
                        canvas.width,
                        self.gutter,
                    )
                }
            };
            axes.push(ParasiteAxisRect { id: axis.id, edge: axis.edge, rect });
        }
        ParasiteLayout { canvas, axes }
    }

    /// Draws the shared canvas outline, every parasite axis line and label, and
    /// five evenly spaced tick marks with numeric labels over each axis range.
    ///
    /// No frame is filled: the canvas and every axis gutter are outlined only, so a host plot
    /// painted underneath stays visible. Ticks and numeric labels sit on the inner edge of the
    /// axis's own gutter, which keeps stacked axes on the same edge from overlapping.
    pub fn draw(&self, context: &mut dyn ChartContext) {
        let layout = self.layout();
        let chrome = axis_chrome_color(0.45);
        let label_color = axis_chrome_color(0.70);
        let canvas = layout.canvas;
        let canvas_left = canvas.x as f32;
        let canvas_top = canvas.y as f32;
        let canvas_width = canvas.width as f32;
        let canvas_height = canvas.height as f32;
        context.draw_rect_outline(canvas, 1.0, chrome);
        for (axis, placed) in self.axes.iter().zip(layout.axes.iter()) {
            let rect = placed.rect;
            context.draw_rect_outline(rect, 1.0, chrome.with_alpha(120));
            let right = rect.x as f32 + rect.width as f32;
            let bottom = rect.y as f32 + rect.height as f32;

            // Each axis paints its own spine on the inner edge of its gutter. The first axis on
            // an edge lands on the shared canvas edge; outer axes land on their own gutter edge
            // instead of stacking all spines and ticks on the canvas boundary.
            let (spine_start, spine_end, tick_x_or_y) = match axis.edge {
                ParasiteEdge::Left => {
                    let edge_x = right;
                    (
                        Point::from_f32(edge_x, rect.y as f32),
                        Point::from_f32(edge_x, bottom),
                        edge_x,
                    )
                }
                ParasiteEdge::Right => {
                    let edge_x = rect.x as f32;
                    (
                        Point::from_f32(edge_x, rect.y as f32),
                        Point::from_f32(edge_x, bottom),
                        edge_x,
                    )
                }
                ParasiteEdge::Top => {
                    let edge_y = bottom;
                    (Point::from_f32(rect.x as f32, edge_y), Point::from_f32(right, edge_y), edge_y)
                }
                ParasiteEdge::Bottom => {
                    let edge_y = rect.y as f32;
                    (Point::from_f32(rect.x as f32, edge_y), Point::from_f32(right, edge_y), edge_y)
                }
            };
            context.draw_line(spine_start, spine_end, 1.0, chrome);

            let span = axis.maximum - axis.minimum;
            if axis.has_finite_range() && span > 0.0 {
                let steps = 4u32;
                for step in 0..=steps {
                    let fraction = step as f32 / steps as f32;
                    let value = axis.minimum + span * (step as f64 / steps as f64);
                    match axis.edge {
                        ParasiteEdge::Left => {
                            let y = canvas_top + (1.0 - fraction) * canvas_height;
                            context.draw_line(
                                Point::from_f32(tick_x_or_y - 4.0, y),
                                Point::from_f32(tick_x_or_y, y),
                                1.0,
                                chrome,
                            );
                            PARASITE_TICK_LABEL.with(|label| {
                                let mut label = label.borrow_mut();
                                label.clear();
                                let _ = write!(&mut *label, "{value:.1}");
                                let width = context.measure_text(&label, 9.0);
                                let x = (tick_x_or_y - 6.0 - width).max(rect.x as f32 + 14.0);
                                let text_y = clamp_label_y(y - 5.0, rect);
                                context.draw_text(
                                    &label,
                                    Point::from_f32(x, text_y),
                                    9.0,
                                    label_color,
                                );
                            });
                        }
                        ParasiteEdge::Right => {
                            let y = canvas_top + (1.0 - fraction) * canvas_height;
                            context.draw_line(
                                Point::from_f32(tick_x_or_y, y),
                                Point::from_f32(tick_x_or_y + 4.0, y),
                                1.0,
                                chrome,
                            );
                            PARASITE_TICK_LABEL.with(|label| {
                                let mut label = label.borrow_mut();
                                label.clear();
                                let _ = write!(&mut *label, "{value:.1}");
                                let width = context.measure_text(&label, 9.0);
                                let x = (tick_x_or_y + 6.0)
                                    .min(right - width - 14.0)
                                    .max(tick_x_or_y + 2.0);
                                let text_y = clamp_label_y(y - 5.0, rect);
                                context.draw_text(
                                    &label,
                                    Point::from_f32(x, text_y),
                                    9.0,
                                    label_color,
                                );
                            });
                        }
                        ParasiteEdge::Top => {
                            let x = canvas_left + fraction * canvas_width;
                            context.draw_line(
                                Point::from_f32(x, tick_x_or_y - 4.0),
                                Point::from_f32(x, tick_x_or_y),
                                1.0,
                                chrome,
                            );
                            PARASITE_TICK_LABEL.with(|label| {
                                let mut label = label.borrow_mut();
                                label.clear();
                                let _ = write!(&mut *label, "{value:.1}");
                                let width = context.measure_text(&label, 9.0);
                                let text_x = (x - width * 0.5)
                                    .clamp(rect.x as f32, (right - width).max(rect.x as f32));
                                let text_y = (rect.y + rect.height as i32 - 10) as f32;
                                context.draw_text(
                                    &label,
                                    Point::from_f32(text_x, text_y),
                                    9.0,
                                    label_color,
                                );
                            });
                        }
                        ParasiteEdge::Bottom => {
                            let x = canvas_left + fraction * canvas_width;
                            context.draw_line(
                                Point::from_f32(x, tick_x_or_y),
                                Point::from_f32(x, tick_x_or_y + 4.0),
                                1.0,
                                chrome,
                            );
                            PARASITE_TICK_LABEL.with(|label| {
                                let mut label = label.borrow_mut();
                                label.clear();
                                let _ = write!(&mut *label, "{value:.1}");
                                let width = context.measure_text(&label, 9.0);
                                let text_x = (x - width * 0.5)
                                    .clamp(rect.x as f32, (right - width).max(rect.x as f32));
                                let text_y = rect.y as f32 + 2.0;
                                context.draw_text(
                                    &label,
                                    Point::from_f32(text_x, text_y),
                                    9.0,
                                    label_color,
                                );
                            });
                        }
                    }
                }
            }

            // Side captions are rotated along their own gutter (left reads bottom-to-top, right
            // reads top-to-bottom); top/bottom captions sit at the outer end of the band so they
            // never collide with the first tick label.
            let label_width = context.measure_text(&axis.label, 10.0);
            let centre_y = rect.y as f32 + rect.height as f32 * 0.5;
            match axis.edge {
                ParasiteEdge::Left => {
                    let origin_x = rect.x as f32 + 8.0;
                    let origin_y = centre_y + label_width * 0.5 - 8.0;
                    context.draw_text_rotated(
                        &axis.label,
                        Point::from_f32(origin_x, origin_y),
                        -90.0,
                        10.0,
                        label_color,
                    );
                }
                ParasiteEdge::Right => {
                    let origin_x = right - 8.0;
                    let origin_y = centre_y - label_width * 0.5 - 8.0;
                    context.draw_text_rotated(
                        &axis.label,
                        Point::from_f32(origin_x, origin_y),
                        90.0,
                        10.0,
                        label_color,
                    );
                }
                ParasiteEdge::Top => {
                    let x = (right - label_width - 4.0).max(rect.x as f32 + 2.0);
                    context.draw_text(
                        &axis.label,
                        Point::from_f32(x, rect.y as f32 + 2.0),
                        10.0,
                        label_color,
                    );
                }
                ParasiteEdge::Bottom => {
                    let x = (right - label_width - 4.0).max(rect.x as f32 + 2.0);
                    let y = rect.y as f32 + rect.height as f32 - 12.0;
                    context.draw_text(&axis.label, Point::from_f32(x, y), 10.0, label_color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_parasite_relationship_management_tracks_ids_and_removal() {
        let mut plot = ParasitePlot::new(Rect::new(0, 0, 300, 200));
        let first = plot.attach_axis(ParasiteEdge::Left, "y2");
        let second = plot.attach_axis(ParasiteEdge::Right, "y3");
        let third = plot.attach_axis_with_range(ParasiteEdge::Bottom, "x2", -10.0, 10.0);
        assert_eq!(plot.axis_count(), 3);
        assert!(plot.has_axis(first));
        assert!(plot.has_axis(second));
        assert_eq!(plot.axis(third).expect("attached").minimum, -10.0);
        assert_eq!(plot.axis(third).expect("attached").maximum, 10.0);

        assert!(plot.remove_axis(second));
        assert!(!plot.remove_axis(second));
        assert_eq!(plot.axis_count(), 2);
        assert!(!plot.has_axis(second));
        assert!(plot.has_axis(first));
        assert!(plot.has_axis(third));

        // New attachments never reuse an id that was handed out before.
        let fourth = plot.attach_axis(ParasiteEdge::Top, "x3");
        assert_ne!(fourth, first);
        assert_ne!(fourth, second);

        plot.clear_axes();
        assert_eq!(plot.axis_count(), 0);
        assert!(plot.axes().is_empty());
    }

    #[test]
    fn draw_paints_ticks_and_numeric_labels_for_attached_ranges() {
        use crate::engine::svg::MemoryChartContext;

        let mut plot = ParasitePlot::new(Rect::new(0, 0, 240, 160));
        plot.attach_axis_with_range(ParasiteEdge::Left, "y2", 0.0, 100.0);
        let mut ctx = MemoryChartContext::default();
        plot.draw(&mut ctx);
        let texts: Vec<&String> =
            ctx.commands.iter().filter(|cmd| cmd.starts_with("text:")).collect();
        assert!(
            texts.iter().any(|cmd| cmd.starts_with("text:0.0@")),
            "the lower range end is labelled: {texts:?}"
        );
        assert!(
            texts.iter().any(|cmd| cmd.starts_with("text:100.0@")),
            "the upper range end is labelled: {texts:?}"
        );
        let tick_lines = ctx.commands.iter().filter(|cmd| cmd.starts_with("line:")).count();
        assert!(tick_lines >= 6, "axis line plus five tick marks expected: {tick_lines}");
    }

    #[test]
    fn canvas_and_axis_bands_are_outlined_not_filled() {
        use crate::engine::svg::MemoryChartContext;

        let mut plot = ParasitePlot::new(Rect::new(0, 0, 240, 160));
        plot.attach_axis_with_range(ParasiteEdge::Left, "y2", 0.0, 100.0);
        let mut ctx = MemoryChartContext::default();
        plot.draw(&mut ctx);
        assert!(
            !ctx.commands.iter().any(|cmd| cmd.starts_with("rect:")),
            "parasite chrome must be outlined so host plot content stays visible: {:?}",
            ctx.commands
        );
        assert!(
            ctx.commands.iter().any(|cmd| cmd.starts_with("path:")),
            "an outline path is expected for the shared canvas and axis band"
        );
    }

    #[test]
    fn stacked_axes_draw_ticks_on_their_own_inner_edges() {
        use crate::engine::svg::MemoryChartContext;

        let mut plot = ParasitePlot::new(Rect::new(0, 0, 400, 300));
        plot.set_gutter_width(40);
        plot.attach_axis_with_range(ParasiteEdge::Left, "left-inner", 0.0, 10.0);
        plot.attach_axis_with_range(ParasiteEdge::Left, "left-outer", 0.0, 20.0);
        plot.attach_axis_with_range(ParasiteEdge::Right, "right-inner", 0.0, 30.0);
        plot.attach_axis_with_range(ParasiteEdge::Right, "right-outer", 0.0, 40.0);
        plot.attach_axis_with_range(ParasiteEdge::Top, "top-inner", 0.0, 10.0);
        plot.attach_axis_with_range(ParasiteEdge::Top, "top-outer", 0.0, 20.0);
        let canvas = plot.layout().canvas;
        let mut ctx = MemoryChartContext::default();
        plot.draw(&mut ctx);

        let left_inner = canvas.x;
        let left_outer = canvas.x - 40;
        let right_inner = canvas.x + canvas.width as i32;
        let right_outer = right_inner + 40;
        let top_inner = canvas.y;
        let top_outer = canvas.y - 40;
        let has_line = |prefix: String| ctx.commands.iter().any(|cmd| cmd.starts_with(&prefix));
        assert!(has_line(format!("line:{},", left_inner - 4)), "inner left tick at canvas edge");
        assert!(has_line(format!("line:{},", left_outer - 4)), "outer left tick in its own gutter");
        assert!(has_line(format!("line:{},", right_inner)), "inner right tick at canvas edge");
        assert!(has_line(format!("line:{},", right_outer)), "outer right tick in its own gutter");
        assert!(
            ctx.commands
                .iter()
                .any(|cmd| cmd.starts_with("line:")
                    && cmd.contains(&format!(",{}->", top_inner - 4))),
            "inner top tick ends on the canvas edge"
        );
        assert!(
            ctx.commands
                .iter()
                .any(|cmd| cmd.starts_with("line:")
                    && cmd.contains(&format!(",{}->", top_outer - 4))),
            "outer top tick ends on its own gutter edge"
        );
    }

    #[test]
    fn side_captions_are_rotated_and_gutters_stay_unfilled() {
        use crate::engine::svg::SvgChartContext;

        let mut plot = ParasitePlot::new(Rect::new(0, 0, 320, 240));
        plot.attach_axis_with_range(ParasiteEdge::Left, "left-caption", 0.0, 10.0);
        plot.attach_axis_with_range(ParasiteEdge::Right, "right-caption", 0.0, 10.0);
        plot.attach_axis_with_range(ParasiteEdge::Top, "top-caption", 0.0, 10.0);
        plot.attach_axis_with_range(ParasiteEdge::Bottom, "bottom-caption", 0.0, 10.0);
        let mut ctx = SvgChartContext::new(320, 240);
        plot.draw(&mut ctx);
        let svg = ctx.to_svg_string();
        assert!(svg.contains("rotate(-90"), "left caption rotates bottom-to-top");
        assert!(svg.contains("rotate(90"), "right caption rotates top-to-bottom");
        for label in ["left-caption", "right-caption", "top-caption", "bottom-caption"] {
            assert!(svg.contains(label), "missing caption {label}");
        }
        assert!(!svg.contains("<rect"), "parasite chrome must never fill the canvas");
        assert!(svg.contains("<path"));
    }

    #[test]
    fn reversed_or_non_finite_axis_ranges_are_normalised() {
        let mut plot = ParasitePlot::new(Rect::new(0, 0, 200, 200));
        let reversed = plot.attach_axis_with_range(ParasiteEdge::Left, "a", 10.0, -5.0);
        let axis = plot.axis(reversed).expect("attached");
        assert_eq!(axis.minimum, -5.0);
        assert_eq!(axis.maximum, 10.0);
        assert!(axis.has_finite_range());

        let fallback =
            plot.attach_axis_with_range(ParasiteEdge::Left, "b", f64::NAN, f64::INFINITY);
        let axis = plot.axis(fallback).expect("attached");
        assert_eq!(axis.minimum, 0.0);
        assert_eq!(axis.maximum, 1.0);
    }

    #[test]
    fn multiple_axes_on_every_edge_share_one_canvas() {
        let mut plot = ParasitePlot::new(Rect::new(10, 20, 400, 300));
        plot.set_gutter_width(30);
        let left_a = plot.attach_axis(ParasiteEdge::Left, "left-a");
        let left_b = plot.attach_axis(ParasiteEdge::Left, "left-b");
        let right = plot.attach_axis(ParasiteEdge::Right, "right");
        let top = plot.attach_axis(ParasiteEdge::Top, "top");
        let bottom_a = plot.attach_axis(ParasiteEdge::Bottom, "bottom-a");
        let bottom_b = plot.attach_axis(ParasiteEdge::Bottom, "bottom-b");

        // Two left, one right, one top and two bottom gutters shrink the host by those bands.
        let canvas = plot.canvas_rect();
        assert_eq!(canvas, Rect::new(10 + 60, 20 + 30, 400 - 90, 300 - 90));

        let layout = plot.layout();
        assert_eq!(layout.canvas, canvas);
        assert_eq!(layout.axes.len(), 6);
        let rect_of = |id: usize| {
            layout.axes.iter().find(|placed| placed.id == id).expect("axis placed").rect
        };

        // Left axes stack outward: nearest to the canvas is left-a.
        let a = rect_of(left_a);
        let b = rect_of(left_b);
        assert_eq!(a, Rect::new(canvas.x - 30, canvas.y, 30, canvas.height));
        assert_eq!(b, Rect::new(canvas.x - 60, canvas.y, 30, canvas.height));

        let r = rect_of(right);
        assert_eq!(r, Rect::new(canvas.x + canvas.width as i32, canvas.y, 30, canvas.height));

        let t = rect_of(top);
        assert_eq!(t, Rect::new(canvas.x, canvas.y - 30, canvas.width, 30));

        // Bottom axes stack outward: nearest to the canvas is bottom-a.
        let ba = rect_of(bottom_a);
        let bb = rect_of(bottom_b);
        assert_eq!(ba, Rect::new(canvas.x, canvas.y + canvas.height as i32, canvas.width, 30));
        assert_eq!(bb, Rect::new(canvas.x, canvas.y + canvas.height as i32 + 30, canvas.width, 30));
    }

    #[test]
    fn without_axes_the_canvas_is_the_host_rect() {
        let plot = ParasitePlot::new(Rect::new(5, 6, 100, 80));
        assert_eq!(plot.canvas_rect(), Rect::new(5, 6, 100, 80));
        let layout = plot.layout();
        assert_eq!(layout.canvas, Rect::new(5, 6, 100, 80));
        assert!(layout.axes.is_empty());
    }

    #[test]
    fn drawing_with_many_axes_stays_inside_the_canvas() {
        use crate::engine::svg::SvgChartContext;

        let mut plot = ParasitePlot::new(Rect::new(0, 0, 320, 240));
        plot.set_gutter_width(24);
        plot.attach_axis(ParasiteEdge::Left, "y2");
        plot.attach_axis(ParasiteEdge::Left, "y3");
        plot.attach_axis(ParasiteEdge::Right, "y4");
        plot.attach_axis(ParasiteEdge::Top, "x2");
        plot.attach_axis(ParasiteEdge::Bottom, "x3");
        let mut context = SvgChartContext::new(320, 240);
        plot.draw(&mut context);
        let svg = context.to_svg_string();
        assert!(svg.contains("<path"));
        assert!(!svg.contains("<rect"), "parasite chrome must not fill the shared canvas");
        assert!(svg.contains("<text"));
        assert!(svg.contains("y2"));
    }
}
