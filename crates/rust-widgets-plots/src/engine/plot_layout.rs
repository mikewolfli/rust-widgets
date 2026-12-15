// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Five-region plot layout engine.
//!
//! A [`PlotLayout`] splits a bounding rectangle into five regions — title, footer,
//! legend, axis and canvas — and records the axis gaps (left/right/top/bottom)
//! allocated around the canvas for tick labels. Every subtraction is clamped and
//! saturating, so degenerate inputs (zero size, extremely narrow or wide bounds,
//! disabled title/legend) always produce a valid layout without overlapping
//! regions or overflowing integer arithmetic.

use rust_widgets::core::Rect;

/// Space reserved around the plot canvas for axis lines, ticks and labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AxisGaps {
    /// Left gap (vertical axis labels and ticks).
    pub left: u32,
    /// Right gap (secondary vertical axis).
    pub right: u32,
    /// Top gap (secondary horizontal axis).
    pub top: u32,
    /// Bottom gap (horizontal axis labels and ticks).
    pub bottom: u32,
}

impl AxisGaps {
    /// Total horizontal gap width (`left + right`).
    pub fn horizontal(&self) -> u32 {
        self.left.saturating_add(self.right)
    }

    /// Total vertical gap height (`top + bottom`).
    pub fn vertical(&self) -> u32 {
        self.top.saturating_add(self.bottom)
    }
}

/// Configuration for [`PlotLayout::compute`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlotLayoutConfig {
    /// Height of the title band when `has_title` is set.
    pub title_height: u32,
    /// Height of the footer band when `has_footer` is set.
    pub footer_height: u32,
    /// Preferred width of the legend column when `has_legend` is set.
    pub legend_width: u32,
    /// Preferred left axis gap.
    pub axis_left: u32,
    /// Preferred right axis gap.
    pub axis_right: u32,
    /// Preferred top axis gap.
    pub axis_top: u32,
    /// Preferred bottom axis gap.
    pub axis_bottom: u32,
    /// Whether a title band is reserved.
    pub has_title: bool,
    /// Whether a footer band is reserved.
    pub has_footer: bool,
    /// Whether a legend column is reserved.
    pub has_legend: bool,
    /// Whether axis gaps are reserved around the canvas.
    pub has_axes: bool,
}

impl Default for PlotLayoutConfig {
    fn default() -> Self {
        Self {
            title_height: 26,
            footer_height: 18,
            legend_width: 104,
            axis_left: 56,
            axis_right: 0,
            axis_top: 0,
            axis_bottom: 38,
            has_title: true,
            has_footer: false,
            has_legend: true,
            has_axes: true,
        }
    }
}

impl PlotLayoutConfig {
    /// Creates the default configuration (title, legend and axes enabled).
    pub fn new() -> Self {
        Self::default()
    }

    /// Disables the title band.
    pub fn without_title(mut self) -> Self {
        self.has_title = false;
        self
    }

    /// Disables the legend band.
    pub fn without_legend(mut self) -> Self {
        self.has_legend = false;
        self
    }

    /// Disables the axis gaps.
    pub fn without_axes(mut self) -> Self {
        self.has_axes = false;
        self
    }

    /// Enables the footer band with the configured height.
    pub fn with_footer(mut self, height: u32) -> Self {
        self.has_footer = true;
        self.footer_height = height;
        self
    }

    /// Builds the configuration with a title band of `height` pixels.
    pub fn with_title(mut self, height: u32) -> Self {
        self.has_title = true;
        self.title_height = height;
        self
    }

    /// Builds the configuration with a legend column of `width` pixels.
    pub fn with_legend(mut self, width: u32) -> Self {
        self.has_legend = true;
        self.legend_width = width;
        self
    }

    /// Builds the configuration with explicit axis gaps.
    pub fn with_axis_gaps(mut self, left: u32, right: u32, top: u32, bottom: u32) -> Self {
        self.has_axes = true;
        self.axis_left = left;
        self.axis_right = right;
        self.axis_top = top;
        self.axis_bottom = bottom;
        self
    }
}

/// Resolved positions for the five plot regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlotLayout {
    /// The full rectangle the layout was computed from.
    pub bounds: Rect,
    /// Title band at the top of `bounds`.
    pub title: Rect,
    /// Footer band at the bottom of `bounds`.
    pub footer: Rect,
    /// Legend column on the right side of the body.
    pub legend: Rect,
    /// Horizontal axis band directly below the canvas.
    pub axis: Rect,
    /// The inner plotting canvas.
    pub canvas: Rect,
    /// Axis gaps allocated around the canvas.
    pub axis_gaps: AxisGaps,
}

impl PlotLayout {
    /// Computes a five-region layout inside `bounds`.
    pub fn compute(bounds: Rect, config: PlotLayoutConfig) -> Self {
        let width = bounds.width;
        let height = bounds.height;

        let title_height = if config.has_title { config.title_height.min(height) } else { 0 };
        let footer_height = if config.has_footer {
            config.footer_height.min(height.saturating_sub(title_height))
        } else {
            0
        };
        let body_height = height.saturating_sub(title_height).saturating_sub(footer_height);
        let body_y = bounds.y.saturating_add(title_height as i32);
        let title = Rect::new(bounds.x, bounds.y, width, title_height);
        let footer =
            Rect::new(bounds.x, body_y.saturating_add(body_height as i32), width, footer_height);

        // Reserve at most two thirds of the width for the legend so an extremely
        // narrow or wide layout always leaves usable space for the canvas.
        let legend_width = if config.has_legend && width > 0 {
            config.legend_width.min(width.saturating_mul(2) / 3)
        } else {
            0
        };
        let plot_width = width.saturating_sub(legend_width);
        let legend = Rect::new(
            bounds.x.saturating_add(plot_width as i32),
            body_y,
            legend_width,
            body_height,
        );

        let axis_gaps = if config.has_axes && plot_width > 0 && body_height > 0 {
            let left = config.axis_left.min(plot_width / 3);
            let right = config.axis_right.min(plot_width.saturating_sub(left) / 2);
            let top = config.axis_top.min(body_height / 4);
            let bottom = config.axis_bottom.min(body_height.saturating_sub(top) / 3);
            AxisGaps { left, right, top, bottom }
        } else {
            AxisGaps::default()
        };

        let canvas_width =
            plot_width.saturating_sub(axis_gaps.left).saturating_sub(axis_gaps.right);
        let canvas_height =
            body_height.saturating_sub(axis_gaps.top).saturating_sub(axis_gaps.bottom);
        let canvas = Rect::new(
            bounds.x.saturating_add(axis_gaps.left as i32),
            body_y.saturating_add(axis_gaps.top as i32),
            canvas_width,
            canvas_height,
        );

        // The axis region is the bottom chrome band spanning the plot width; the
        // left gap is recorded separately in `axis_gaps.left`.
        let axis_y = body_y.saturating_add(body_height.saturating_sub(axis_gaps.bottom) as i32);
        let axis = Rect::new(bounds.x, axis_y, plot_width, axis_gaps.bottom);

        Self { bounds, title, footer, legend, axis, canvas, axis_gaps }
    }

    /// Convenience wrapper that computes a layout with the default configuration.
    pub fn new(bounds: Rect) -> Self {
        Self::compute(bounds, PlotLayoutConfig::default())
    }

    /// The left vertical-axis strip inside the body.
    pub fn y_axis_region(&self) -> Rect {
        let body_y = self.title.y.saturating_add(self.title.height as i32);
        let body_height =
            self.bounds.height.saturating_sub(self.title.height).saturating_sub(self.footer.height);
        Rect::new(self.bounds.x, body_y, self.axis_gaps.left, body_height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_within(bounds: Rect, rect: Rect) -> bool {
        let bx0 = bounds.x as i64;
        let by0 = bounds.y as i64;
        let bx1 = bx0 + bounds.width as i64;
        let by1 = by0 + bounds.height as i64;
        let x0 = rect.x as i64;
        let y0 = rect.y as i64;
        let x1 = x0 + rect.width as i64;
        let y1 = y0 + rect.height as i64;
        x0 >= bx0 && y0 >= by0 && x1 <= bx1 && y1 <= by1
    }

    fn rects_disjoint(a: Rect, b: Rect) -> bool {
        if a.width == 0 || a.height == 0 || b.width == 0 || b.height == 0 {
            return true;
        }
        let ax1 = a.x as i64 + a.width as i64;
        let ay1 = a.y as i64 + a.height as i64;
        let bx1 = b.x as i64 + b.width as i64;
        let by1 = b.y as i64 + b.height as i64;
        ax1 <= b.x as i64 || bx1 <= a.x as i64 || ay1 <= b.y as i64 || by1 <= a.y as i64
    }

    fn assert_valid(layout: &PlotLayout) {
        for region in [layout.title, layout.footer, layout.legend, layout.axis, layout.canvas] {
            assert!(
                rect_within(layout.bounds, region),
                "region {region:?} outside {:?}",
                layout.bounds
            );
        }
        assert!(rects_disjoint(layout.title, layout.canvas));
        assert!(rects_disjoint(layout.title, layout.legend));
        assert!(rects_disjoint(layout.footer, layout.canvas));
        assert!(rects_disjoint(layout.legend, layout.canvas));
        assert!(rects_disjoint(layout.axis, layout.canvas));
        assert!(rects_disjoint(layout.legend, layout.axis));
    }

    #[test]
    fn default_layout_has_all_five_regions() {
        let bounds = Rect::new(0, 0, 800, 600);
        let layout = PlotLayout::compute(bounds, PlotLayoutConfig::default());
        assert_valid(&layout);
        assert_eq!(layout.title.width, 800);
        assert_eq!(layout.title.height, 26);
        assert_eq!(layout.legend.width, 104);
        assert_eq!(layout.axis.height, 38);
        assert_eq!(layout.axis_gaps.left, 56);
        assert_eq!(layout.axis_gaps.bottom, 38);
        assert!(layout.canvas.width > 500);
        assert!(layout.canvas.height > 400);
        assert_eq!(layout.canvas.x, layout.axis_gaps.left as i32);
        assert_eq!(layout.canvas.y + layout.canvas.height as i32, layout.axis.y);
        assert_eq!(layout.canvas.x + layout.canvas.width as i32, layout.legend.x);
    }

    #[test]
    fn no_title_and_no_legend_expand_body() {
        let bounds = Rect::new(10, 20, 400, 300);
        let config = PlotLayoutConfig::default().without_title().without_legend();
        let layout = PlotLayout::compute(bounds, config);
        assert_valid(&layout);
        assert_eq!(layout.title.height, 0);
        assert_eq!(layout.legend.width, 0);
        assert_eq!(layout.canvas.x, bounds.x + layout.axis_gaps.left as i32);
        assert_eq!(layout.canvas.width, 400 - layout.axis_gaps.left);
    }

    #[test]
    fn extreme_narrow_and_zero_bounds_do_not_panic() {
        for (width, height) in [(0, 0), (1, 1), (8, 8), (3, 200), (200, 3)] {
            let bounds = Rect::new(0, 0, width, height);
            let layout = PlotLayout::compute(bounds, PlotLayoutConfig::default());
            assert_valid(&layout);
            assert_eq!(layout.canvas.width, layout.canvas.width.min(width));
            assert_eq!(layout.canvas.height, layout.canvas.height.min(height));
        }

        let zero = PlotLayout::compute(Rect::new(0, 0, 0, 0), PlotLayoutConfig::default());
        assert_eq!(zero.title.width, 0);
        assert_eq!(zero.legend.height, 0);
        assert_eq!(zero.canvas.width, 0);
        assert_eq!(zero.canvas.height, 0);
    }

    #[test]
    fn extreme_wide_bounds_stay_within_and_do_not_overflow() {
        let bounds = Rect::new(0, 0, 20_000, 40);
        let layout = PlotLayout::compute(bounds, PlotLayoutConfig::default());
        assert_valid(&layout);
        assert_eq!(layout.legend.width, 104);
        assert!(layout.bounds.width == 20_000);
        assert!(layout.axis_gaps.left <= 56);
    }

    #[test]
    fn footer_reduces_canvas_and_axis_regions_remain_disjoint() {
        let bounds = Rect::new(5, 5, 640, 480);
        let config = PlotLayoutConfig::default().with_footer(20);
        let layout = PlotLayout::compute(bounds, config);
        assert_valid(&layout);
        assert_eq!(layout.footer.height, 20);
        assert_eq!(layout.footer.y + layout.footer.height as i32, bounds.y + bounds.height as i32);
        assert!(layout.axis.y + layout.axis.height as i32 <= layout.footer.y);
    }
}
