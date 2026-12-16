// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart implementations: Line, Bar, Pie, Scatter, Area.
//!
//! # Which layer this is (principle #49)
//!
//! This module is the **data-model chart engine**: it owns the axis ranges, series model and the
//! `ChartType` superset (waterfall, candlestick, …), and the factory's generic `chart` kind builds
//! it (`chart_widgets/types.rs`). The per-kind widgets in this directory (`line_chart.rs`,
//! `bar_chart.rs`, `pie_chart.rs`) are the **control layer**: they publish capability properties and
//! events, and `data_binding/chart.rs` drives them. The two are not duplicates of one another — they
//! serve different consumers — so neither replaces the other; see `docs/issues/issue-20261111.md`
//! R-26 for the measurement that established this.

use crate::engine::types::*;
// svg used for chart rendering
use alloc::borrow::Cow;
use rust_widgets::core::{Color, Point, Rect};

/// How an axis maps data values to the plot area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisScale {
    /// Values map proportionally to their distance from the axis minimum (the historical mode).
    #[default]
    Linear,
    /// Values map by their logarithm, so equal ratios occupy equal lengths.
    Logarithmic,
}

/// Presentation settings for one numeric axis.
///
/// The default value is exactly the historical layout: a linear, forward axis whose
/// ticks are an equal division of the range. [`Self::auto_step`] and [`Self::step`]
/// only take effect when they are set, so an unconfigured chart is bit-identical to
/// the one this type was introduced beside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisConfig {
    /// The mapping from data values to plot fractions.
    pub scale: AxisScale,
    /// Whether the axis runs from its maximum to its minimum.
    pub reversed: bool,
    /// A manually fixed tick step, or `None` to derive one.
    pub step: Option<f64>,
    /// Whether to choose a 1-2-5 tick step when [`Self::step`] is `None`.
    pub auto_step: bool,
}

impl Default for AxisConfig {
    fn default() -> Self {
        Self { scale: AxisScale::Linear, reversed: false, step: None, auto_step: false }
    }
}

impl AxisConfig {
    /// Whether these settings ask for the historical equal-division linear axis.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The fraction of the plot axis at which `value` sits, in `0.0..=1.0` for an in-range
    /// value.
    ///
    /// A logarithmic axis needs a positive range. A non-positive bound would make the
    /// logarithm undefined, so such a request falls back to the linear mapping rather
    /// than producing `NaN` pixels.
    pub fn fraction(&self, value: f64, minimum: f64, maximum: f64) -> f64 {
        let span = maximum - minimum;
        if !span.is_finite() || span.abs() <= f64::EPSILON {
            return 0.0;
        }
        let raw = if self.scale == AxisScale::Logarithmic && minimum > 0.0 && maximum > 0.0 {
            let low = minimum.log10();
            let high = maximum.log10();
            if (high - low).abs() <= f64::EPSILON {
                0.0
            } else {
                let value = value.max(f64::MIN_POSITIVE);
                (value.log10() - low) / (high - low)
            }
        } else {
            (value - minimum) / span
        };
        if self.reversed {
            1.0 - raw
        } else {
            raw
        }
    }
}

/// The largest number of axis ticks [`axis_tick_values`] can produce.
pub const MAX_AXIS_TICKS: usize = 65;

/// Shared 1-2-5 tick-step algorithm from the parent core math (principle #54).
pub use rust_widgets::core::nice_tick_step;

/// Writes the tick values covering `minimum..=maximum` into `out`.
///
/// `tick_count` is the number of intervals (the historical meaning), so the
/// equal-division mode writes `tick_count + 1` values. A manually fixed
/// [`AxisConfig::step`] wins, then [`AxisConfig::auto_step`], then the historical
/// equal division. Returns the number of values written.
pub fn axis_tick_values(
    minimum: f64,
    maximum: f64,
    tick_count: usize,
    config: AxisConfig,
    out: &mut [f64],
) -> usize {
    if !minimum.is_finite() || !maximum.is_finite() || maximum <= minimum || out.is_empty() {
        return 0;
    }
    let tick_count = tick_count.max(2);

    if config.scale == AxisScale::Logarithmic && minimum > 0.0 && maximum > 0.0 {
        let mut written = 0usize;
        let low_exp = minimum.log10().floor() as i32;
        let high_exp = maximum.log10().ceil() as i32;
        let mut value = 10f64.powi(low_exp);
        while value <= maximum * (1.0 + 1e-12) && written < out.len() {
            for multiplier in [1.0, 2.0, 5.0] {
                let candidate = multiplier * value;
                if candidate < minimum * (1.0 - 1e-12) || candidate > maximum * (1.0 + 1e-12) {
                    continue;
                }
                if written > 0 && (out[written - 1] - candidate).abs() <= f64::EPSILON {
                    continue;
                }
                out[written] = candidate;
                written += 1;
                if written == out.len() {
                    break;
                }
            }
            if value > maximum {
                break;
            }
            value *= 10.0;
            if !value.is_finite() {
                break;
            }
        }
        // A range narrower than one complete decade can yield a single candidate; a
        // one-label axis is not a scale, so fall through to the linear rules.
        if written >= 2 {
            return written;
        }
        let _ = high_exp;
    }

    let step = match config.step {
        Some(step) if step.is_finite() && step > 0.0 => step,
        _ if config.auto_step => nice_tick_step(maximum - minimum, tick_count),
        _ => {
            let count = tick_count.min(out.len().saturating_sub(1));
            for (index, slot) in out.iter_mut().enumerate().take(count + 1) {
                *slot = minimum + (maximum - minimum) * index as f64 / count as f64;
            }
            return count + 1;
        }
    };

    let first = (minimum / step - 1e-9).ceil() * step;
    let mut written = 0usize;
    let mut value = first;
    while value <= maximum + step * 1e-9 && written < out.len() {
        out[written] = value;
        written += 1;
        value += step;
        if !value.is_finite() {
            break;
        }
    }
    // Always give the axis its lower bound when rounding produced nothing.
    if written == 0 {
        out[0] = minimum;
        written = 1;
    }
    written
}

/// Formats one axis tick value for display.
///
/// The historical equal-division path keeps its single decimal place; the
/// configured path scales the precision with the step so a `0.05` step does not
/// print three identical labels, and a logarithmic tick prints enough digits to be
/// distinguishable.
fn write_tick_value(
    out: &mut rust_widgets::compat::String,
    value: f64,
    step: f64,
    config: AxisConfig,
) {
    use core::fmt::Write as _;
    out.clear();
    if config.scale == AxisScale::Logarithmic {
        let magnitude = value.abs();
        if magnitude != 0.0 && (magnitude < 0.01 || magnitude >= 10_000.0) {
            let _ = write!(out, "{value:.3e}");
        } else if magnitude < 1.0 {
            let _ = write!(out, "{value:.3}");
        } else {
            let _ = write!(out, "{value:.1}");
        }
    } else if step < 1.0 && step > 0.0 {
        let decimals = (-step.log10().floor() as i32).clamp(1, 6) as usize;
        let _ = write!(out, "{:.*}", decimals, value);
    } else {
        let _ = write!(out, "{value:.1}");
    }
    // Qwt-style compact labels: whole numbers print as `0`, `20`, `80` rather than
    // `0.0`, and negative zero prints as `0`.
    if out.ends_with(".0") {
        out.truncate(out.len() - 2);
    }
    if out.as_str() == "-0" {
        out.clear();
        out.push('0');
    }
}

/// Draws a cartesian y axis with explicit scale, direction and tick-step settings.
///
/// [`draw_y_ticks`] is the historical entry point and keeps its equal-division
/// behaviour; this variant exists so a chart can opt into a logarithmic, reversed or
/// 1-2-5-stepped axis without changing any existing caller's picture.
pub fn draw_y_ticks_configured(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    min_y: f64,
    max_y: f64,
    tick_count: usize,
    config: AxisConfig,
    draw_grid: bool,
) {
    let (axis_color, label_color, grid_color) = axis_chrome();
    let mut values = [0.0f64; MAX_AXIS_TICKS];
    let count = axis_tick_values(min_y, max_y, tick_count, config, &mut values);
    if count == 0 {
        return;
    }
    let step = if count >= 2 { (values[1] - values[0]).abs() } else { 1.0 };
    let tick_spacing = if count >= 2 { layout.plot_h / (count - 1) as f32 } else { layout.plot_h };
    let label_line = layout.tick_label_height().max(1.0);
    let label_stride = if tick_spacing >= label_line {
        1
    } else {
        (label_line / tick_spacing.max(1.0)).ceil().max(1.0) as usize
    };
    for (index, &value) in values[..count].iter().enumerate() {
        let t = config.fraction(value, min_y, max_y) as f32;
        let y = layout.plot_y + layout.plot_h - t * layout.plot_h;
        if draw_grid {
            context.draw_line(
                Point::from_f32(layout.plot_x, y),
                Point::from_f32(layout.plot_x + layout.plot_w, y),
                1.0,
                grid_color,
            );
        }
        context.draw_line(
            Point::from_f32(layout.plot_x - 4.0, y),
            Point::from_f32(layout.plot_x, y),
            1.0,
            axis_color,
        );
        if index % label_stride != 0 {
            continue;
        }
        Y_TICK_LABEL.with(|label| {
            let mut label = label.borrow_mut();
            write_tick_value(&mut label, value, step, config);
            // Right-anchor the label on the plot's leading edge. The layout's left margin is
            // widened to the measured widest label, so the ink has to end where that column
            // ends (`plot_x - 4`); a fixed `plot_x - 44` left edge let a wide value paint over
            // the plot.
            let width = context.measure_text(&label, 10.0);
            context.draw_text(
                &label,
                Point::from_f32(layout.plot_x - 4.0 - width, y + 4.0),
                10.0,
                label_color,
            );
        });
    }
}

/// Draws a cartesian x axis with explicit scale, direction and tick-step settings.
///
/// The counterpart to [`draw_y_ticks_configured`]; [`draw_x_ticks`] remains the
/// historical entry point.
pub fn draw_x_ticks_configured(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    min_x: f64,
    max_x: f64,
    tick_count: usize,
    config: AxisConfig,
    draw_grid: bool,
) {
    let (axis_color, label_color, grid_color) = axis_chrome();
    let mut values = [0.0f64; MAX_AXIS_TICKS];
    let count = axis_tick_values(min_x, max_x, tick_count, config, &mut values);
    if count == 0 {
        return;
    }
    let step = if count >= 2 { (values[1] - values[0]).abs() } else { 1.0 };
    let mut last_label_right = f32::NEG_INFINITY;
    for &value in &values[..count] {
        let t = config.fraction(value, min_x, max_x) as f32;
        let x = layout.plot_x + t * layout.plot_w;
        if draw_grid {
            context.draw_line(
                Point::from_f32(x, layout.plot_y),
                Point::from_f32(x, layout.plot_y + layout.plot_h),
                1.0,
                grid_color,
            );
        }
        context.draw_line(
            Point::from_f32(x, layout.plot_y + layout.plot_h),
            Point::from_f32(x, layout.plot_y + layout.plot_h + 4.0),
            1.0,
            axis_color,
        );
        X_TICK_LABEL.with(|label| {
            let mut label = label.borrow_mut();
            write_tick_value(&mut label, value, step, config);
            let label_width = context.measure_text(&label, 10.0).max(10.0);
            let min_label_x = layout.plot_x;
            let max_label_x = (layout.plot_x + layout.plot_w - label_width).max(min_label_x);
            let label_x = (x - label_width / 2.0).clamp(min_label_x, max_label_x);
            // Thin colliding labels instead of overprinting them in narrow panels.
            if label_x < last_label_right + 4.0 {
                return;
            }
            last_label_right = label_x + label_width;
            let label_y = (layout.plot_y + layout.plot_h + 16.0)
                .min(layout.plot_y + layout.plot_h + layout.tick_label_height());
            context.draw_text(&label, Point::from_f32(label_x, label_y), 10.0, label_color);
        });
    }
}

/// A line chart: one polyline per series, drawn over shared cartesian axes.
///
/// Chart data lives in `ChartSeries` values added through the [`Chart`] trait;
/// the fields here are presentation settings only. Tick counts are a *minimum*
/// in effect — the drawing helpers raise anything below 2 so at least one
/// interior gridline exists.
///
pub struct LineChart {
    title: String,
    x_axis_label: String,
    y_axis_label: String,
    series: Vec<ChartSeries>,
    x_tick_count: usize,
    y_tick_count: usize,
    show_grid: bool,
    /// Data-space zoom window `(x, y, width, height)`, or `None` for the auto range.
    zoom: Option<(f64, f64, f64, f64)>,
    /// Pan applied to the zoom window, in data units.
    scroll: (f64, f64),
    /// Secondary axes attached to the plot edges.
    axes: Vec<(Axis, AxisEdge)>,
}
/// Common cartesian layout for line/bar style charts.
///
/// Computes where the plot area and legend column sit inside a widget's
/// rectangle, accounting for axis labels and legend presence. All values are in
/// device pixels (f32), in the same coordinate space as the `Rect` passed to
/// [`compute_cartesian_layout`].
///
pub struct CartesianLayout {
    plot_x: f32,
    plot_y: f32,
    plot_w: f32,
    plot_h: f32,
    legend_x: f32,
    legend_y: f32,
    /// Height of the band below the plot reserved for x-tick labels.
    ///
    /// Carried on the layout rather than recomputed at each label's call site: the band is
    /// what lets [`draw_x_ticks`] clamp its row **inside** the widget instead of drawing it
    /// at a fixed offset that assumed the margins were big enough.
    tick_label_height: f32,
}

impl CartesianLayout {
    /// Left edge of the plot area, in device pixels.
    pub fn plot_x(&self) -> f32 {
        self.plot_x
    }

    /// Top edge of the plot area, in device pixels.
    pub fn plot_y(&self) -> f32 {
        self.plot_y
    }

    /// Width of the plot area, in device pixels.
    pub fn plot_w(&self) -> f32 {
        self.plot_w
    }

    /// Height of the plot area, in device pixels.
    pub fn plot_h(&self) -> f32 {
        self.plot_h
    }

    /// Left edge of the legend column.
    pub fn legend_x(&self) -> f32 {
        self.legend_x
    }

    /// Top edge of the legend column.
    pub fn legend_y(&self) -> f32 {
        self.legend_y
    }

    /// Height of the x-tick label band below the plot area, in device pixels.
    pub fn tick_label_height(&self) -> f32 {
        self.tick_label_height
    }
}
/// The axis colours — tick, label and gridline — for the active appearance.
///
/// # Why these are derived rather than written
///
/// All four cartesian styles (`chart`, `bar_chart`, `line_chart` and the adapter path) drew
/// their axes from three fixed greys: a mid-grey axis line, a dark-grey tick label and a
/// near-white gridline. That is a light chart's palette. On the dark appearance the tick labels
/// rendered at **2.3:1** against the surface — technically present, practically unreadable — and
/// the gridlines, being the lightest element on screen, read as the most important thing in the
/// picture. Both inversions come from the same mistake: an appearance decision written as a
/// literal.
///
/// The three are now steps along the surface-to-ink axis, so the relationship between them
/// (labels strongest, gridlines faintest) is preserved on either surface. Only the *chrome* is
/// derived — a series colour is still whatever the caller supplied, because it identifies data
/// rather than framing it (rule #108, class ③).
pub(crate) fn axis_chrome() -> (Color, Color, Color) {
    axis_chrome_palette()
}

/// The surface/ink pair every chart's chrome derives from, read once per call.
fn axis_chrome_palette() -> (Color, Color, Color) {
    let (surface, ink) = rust_widgets::style::palette_shared()
        .map(|colors| (colors.background, colors.foreground))
        .unwrap_or((Color { r: 255, g: 255, b: 255, a: 255 }, Color { r: 0, g: 0, b: 0, a: 255 }));
    (surface.blend(&ink, 0.45), surface.blend(&ink, 0.70), surface.blend(&ink, 0.16))
}

/// Applies a data-space zoom window and pan to an auto-computed range.
///
/// The returned tuple is `(min_x, max_x, min_y, max_y)`. A window with a non-positive
/// extent is ignored rather than producing a collapsed plot.
fn apply_view(
    auto: (f64, f64, f64, f64),
    zoom: Option<(f64, f64, f64, f64)>,
    scroll: (f64, f64),
) -> (f64, f64, f64, f64) {
    let Some((x, y, width, height)) = zoom else {
        return auto;
    };
    if width <= 0.0 || height <= 0.0 || !x.is_finite() || !y.is_finite() {
        return auto;
    }
    (x + scroll.0, x + width + scroll.0, y + scroll.1, y + height + scroll.1)
}

/// Draws every secondary axis attached to a plot edge.
///
/// Each axis carries either its own range or follows the chart's resolved range. Ticks are
/// generated with the same five-step rule the primary axes use, so a secondary axis reads at
/// the same density.
fn draw_attached_axes(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    axes: &[(Axis, AxisEdge)],
    x_range: (f64, f64),
    y_range: (f64, f64),
) {
    for (axis, edge) in axes {
        let vertical = matches!(edge, AxisEdge::Left | AxisEdge::Right);
        let (low, high) = if vertical {
            (axis.minimum.unwrap_or(y_range.0), axis.maximum.unwrap_or(y_range.1))
        } else {
            (axis.minimum.unwrap_or(x_range.0), axis.maximum.unwrap_or(x_range.1))
        };
        let span = high - low;
        if !span.is_finite() || span.abs() <= f64::EPSILON {
            continue;
        }
        let color = axis_chrome_color(0.55);
        for step in 0..=4 {
            let value = low + span * f64::from(step) / 4.0;
            let (x, y) = match edge {
                AxisEdge::Left => (
                    layout.plot_x - 52.0,
                    layout.plot_y + layout.plot_h * (1.0 - step as f32 / 4.0) + 4.0,
                ),
                AxisEdge::Right => (
                    layout.plot_x + layout.plot_w + 6.0,
                    layout.plot_y + layout.plot_h * (1.0 - step as f32 / 4.0) + 4.0,
                ),
                AxisEdge::Top => (
                    layout.plot_x + layout.plot_w * (step as f32 / 4.0) - 10.0,
                    layout.plot_y - 14.0,
                ),
                AxisEdge::Bottom => (
                    layout.plot_x + layout.plot_w * (step as f32 / 4.0) - 10.0,
                    layout.plot_y + layout.plot_h + 18.0,
                ),
            };
            if vertical {
                Y_TICK_LABEL.with(|label| {
                    let mut label = label.borrow_mut();
                    label.clear();
                    let _ = core::fmt::Write::write_fmt(&mut *label, format_args!("{value:.1}"));
                    context.draw_text(&label, Point::from_f32(x, y), 9.0, color);
                });
            } else {
                X_TICK_LABEL.with(|label| {
                    let mut label = label.borrow_mut();
                    label.clear();
                    let _ = core::fmt::Write::write_fmt(&mut *label, format_args!("{value:.1}"));
                    context.draw_text(&label, Point::from_f32(x, y), 9.0, color);
                });
            }
        }
        if !axis.label.is_empty() {
            let (x, y) = match edge {
                AxisEdge::Left => (layout.plot_x - 54.0, layout.plot_y - 14.0),
                AxisEdge::Right => (layout.plot_x + layout.plot_w + 6.0, layout.plot_y - 14.0),
                AxisEdge::Top => (layout.plot_x, layout.plot_y - 30.0),
                AxisEdge::Bottom => (layout.plot_x, layout.plot_y + layout.plot_h + 34.0),
            };
            context.draw_text(&axis.label, Point::from_f32(x, y), 10.0, axis_chrome_color(0.45));
        }
    }
}

/// A single chrome colour stepped along the surface-to-ink axis, for callers that need
/// one of the three rather than all of them (a label, a border).
///
/// `axis_chrome` returns the trio a cartesian plot needs. A widget that only paints one
/// kind of chrome — `bar_chart`'s value labels, `pie_chart`'s outline — used to re-derive
/// the same blend locally, which is how the literal it replaced kept coming back in one
/// file at a time. This is the same derivation, named once (rule #51: a shared abstraction
/// earns its place by removing a real duplication, and this one removes four).
pub(crate) fn axis_chrome_color(strength: f32) -> Color {
    let (surface, ink) = rust_widgets::style::palette_shared()
        .map(|colors| (colors.background, colors.foreground))
        .unwrap_or((Color { r: 255, g: 255, b: 255, a: 255 }, Color { r: 0, g: 0, b: 0, a: 255 }));
    surface.blend(&ink, strength)
}

/// Computes the plot and legend placement for a chart occupying `rect`.
///
/// The margins are fixed constants chosen to fit axis labels and a legend
/// column; the booleans only select between the larger and smaller margin, they
/// do not measure the label text. `legend_items > 0` reserves a 170 px legend
/// column on the right, which is a large share of a narrow chart.
///
/// The plot dimensions are floored at `1.0` so a chart too small for its own
/// margins still yields a usable (if squashed) rectangle rather than a negative
/// or zero one.
pub fn compute_cartesian_layout(
    rect: Rect,
    has_x_label: bool,
    has_y_label: bool,
    legend_items: usize,
) -> CartesianLayout {
    compute_cartesian_layout_measured(rect, has_x_label, has_y_label, legend_items, 0.0)
}

/// [`compute_cartesian_layout`], widening the y-label column to fit `widest_y_label`.
///
/// # Why the width is a parameter rather than measured here
///
/// The engine has no text metrics of its own: the widget paints through a `ChartContext`
/// (or the SVG exporter through its own), and only that caller can measure a string with
/// the font the labels are really drawn in. The fixed 64 px column was sized for a
/// four-character label, so a wider value — `1,234,567`, a negative wide range — ran out of
/// the plot's own margin. The column only grows past that reservation (`+ 16 px` of gap),
/// so a chart with ordinary labels keeps exactly the geometry it had. A zero width means
/// "not measured" and leaves the default untouched.
pub fn compute_cartesian_layout_measured(
    rect: Rect,
    has_x_label: bool,
    has_y_label: bool,
    legend_items: usize,
    widest_y_label: f32,
) -> CartesianLayout {
    let measured_left = if widest_y_label > 0.0 { (widest_y_label + 16.0).max(0.0) } else { 0.0 };
    let left_margin = if has_y_label { measured_left.max(64.0) } else { 48.0 };
    let top_margin = 32.0;
    let bottom_margin = if has_x_label { 52.0 } else { 36.0 };
    // A fixed 170 px legend column swallowed the whole plot in a narrow panel (a
    // multi-plot figure cell is ~240 px wide, leaving a 6 px canvas). Scale the
    // column with the chart width, keeping enough room for a swatch and a label.
    let right_margin =
        if legend_items > 0 { (rect.width as f32 * 0.28).clamp(72.0, 150.0) } else { 20.0 };
    let plot_x = rect.x as f32 + left_margin;
    let plot_y = rect.y as f32 + top_margin;
    let plot_w = (rect.width as f32 - left_margin - right_margin).max(1.0);
    let plot_h = (rect.height as f32 - top_margin - bottom_margin).max(1.0);
    // The x-tick row starts 16 px below the plot and needs 12 px of line box. Telling the
    // layout that constant is what lets [`draw_x_ticks`] clamp its row inside the widget
    // instead of writing `+ 16.0` at the draw site and hoping the margin covered it.
    let tick_label_height = 12.0;
    CartesianLayout {
        plot_x,
        plot_y,
        plot_w,
        plot_h,
        legend_x: plot_x + plot_w + 12.0,
        legend_y: plot_y + 8.0,
        tick_label_height,
    }
}
/// Draws the x and y axis lines for a cartesian chart.
///
/// The axes are drawn along the left and bottom edges of the plot area, always
/// 1.0 px wide in a fixed grey. Tick marks, gridlines, and labels are drawn by
/// [`draw_y_ticks`] / [`draw_x_ticks`], not here.
/// Draws a chart title centred in the top band, aligned through [`ChartContext::text_line`].
pub fn draw_chart_title(context: &mut dyn ChartContext, title: &str, rect: Rect, color: Color) {
    if title.is_empty() || rect.width == 0 || rect.height == 0 {
        return;
    }
    let font_size = 14.0_f32;
    let band = Rect::new(rect.x, rect.y, rect.width, 28.min(rect.height));
    let width = context.measure_text(title, font_size);
    let x = rect.x as f32 + (rect.width as f32 - width).max(0.0) * 0.5;
    let line = context.text_line(band, font_size);
    context.draw_text(title, Point::from_f32(x, line.y as f32), font_size, color);
}

pub fn draw_cartesian_axes(context: &mut dyn ChartContext, layout: &CartesianLayout) {
    // # Why this reads `axis_chrome` rather than a literal
    //
    // The axes were the one piece of chart chrome this file still painted with a fixed mid-grey
    // (`Color { r: 90, g: 90, b: 90, a: 255 }`), which was written for a *light* chart and is
    // therefore nearly invisible on a dark one — the darkest possible axes on the darkest surface.
    // Every other consumer in the engine had already been moved onto `axis_chrome`
    // (`draw_y_ticks`/`draw_x_ticks`), so the axes were the remaining hole in an otherwise
    // consistent derivation, and the *control*-layer charts (`bar_chart`, `line_chart`,
    // `pie_chart`) had fixed this on their own paths without the engine following.
    let (axis_color, _label_color, _grid_color) = axis_chrome();
    context.draw_line(
        Point::from_f32(layout.plot_x, layout.plot_y + layout.plot_h),
        Point::from_f32(layout.plot_x + layout.plot_w, layout.plot_y + layout.plot_h),
        1.0,
        axis_color,
    );
    context.draw_line(
        Point::from_f32(layout.plot_x, layout.plot_y),
        Point::from_f32(layout.plot_x, layout.plot_y + layout.plot_h),
        1.0,
        axis_color,
    );
}
thread_local! {
    /// One reused label buffer for the y-axis ticks.
    ///
    /// The function's own local `String` grew once per frame (float formatting writes in parts),
    /// and this axis is drawn every frame; a thread-local buffer keeps the steady state at zero
    /// allocations. Separate buffers for y and x so neither can observe the other's borrow.
    static Y_TICK_LABEL: rust_widgets::compat::RefCell<rust_widgets::compat::String> =
        const { rust_widgets::compat::RefCell::new(rust_widgets::compat::String::new()) };
    /// One reused buffer for the legend's `+N more` row (CH2-03).
    ///
    /// Both legend entries points used to build a fresh `String` per frame while the legend
    /// overflowed, and one of them *said* it reused a buffer. This is the buffer both use.
    static LEGEND_SUMMARY: rust_widgets::compat::RefCell<rust_widgets::compat::String> =
        const { rust_widgets::compat::RefCell::new(rust_widgets::compat::String::new()) };
}

/// Draws value ticks and labels along the y axis.
///
/// `min_y` and `max_y` bound the *data* range, not the screen: `min_y` is placed
/// at the bottom of the plot and `max_y` at the top, with `tick_count + 1` ticks
/// (boundaries included). Labels are formatted to one decimal place, so a range
/// narrower than ~0.05 units will print repeated identical labels.
///
/// `tick_count` is clamped up to 2. When `draw_grid` is set, full-width
/// gridlines are drawn at each tick in addition to the tick marks.
pub fn draw_y_ticks(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    min_y: f64,
    max_y: f64,
    tick_count: usize,
    draw_grid: bool,
) {
    let tick_count = tick_count.max(2);
    // See `axis_chrome`: these three greys were written for a *light* chart, so on the dark
    // appearance the tick labels (`80,80,80` on an `18,18,18` surface) sat at 2.3:1 -- barely
    // legible -- while the near-white gridlines were the brightest thing in the picture.
    let (axis_color, label_color, grid_color) = axis_chrome();
    // A label is a full line box, so two labels whose ticks are closer than one line overlap and
    // the axis becomes an unreadable stack. That is not hypothetical: the demo's bar chart in a
    // short row drew "90.0/70.0/50.0/30.0/10.0" on top of each other. The gridlines stay at every
    // tick — they carry the scale — and only the **labels** are thinned, by the smallest stride
    // that keeps neighbouring ones a line apart.
    let tick_spacing =
        if tick_count == 0 { layout.plot_h } else { layout.plot_h / tick_count as f32 };
    let label_line = layout.tick_label_height().max(1.0);
    let label_stride = if tick_spacing >= label_line {
        1
    } else {
        (label_line / tick_spacing.max(1.0)).ceil().max(1.0) as usize
    };
    for tick in 0..=tick_count {
        let t = tick as f32 / tick_count as f32;
        let y = layout.plot_y + layout.plot_h - t * layout.plot_h;
        if draw_grid {
            context.draw_line(
                Point::from_f32(layout.plot_x, y),
                Point::from_f32(layout.plot_x + layout.plot_w, y),
                1.0,
                grid_color,
            );
        }
        context.draw_line(
            Point::from_f32(layout.plot_x - 4.0, y),
            Point::from_f32(layout.plot_x, y),
            1.0,
            axis_color,
        );
        let value = min_y + (max_y - min_y) * t as f64;
        if tick % label_stride != 0 {
            continue;
        }
        Y_TICK_LABEL.with(|label| {
            let mut label = label.borrow_mut();
            label.clear();
            let _ = core::fmt::Write::write_fmt(&mut *label, format_args!("{value:.1}"));
            // See `draw_y_ticks_configured`: the reserved y-label column ends at the plot's
            // leading edge, so the label is right-anchored there rather than started 44 px out.
            let width = context.measure_text(&label, 10.0);
            context.draw_text(
                &label,
                Point::from_f32(layout.plot_x - 4.0 - width, y + 4.0),
                10.0,
                label_color,
            );
        });
    }
}
thread_local! {
    /// One reused label buffer for the x-axis ticks; see [`Y_TICK_LABEL`] for why.
    static X_TICK_LABEL: rust_widgets::compat::RefCell<rust_widgets::compat::String> =
        const { rust_widgets::compat::RefCell::new(rust_widgets::compat::String::new()) };
}

/// Draws value ticks and labels along the x axis.
///
/// The x counterpart to [`draw_y_ticks`]: `min_x` at the left edge, `max_x` at
/// the right, `tick_count + 1` ticks, labels fixed to one decimal place, and an
/// upward tick mark at each position. `tick_count` is clamped up to 2; when
/// `draw_grid` is set, full-height gridlines are added.
pub fn draw_x_ticks(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    min_x: f64,
    max_x: f64,
    tick_count: usize,
    draw_grid: bool,
) {
    let tick_count = tick_count.max(2);
    // See `axis_chrome`: these three greys were written for a *light* chart, so on the dark
    // appearance the tick labels (`80,80,80` on an `18,18,18` surface) sat at 2.3:1 -- barely
    // legible -- while the near-white gridlines were the brightest thing in the picture.
    let (axis_color, label_color, grid_color) = axis_chrome();
    let step = if tick_count > 0 { (max_x - min_x).abs() / tick_count as f64 } else { 1.0 };
    let mut last_label_right = f32::NEG_INFINITY;
    for tick in 0..=tick_count {
        let t = tick as f32 / tick_count as f32;
        let x = layout.plot_x + t * layout.plot_w;
        if draw_grid {
            context.draw_line(
                Point::from_f32(x, layout.plot_y),
                Point::from_f32(x, layout.plot_y + layout.plot_h),
                1.0,
                grid_color,
            );
        }
        context.draw_line(
            Point::from_f32(x, layout.plot_y + layout.plot_h),
            Point::from_f32(x, layout.plot_y + layout.plot_h + 4.0),
            1.0,
            axis_color,
        );
        let value = min_x + (max_x - min_x) * t as f64;
        // The label is centred on its tick and clamped inside the **plot area's** own width.
        //
        // Two problems are fixed together here. The origin was `x - 12`, a fixed half-width
        // guess, so a value of `1000.0` (36 px wide) stuck out past the widget's right edge
        // while a narrow one floated left of its tick. And nothing bounded the band
        // vertically: `plot_y + plot_h + 16` is below the plot by construction, so a plot
        // that fills its control drew the axis row outside the control. Clamping both to the
        // layout means the row is inside the rectangle the layout reserved for it.
        // The right clamp subtracts the label's own width; clamping the *origin* to the plot's
        // right edge let the last tick's label start there and paint past both the margin and the
        // legend column.
        X_TICK_LABEL.with(|label| {
            let mut label = label.borrow_mut();
            write_tick_value(&mut label, value, step, AxisConfig::default());
            let label_width = context.measure_text(&label, 10.0).max(10.0);
            let min_x = layout.plot_x;
            let max_x = (layout.plot_x + layout.plot_w - label_width).max(min_x);
            let label_x = (x - label_width / 2.0).clamp(min_x, max_x);
            if label_x < last_label_right + 4.0 {
                return;
            }
            last_label_right = label_x + label_width;
            let label_y = (layout.plot_y + layout.plot_h + 16.0)
                .min(layout.plot_y + layout.plot_h + layout.tick_label_height());
            context.draw_text(&label, Point::from_f32(label_x, label_y), 10.0, label_color);
        });
    }
}
/// Draws the series legend to the right of the plot area.
///
/// Rows are spaced 18 px apart and the number of rows is derived from the plot
/// height, so a short chart silently shows fewer entries. When entries are
/// dropped, a single `"+N more"` summary line is drawn in the last row instead
/// of overrunning the widget. Labels are colour-swatched with a short line and
/// truncated via [`truncate_legend_label`]. Returns immediately for an empty
/// series list.
pub fn draw_legend(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    series: &[&ChartSeries],
) {
    draw_legend_rows(context, layout, series.iter().copied(), series.len());
}

/// Draws a legend from `(label, colour)` pairs.
///
/// The control-layer charts own their series as their own types, so they cannot hand the
/// engine a `ChartSeries`. They used to build one per series per frame purely to reach
/// [`draw_legend`], which allocated a `Vec<DataPoint>` that was then thrown away. This is the
/// same row layout over borrowed pairs, so the two entry points cannot disagree.
pub fn draw_legend_entries(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    entries: &[(&str, Color)],
) {
    draw_legend_entries_iter(context, layout, entries.iter().copied());
}

/// Draws a legend from any `(label, colour)` iterator.
///
/// The control-layer charts used to `collect()` their series into a `Vec` on every frame purely
/// to hand it here, so a static series list allocated once per paint. Passing the iterator keeps
/// the legend allocation-free (F-P13).
pub fn draw_legend_entries_iter<'a, I>(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    entries: I,
) where
    I: IntoIterator<Item = (&'a str, Color)>,
{
    let max_rows = ((layout.plot_h / 18.0).floor() as usize).max(1);
    let max_items = max_rows.saturating_sub(1).max(1);
    let mut cursor_y = layout.legend_y;
    let mut iter = entries.into_iter();
    for (name, color) in iter.by_ref().take(max_items) {
        context.draw_line(
            Point::from_f32(layout.legend_x, cursor_y),
            Point::from_f32(layout.legend_x + 20.0, cursor_y),
            3.0,
            color,
        );
        context.draw_text(
            truncate_legend_label(name, 20).as_ref(),
            Point::from_f32(layout.legend_x + 26.0, cursor_y + 4.0),
            11.0,
            axis_chrome_color(0.45),
        );
        cursor_y += 18.0;
    }
    let hidden = iter.count();
    if hidden > 0 {
        use core::fmt::Write as _;
        LEGEND_SUMMARY.with(|summary| {
            let mut summary = summary.borrow_mut();
            summary.clear();
            let _ = write!(summary, "+{hidden} more");
            context.draw_text(
                &summary,
                Point::from_f32(layout.legend_x + 26.0, cursor_y + 4.0),
                10.0,
                axis_chrome_color(0.45),
            );
        });
    }
}

/// Shared legend body: an iterator keeps the visible-series filter allocation-free.
///
/// The four cartesian charts previously collected `Vec<&ChartSeries>` on every paint
/// just to hand it to [`draw_legend`]. They now pass their filtered iterator here, so
/// a frame with a stable series list allocates nothing for the legend.
fn draw_legend_rows<'a>(
    context: &mut dyn ChartContext,
    layout: &CartesianLayout,
    series: impl Iterator<Item = &'a ChartSeries>,
    visible_count: usize,
) {
    if visible_count == 0 {
        return;
    }
    // Keep one legend row roughly every 18 px and reserve one row for overflow summary.
    let max_rows = ((layout.plot_h / 18.0).floor() as usize).max(1);
    let max_items = max_rows.saturating_sub(1).max(1);
    let max_label_chars = 20usize;
    let mut cursor_y = layout.legend_y;
    for item in series.take(max_items) {
        context.draw_line(
            Point::from_f32(layout.legend_x, cursor_y),
            Point::from_f32(layout.legend_x + 20.0, cursor_y),
            3.0,
            item.color,
        );
        context.draw_text(
            truncate_legend_label(&item.name, max_label_chars).as_ref(),
            Point::from_f32(layout.legend_x + 26.0, cursor_y + 4.0),
            11.0,
            axis_chrome_color(0.45),
        );
        cursor_y += 18.0;
    }
    let hidden = visible_count.saturating_sub(max_items);
    if hidden > 0 {
        // Reused buffer, not `format!`: this row repaints every frame while the
        // legend overflows, and the text never exceeds a handful of bytes (CH2-03).
        use core::fmt::Write as _;
        LEGEND_SUMMARY.with(|summary| {
            let mut summary = summary.borrow_mut();
            summary.clear();
            let _ = write!(summary, "+{hidden} more");
            context.draw_text(
                &summary,
                Point::from_f32(layout.legend_x + 26.0, cursor_y + 4.0),
                10.0,
                Color { r: 90, g: 90, b: 90, a: 255 },
            );
        });
    }
}
/// Truncates a legend label to at most `max_chars` **characters** (not bytes),
/// appending the shared `…` when it has to cut.
///
/// Delegates to [`rust_widgets::widget::text_utils::elide_end`], the crate's single
/// character-budget truncation primitive. The ellipsis is part of the budget, so the
/// result is at most `max_chars` characters; a label that already fits is borrowed,
/// which is the common case and allocates nothing per legend item per frame.
pub fn truncate_legend_label(label: &str, max_chars: usize) -> Cow<'_, str> {
    rust_widgets::widget::text_utils::elide_end(label, max_chars)
}

/// Builds the vertex ring approximating a pie/donut sector.
///
/// Shared by every pie renderer so the angular stepping and vertex ordering are
/// defined once. Returns `outer.into_iter().chain(inner.rev())` — one closed
/// polygon, wound consistently, which is what both the SVG backend and the
/// widget rasterizer need.
///
/// * `start_angle`/`end_angle` are radians, measured clockwise from 3 o'clock
///   (matching `cos`/`sin` and the convention already used by the widgets).
/// * `inner_radius` of `0.0` produces a solid wedge (apex at the center, with a
///   single vertex rather than a degenerate inner arc).
/// * `steps` is clamped so a sliver still gets a visible edge and a full circle
///   does not allocate unboundedly.
pub fn sector_polygon(
    center: Point,
    outer_radius: f32,
    inner_radius: f32,
    start_angle: f32,
    end_angle: f32,
    steps: u32,
) -> Vec<Point> {
    let mut vertices = Vec::new();
    sector_polygon_into(
        center,
        outer_radius,
        inner_radius,
        start_angle,
        end_angle,
        steps,
        &mut vertices,
    );
    vertices
}

/// [`sector_polygon`] into a caller-owned buffer, for the per-frame paint path.
///
/// A pie repaints every frame its hover or explode animation runs, and one sector per slice
/// meant one `Vec` per sector per frame. The buffer is cleared in place, so a settled repaint
/// allocates nothing after the first.
pub fn sector_polygon_into(
    center: Point,
    outer_radius: f32,
    inner_radius: f32,
    start_angle: f32,
    end_angle: f32,
    steps: u32,
    vertices: &mut Vec<Point>,
) {
    vertices.clear();
    let sweep = end_angle - start_angle;
    if sweep.abs() < f32::EPSILON || outer_radius <= 0.0 {
        return;
    }
    let steps = steps.clamp(3, 180);
    let cx = center.x as f32;
    let cy = center.y as f32;

    let point_at = |radius: f32, angle: f32| -> Point {
        Point {
            x: (cx + radius * angle.cos()).round() as i32,
            y: (cy + radius * angle.sin()).round() as i32,
        }
    };

    vertices.reserve((steps as usize + 1) * 2);

    // Outer arc, start -> end.
    for step in 0..=steps {
        let angle = start_angle + sweep * (step as f32 / steps as f32);
        vertices.push(point_at(outer_radius, angle));
    }

    if inner_radius > 0.0 {
        // Donut: return along the inner arc, end -> start, so the polygon closes.
        for step in (0..=steps).rev() {
            let angle = start_angle + sweep * (step as f32 / steps as f32);
            vertices.push(point_at(inner_radius, angle));
        }
    } else {
        // Solid wedge: the outer arc already returns to the center via the two
        // end vertices, so a single apex vertex completes the shape.
        vertices.push(Point { x: cx.round() as i32, y: cy.round() as i32 });
    }
}
impl LineChart {
    /// Create a new line chart
    pub fn new() -> Self {
        Self {
            title: String::new(),
            x_axis_label: String::new(),
            y_axis_label: String::new(),
            series: Vec::new(),
            x_tick_count: 5,
            y_tick_count: 5,
            show_grid: false,
            zoom: None,
            scroll: (0.0, 0.0),
            axes: Vec::new(),
        }
    }
    /// Configure x-axis tick density for line chart rendering.
    pub fn set_x_tick_count(&mut self, tick_count: usize) {
        self.x_tick_count = tick_count.clamp(2, 16);
    }
    /// Configure y-axis tick density for line chart rendering.
    pub fn set_y_tick_count(&mut self, tick_count: usize) {
        self.y_tick_count = tick_count.clamp(2, 16);
    }
    /// Enable or disable cartesian gridline rendering.
    pub fn set_grid_enabled(&mut self, enabled: bool) {
        self.show_grid = enabled;
    }
}
rust_widgets::impl_default_via_new!(LineChart);
impl Chart for LineChart {
    fn add_series(&mut self, series: ChartSeries) {
        self.series.push(series);
    }
    fn remove_series(&mut self, name: &str) {
        self.series.retain(|s| s.name != name);
    }
    fn clear_series(&mut self) {
        self.series.clear();
    }
    fn set_title(&mut self, title: String) {
        self.title = title;
    }
    fn set_x_axis_label(&mut self, label: String) {
        self.x_axis_label = label;
    }
    fn set_y_axis_label(&mut self, label: String) {
        self.y_axis_label = label;
    }
    fn zoom_in(&mut self, rect: Rect) -> bool {
        if rect.width == 0 || rect.height == 0 {
            return false;
        }
        self.zoom = Some((
            f64::from(rect.x),
            f64::from(rect.y),
            f64::from(rect.width),
            f64::from(rect.height),
        ));
        self.scroll = (0.0, 0.0);
        true
    }
    fn zoom_reset(&mut self) {
        self.zoom = None;
        self.scroll = (0.0, 0.0);
    }
    fn scroll(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            self.scroll.0 += dx;
            self.scroll.1 += dy;
        }
    }
    fn attach_axis(&mut self, axis: Axis, edge: AxisEdge) {
        self.axes.retain(|(_, existing)| *existing != edge);
        self.axes.push((axis, edge));
    }
    fn draw(&self, rect: Rect, context: &mut dyn ChartContext) {
        context.draw_rect(rect, axis_chrome_color(0.0));
        context.draw_text(
            &self.title,
            Point::new(rect.x + 8, rect.y + 16),
            14.0,
            axis_chrome_color(0.70),
        );
        let visible_count = self.series.iter().filter(|series| series.visible).count();
        let layout = compute_cartesian_layout(
            rect,
            !self.x_axis_label.is_empty(),
            !self.y_axis_label.is_empty(),
            visible_count,
        );
        draw_cartesian_axes(context, &layout);
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        for series in self.series.iter().filter(|series| series.visible) {
            for point in &series.data {
                min_x = min_x.min(point.x);
                max_x = max_x.max(point.x);
                min_y = min_y.min(point.y);
                max_y = max_y.max(point.y);
            }
        }
        if min_x == f64::MAX || min_y == f64::MAX {
            return;
        }
        let (min_x, max_x, min_y, max_y) =
            apply_view((min_x, max_x, min_y, max_y), self.zoom, self.scroll);
        let span_x = (max_x - min_x).max(f64::EPSILON);
        let span_y = (max_y - min_y).max(f64::EPSILON);
        draw_x_ticks(context, &layout, min_x, max_x, self.x_tick_count, self.show_grid);
        draw_y_ticks(context, &layout, min_y, max_y, self.y_tick_count, self.show_grid);
        if !self.x_axis_label.is_empty() {
            context.draw_text(
                &self.x_axis_label,
                Point::from_f32(
                    layout.plot_x + layout.plot_w * 0.5 - 28.0,
                    layout.plot_y + layout.plot_h + 36.0,
                ),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        if !self.y_axis_label.is_empty() {
            context.draw_text(
                &self.y_axis_label,
                Point::from_f32(layout.plot_x - 56.0, layout.plot_y - 10.0),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        for series in self.series.iter().filter(|series| series.visible) {
            if series.data.len() < 2 {
                continue;
            }
            for i in 1..series.data.len() {
                let p1 = &series.data[i - 1];
                let p2 = &series.data[i];
                let x1 = layout.plot_x + (((p1.x - min_x) / span_x) as f32) * layout.plot_w;
                let y1 = layout.plot_y + layout.plot_h
                    - (((p1.y - min_y) / span_y) as f32) * layout.plot_h;
                let x2 = layout.plot_x + (((p2.x - min_x) / span_x) as f32) * layout.plot_w;
                let y2 = layout.plot_y + layout.plot_h
                    - (((p2.y - min_y) / span_y) as f32) * layout.plot_h;
                context.draw_line(
                    Point::from_f32(x1, y1),
                    Point::from_f32(x2, y2),
                    2.0,
                    series.color,
                );
            }
        }
        draw_legend_rows(
            context,
            &layout,
            self.series.iter().filter(|series| series.visible),
            visible_count,
        );
        draw_attached_axes(context, &layout, &self.axes, (min_x, max_x), (min_y, max_y));
    }
}
/// Bar chart
pub struct BarChart {
    title: String,
    x_axis_label: String,
    y_axis_label: String,
    series: Vec<ChartSeries>,
    x_tick_count: usize,
    y_tick_count: usize,
    show_grid: bool,
    /// Data-space zoom window `(x, y, width, height)`, or `None` for the auto range.
    zoom: Option<(f64, f64, f64, f64)>,
    /// Pan applied to the zoom window, in data units.
    scroll: (f64, f64),
    /// Secondary axes attached to the plot edges.
    axes: Vec<(Axis, AxisEdge)>,
}
impl BarChart {
    /// Create a new bar chart
    pub fn new() -> Self {
        Self {
            title: String::new(),
            x_axis_label: String::new(),
            y_axis_label: String::new(),
            series: Vec::new(),
            x_tick_count: 5,
            y_tick_count: 5,
            show_grid: false,
            zoom: None,
            scroll: (0.0, 0.0),
            axes: Vec::new(),
        }
    }
    /// Configure x-axis tick density for bar chart rendering.
    pub fn set_x_tick_count(&mut self, tick_count: usize) {
        self.x_tick_count = tick_count.clamp(2, 16);
    }
    /// Configure y-axis tick density for bar chart rendering.
    pub fn set_y_tick_count(&mut self, tick_count: usize) {
        self.y_tick_count = tick_count.clamp(2, 16);
    }
    /// Enable or disable cartesian gridline rendering.
    pub fn set_grid_enabled(&mut self, enabled: bool) {
        self.show_grid = enabled;
    }
}
rust_widgets::impl_default_via_new!(BarChart);
impl Chart for BarChart {
    fn add_series(&mut self, series: ChartSeries) {
        self.series.push(series);
    }
    fn remove_series(&mut self, name: &str) {
        self.series.retain(|s| s.name != name);
    }
    fn clear_series(&mut self) {
        self.series.clear();
    }
    fn set_title(&mut self, title: String) {
        self.title = title;
    }
    fn set_x_axis_label(&mut self, label: String) {
        self.x_axis_label = label;
    }
    fn set_y_axis_label(&mut self, label: String) {
        self.y_axis_label = label;
    }
    fn zoom_in(&mut self, rect: Rect) -> bool {
        if rect.width == 0 || rect.height == 0 {
            return false;
        }
        self.zoom = Some((
            f64::from(rect.x),
            f64::from(rect.y),
            f64::from(rect.width),
            f64::from(rect.height),
        ));
        self.scroll = (0.0, 0.0);
        true
    }
    fn zoom_reset(&mut self) {
        self.zoom = None;
        self.scroll = (0.0, 0.0);
    }
    fn scroll(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            self.scroll.0 += dx;
            self.scroll.1 += dy;
        }
    }
    fn attach_axis(&mut self, axis: Axis, edge: AxisEdge) {
        self.axes.retain(|(_, existing)| *existing != edge);
        self.axes.push((axis, edge));
    }
    fn draw(&self, rect: Rect, context: &mut dyn ChartContext) {
        context.draw_rect(rect, axis_chrome_color(0.0));
        context.draw_text(
            &self.title,
            Point::new(rect.x + 8, rect.y + 16),
            14.0,
            axis_chrome_color(0.70),
        );
        let visible_count = self.series.iter().filter(|series| series.visible).count();
        let layout = compute_cartesian_layout(
            rect,
            !self.x_axis_label.is_empty(),
            !self.y_axis_label.is_empty(),
            visible_count,
        );
        // # Why the axes are drawn before the empty check
        //
        // This used to `return` here, before `draw_cartesian_axes`, so a bar chart with no series was
        // a bare plate with a title — no axes, no `"No data"`, nothing that says "a chart is here and
        // it has nothing to show". An empty chart that draws its frame and its axes reads as "no data
        // yet"; one that draws nothing reads as a rendering failure, which is the same distinction
        // the finance panes' M12 state draws. The other three engine charts (`LineChart`,
        // `ScatterChart`, `AreaChart`) already draw their axes first and then bail, so this also
        // removes the one inconsistency between them.
        draw_cartesian_axes(context, &layout);
        if visible_count == 0 {
            return;
        }
        let mut max_y = 1.0f64;
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut points_per_series = 0usize;
        for series in self.series.iter().filter(|series| series.visible) {
            points_per_series = points_per_series.max(series.data.len());
            for point in &series.data {
                max_y = max_y.max(point.y.max(1.0));
                min_x = min_x.min(point.x);
                max_x = max_x.max(point.x);
            }
        }
        if min_x == f64::MAX {
            return;
        }
        let (min_x, max_x, min_y, max_y) =
            apply_view((min_x, max_x, 0.0, max_y), self.zoom, self.scroll);
        let span_x = (max_x - min_x).max(f64::EPSILON);
        draw_x_ticks(context, &layout, min_x, max_x, self.x_tick_count, self.show_grid);
        draw_y_ticks(context, &layout, min_y, max_y, self.y_tick_count, self.show_grid);
        if !self.x_axis_label.is_empty() {
            context.draw_text(
                &self.x_axis_label,
                Point::from_f32(
                    layout.plot_x + layout.plot_w * 0.5 - 28.0,
                    layout.plot_y + layout.plot_h + 36.0,
                ),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        if !self.y_axis_label.is_empty() {
            context.draw_text(
                &self.y_axis_label,
                Point::from_f32(layout.plot_x - 56.0, layout.plot_y - 10.0),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        let point_slots = points_per_series.max(1) * visible_count;
        let bar_width = (layout.plot_w / (point_slots as f32 + 1.0)).clamp(4.0, 24.0);
        for (series_index, series) in self.series.iter().filter(|series| series.visible).enumerate()
        {
            for point in &series.data {
                let base_x = layout.plot_x
                    + (((point.x - min_x) / span_x) as f32) * (layout.plot_w - bar_width);
                let x = base_x + series_index as f32 * bar_width;
                let bar_h = (((point.y - min_y) / (max_y - min_y).max(f64::EPSILON))
                    * layout.plot_h as f64) as u32;
                let bar = Rect {
                    x: x as i32,
                    y: (layout.plot_y + layout.plot_h) as i32 - bar_h as i32,
                    width: bar_width.max(1.0) as u32,
                    height: bar_h,
                };
                context.draw_rect(bar, series.color);
            }
        }
        draw_legend_rows(
            context,
            &layout,
            self.series.iter().filter(|series| series.visible),
            visible_count,
        );
        draw_attached_axes(context, &layout, &self.axes, (min_x, max_x), (min_y, max_y));
    }
}
/// Pie chart
pub struct PieChart {
    title: String,
    series: Vec<ChartSeries>,
}
impl PieChart {
    /// Create a new pie chart
    pub fn new() -> Self {
        Self { title: String::new(), series: Vec::new() }
    }
    /// Return a color from a preset palette based on index.
    fn palette_color(index: usize) -> Color {
        const PALETTE: &[Color] = &[
            Color { r: 255, g: 99, b: 132, a: 255 },  // rose
            Color { r: 54, g: 162, b: 235, a: 255 },  // blue
            Color { r: 255, g: 206, b: 86, a: 255 },  // yellow
            Color { r: 75, g: 192, b: 192, a: 255 },  // teal
            Color { r: 153, g: 102, b: 255, a: 255 }, // purple
            Color { r: 255, g: 159, b: 64, a: 255 },  // orange
            Color { r: 46, g: 204, b: 113, a: 255 },  // green
            Color { r: 231, g: 76, b: 60, a: 255 },   // red
        ];
        PALETTE[index % PALETTE.len()]
    }
}
rust_widgets::impl_default_via_new!(PieChart);
impl Chart for PieChart {
    fn add_series(&mut self, series: ChartSeries) {
        self.series.push(series);
    }
    fn remove_series(&mut self, name: &str) {
        self.series.retain(|s| s.name != name);
    }
    fn clear_series(&mut self) {
        self.series.clear();
    }
    fn set_title(&mut self, title: String) {
        self.title = title;
    }
    fn set_x_axis_label(&mut self, label: String) {
        log::debug!(
            "[chart] PieChart.set_x_axis_label ignored: pie charts have no x-axis (label='{label}')"
        );
    }
    fn set_y_axis_label(&mut self, label: String) {
        log::debug!(
            "[chart] PieChart.set_y_axis_label ignored: pie charts have no y-axis (label='{label}')"
        );
    }
    fn draw(&self, rect: Rect, context: &mut dyn ChartContext) {
        // Draw title at the top
        //
        // Centred in the title band through the shared primitive: a glyph origin is the
        // box's top-left edge, so the previous `rect.y + rect.height / 2` put that edge on
        // the band's middle line and drew the title half a line low.
        let title_font_size = 14.0;
        let title_band = Rect { x: rect.x, y: rect.y, width: rect.width, height: 28 };
        let title_line = context.text_line(title_band, title_font_size);
        context.draw_text(
            &self.title,
            Point::new(title_band.x + 8, title_line.y),
            title_font_size,
            axis_chrome_color(0.70),
        );
        let center =
            Point { x: rect.x + rect.width as i32 / 2, y: rect.y + rect.height as i32 / 2 };
        let radius = (rect.width.min(rect.height) as f64 / 2.5) as u32;
        let total: f64 =
            self.series.iter().filter(|s| s.visible).flat_map(|s| &s.data).map(|d| d.y).sum();
        if total <= 0.0 {
            return;
        }
        let mut start_angle: f64 = -90.0; // Start from top (12 o'clock)
        let mut sector_index: usize = 0;
        for series in &self.series {
            if !series.visible {
                continue;
            }
            for point in &series.data {
                let sweep = (point.y / total) * 360.0;
                if sweep <= 0.0 {
                    continue;
                }
                // Pick a distinct color per sector from the palette
                let sector_color = Self::palette_color(sector_index);
                sector_index += 1;
                // Sector geometry comes from the shared builder so the SVG path
                // and the widget rasterizer cannot diverge.
                let cx = center.x as f64;
                let cy = center.y as f64;
                let r = radius as f64;
                let sweep_deg = sweep as f32;
                let start_rad = (start_angle as f32).to_radians();
                let end_rad = start_rad + sweep_deg.to_radians();
                let vertices = sector_polygon(
                    Point { x: cx as i32, y: cy as i32 },
                    r as f32,
                    0.0,
                    start_rad,
                    end_rad,
                    (sweep.abs().ceil() as u32).clamp(3, 90),
                );
                if !vertices.is_empty() {
                    context.draw_polygon(&vertices, sector_color);
                }
                start_angle += sweep;
            }
        }
    }
}
/// Scatter plot chart
pub struct ScatterChart {
    title: String,
    x_axis_label: String,
    y_axis_label: String,
    series: Vec<ChartSeries>,
    x_tick_count: usize,
    y_tick_count: usize,
    show_grid: bool,
    point_radius: f32,
    /// Data-space zoom window `(x, y, width, height)`, or `None` for the auto range.
    zoom: Option<(f64, f64, f64, f64)>,
    /// Pan applied to the zoom window, in data units.
    scroll: (f64, f64),
    /// Secondary axes attached to the plot edges.
    axes: Vec<(Axis, AxisEdge)>,
}
impl ScatterChart {
    /// Create a new scatter plot chart
    pub fn new() -> Self {
        Self {
            title: String::new(),
            x_axis_label: String::new(),
            y_axis_label: String::new(),
            series: Vec::new(),
            x_tick_count: 5,
            y_tick_count: 5,
            show_grid: false,
            point_radius: 4.0,
            zoom: None,
            scroll: (0.0, 0.0),
            axes: Vec::new(),
        }
    }
    /// Configure x-axis tick density
    pub fn set_x_tick_count(&mut self, tick_count: usize) {
        self.x_tick_count = tick_count.clamp(2, 16);
    }
    /// Configure y-axis tick density
    pub fn set_y_tick_count(&mut self, tick_count: usize) {
        self.y_tick_count = tick_count.clamp(2, 16);
    }
    /// Enable or disable grid rendering
    pub fn set_grid_enabled(&mut self, enabled: bool) {
        self.show_grid = enabled;
    }
    /// Set point radius
    pub fn set_point_radius(&mut self, radius: f32) {
        self.point_radius = radius.max(1.0);
    }
}
rust_widgets::impl_default_via_new!(ScatterChart);
impl Chart for ScatterChart {
    fn add_series(&mut self, series: ChartSeries) {
        self.series.push(series);
    }
    fn remove_series(&mut self, name: &str) {
        self.series.retain(|s| s.name != name);
    }
    fn clear_series(&mut self) {
        self.series.clear();
    }
    fn set_title(&mut self, title: String) {
        self.title = title;
    }
    fn set_x_axis_label(&mut self, label: String) {
        self.x_axis_label = label;
    }
    fn set_y_axis_label(&mut self, label: String) {
        self.y_axis_label = label;
    }
    fn zoom_in(&mut self, rect: Rect) -> bool {
        if rect.width == 0 || rect.height == 0 {
            return false;
        }
        self.zoom = Some((
            f64::from(rect.x),
            f64::from(rect.y),
            f64::from(rect.width),
            f64::from(rect.height),
        ));
        self.scroll = (0.0, 0.0);
        true
    }
    fn zoom_reset(&mut self) {
        self.zoom = None;
        self.scroll = (0.0, 0.0);
    }
    fn scroll(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            self.scroll.0 += dx;
            self.scroll.1 += dy;
        }
    }
    fn attach_axis(&mut self, axis: Axis, edge: AxisEdge) {
        self.axes.retain(|(_, existing)| *existing != edge);
        self.axes.push((axis, edge));
    }
    fn draw(&self, rect: Rect, context: &mut dyn ChartContext) {
        context.draw_rect(rect, axis_chrome_color(0.0));
        context.draw_text(
            &self.title,
            Point::new(rect.x + 8, rect.y + 16),
            14.0,
            axis_chrome_color(0.70),
        );
        let visible_count = self.series.iter().filter(|series| series.visible).count();
        let layout = compute_cartesian_layout(
            rect,
            !self.x_axis_label.is_empty(),
            !self.y_axis_label.is_empty(),
            visible_count,
        );
        draw_cartesian_axes(context, &layout);
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;
        for series in self.series.iter().filter(|series| series.visible) {
            for point in &series.data {
                min_x = min_x.min(point.x);
                max_x = max_x.max(point.x);
                min_y = min_y.min(point.y);
                max_y = max_y.max(point.y);
            }
        }
        if min_x == f64::MAX || min_y == f64::MAX {
            return;
        }
        let (min_x, max_x, min_y, max_y) =
            apply_view((min_x, max_x, min_y, max_y), self.zoom, self.scroll);
        let span_x = (max_x - min_x).max(f64::EPSILON);
        let span_y = (max_y - min_y).max(f64::EPSILON);
        draw_x_ticks(context, &layout, min_x, max_x, self.x_tick_count, self.show_grid);
        draw_y_ticks(context, &layout, min_y, max_y, self.y_tick_count, self.show_grid);
        if !self.x_axis_label.is_empty() {
            context.draw_text(
                &self.x_axis_label,
                Point::from_f32(
                    layout.plot_x + layout.plot_w * 0.5 - 28.0,
                    layout.plot_y + layout.plot_h + 36.0,
                ),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        if !self.y_axis_label.is_empty() {
            context.draw_text(
                &self.y_axis_label,
                Point::from_f32(layout.plot_x - 56.0, layout.plot_y - 10.0),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        for series in self.series.iter().filter(|series| series.visible) {
            for point in &series.data {
                let x = layout.plot_x + (((point.x - min_x) / span_x) as f32) * layout.plot_w;
                let y = layout.plot_y + layout.plot_h
                    - (((point.y - min_y) / span_y) as f32) * layout.plot_h;
                context.draw_circle(
                    Point { x: x as i32, y: y as i32 },
                    self.point_radius,
                    series.color,
                );
            }
        }
        draw_legend_rows(
            context,
            &layout,
            self.series.iter().filter(|series| series.visible),
            visible_count,
        );
        draw_attached_axes(context, &layout, &self.axes, (min_x, max_x), (min_y, max_y));
    }
}
/// Area chart
pub struct AreaChart {
    title: String,
    x_axis_label: String,
    y_axis_label: String,
    series: Vec<ChartSeries>,
    x_tick_count: usize,
    y_tick_count: usize,
    show_grid: bool,
    stacked: bool,
    /// Data-space zoom window `(x, y, width, height)`, or `None` for the auto range.
    zoom: Option<(f64, f64, f64, f64)>,
    /// Pan applied to the zoom window, in data units.
    scroll: (f64, f64),
    /// Secondary axes attached to the plot edges.
    axes: Vec<(Axis, AxisEdge)>,
}
impl AreaChart {
    /// Create a new area chart
    pub fn new() -> Self {
        Self {
            title: String::new(),
            x_axis_label: String::new(),
            y_axis_label: String::new(),
            series: Vec::new(),
            x_tick_count: 5,
            y_tick_count: 5,
            show_grid: false,
            stacked: false,
            zoom: None,
            scroll: (0.0, 0.0),
            axes: Vec::new(),
        }
    }
    /// Configure x-axis tick density
    pub fn set_x_tick_count(&mut self, tick_count: usize) {
        self.x_tick_count = tick_count.clamp(2, 16);
    }
    /// Configure y-axis tick density
    pub fn set_y_tick_count(&mut self, tick_count: usize) {
        self.y_tick_count = tick_count.clamp(2, 16);
    }
    /// Enable or disable grid rendering
    pub fn set_grid_enabled(&mut self, enabled: bool) {
        self.show_grid = enabled;
    }
    /// Set stacked mode
    pub fn set_stacked(&mut self, stacked: bool) {
        self.stacked = stacked;
    }
}
rust_widgets::impl_default_via_new!(AreaChart);

/// The largest buffer a scratch pool may retain, in elements.
///
/// A one-off chart with a million points must not pin megabytes on the UI thread for the rest of
/// the process; past this size the buffer is dropped and the next draw allocates once more.
const AREA_SCRATCH_MAX: usize = 1 << 16;

thread_local! {
    /// Stacked totals, reused for the accumulation pass (R5-02).
    static AREA_STACK_SCRATCH: rust_widgets::compat::RefCell<Option<Vec<f64>>> =
        const { rust_widgets::compat::RefCell::new(None) };
    /// Polygon vertices, reused across series and frames (R5-02).
    static AREA_POLYGON_SCRATCH: rust_widgets::compat::RefCell<Option<Vec<Point>>> =
        const { rust_widgets::compat::RefCell::new(None) };
}

/// A scratch vector borrowed from a thread-local pool and returned when dropped.
///
/// `Drop` returns the allocation even when [`AreaChart::draw`] takes its early `return`, so the
/// buffer cannot be lost from the pool. A nested draw on the same thread finds the slot empty and
/// uses a local vector instead: that costs one allocation in the re-entrant case and can never
/// panic on a `RefCell` borrow, because the borrow is never held across a `ChartContext` call.
struct PooledVec<T: 'static> {
    buffer: Vec<T>,
    slot: &'static std::thread::LocalKey<rust_widgets::compat::RefCell<Option<Vec<T>>>>,
    max: usize,
}

impl<T: 'static> PooledVec<T> {
    fn take(
        slot: &'static std::thread::LocalKey<rust_widgets::compat::RefCell<Option<Vec<T>>>>,
        max: usize,
    ) -> Self {
        let buffer = slot
            .try_with(|cell| cell.try_borrow_mut().ok().and_then(|mut pooled| pooled.take()))
            .ok()
            .flatten()
            .unwrap_or_default();
        Self { buffer, slot, max }
    }
}

impl<T: 'static> core::ops::Deref for PooledVec<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Self::Target {
        &self.buffer
    }
}

impl<T: 'static> core::ops::DerefMut for PooledVec<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.buffer
    }
}

impl<T: 'static> Drop for PooledVec<T> {
    fn drop(&mut self) {
        let buffer = core::mem::take(&mut self.buffer);
        if buffer.capacity() > self.max {
            return;
        }
        let _ = self.slot.try_with(move |cell| {
            if let Ok(mut pooled) = cell.try_borrow_mut() {
                // A nested draw may have returned a buffer first; keep the larger allocation.
                if pooled.as_ref().is_none_or(|held| buffer.capacity() > held.capacity()) {
                    *pooled = Some(buffer);
                }
            }
        });
    }
}

impl Chart for AreaChart {
    fn add_series(&mut self, series: ChartSeries) {
        self.series.push(series);
    }
    fn remove_series(&mut self, name: &str) {
        self.series.retain(|s| s.name != name);
    }
    fn clear_series(&mut self) {
        self.series.clear();
    }
    fn set_title(&mut self, title: String) {
        self.title = title;
    }
    fn set_x_axis_label(&mut self, label: String) {
        self.x_axis_label = label;
    }
    fn set_y_axis_label(&mut self, label: String) {
        self.y_axis_label = label;
    }
    fn zoom_in(&mut self, rect: Rect) -> bool {
        if rect.width == 0 || rect.height == 0 {
            return false;
        }
        self.zoom = Some((
            f64::from(rect.x),
            f64::from(rect.y),
            f64::from(rect.width),
            f64::from(rect.height),
        ));
        self.scroll = (0.0, 0.0);
        true
    }
    fn zoom_reset(&mut self) {
        self.zoom = None;
        self.scroll = (0.0, 0.0);
    }
    fn scroll(&mut self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            self.scroll.0 += dx;
            self.scroll.1 += dy;
        }
    }
    fn attach_axis(&mut self, axis: Axis, edge: AxisEdge) {
        self.axes.retain(|(_, existing)| *existing != edge);
        self.axes.push((axis, edge));
    }
    fn draw(&self, rect: Rect, context: &mut dyn ChartContext) {
        context.draw_rect(rect, axis_chrome_color(0.0));
        context.draw_text(
            &self.title,
            Point::new(rect.x + 8, rect.y + 16),
            14.0,
            axis_chrome_color(0.70),
        );
        let visible_count = self.series.iter().filter(|series| series.visible).count();
        let layout = compute_cartesian_layout(
            rect,
            !self.x_axis_label.is_empty(),
            !self.y_axis_label.is_empty(),
            visible_count,
        );
        draw_cartesian_axes(context, &layout);
        let max_len = self
            .series
            .iter()
            .filter(|series| series.visible)
            .map(|s| s.data.len())
            .max()
            .unwrap_or(0);
        let mut min_x = f64::MAX;
        let mut max_x = f64::MIN;
        let mut min_y = f64::MAX;
        let mut max_y = f64::MIN;

        // Pooled buffers: see `PooledVec` (R5-02). The stacking pass fills the first one with
        // totals for the bounds calculation, then reuses it for the running accumulation.
        let mut totals = PooledVec::take(&AREA_STACK_SCRATCH, AREA_SCRATCH_MAX);

        if self.stacked {
            totals.clear();
            totals.resize(max_len, 0.0);
            for series in self.series.iter().filter(|series| series.visible) {
                for (i, point) in series.data.iter().enumerate() {
                    if !point.x.is_finite() || !point.y.is_finite() {
                        continue;
                    }
                    min_x = min_x.min(point.x);
                    max_x = max_x.max(point.x);
                    totals[i] += point.y;
                }
            }
            min_y = 0.0;
            for &sy in totals.iter() {
                min_y = min_y.min(sy);
                max_y = max_y.max(sy);
            }
            if max_y <= min_y {
                max_y = min_y + 1.0;
            }
        } else {
            for series in self.series.iter().filter(|series| series.visible) {
                for point in &series.data {
                    if !point.x.is_finite() || !point.y.is_finite() {
                        continue;
                    }
                    min_x = min_x.min(point.x);
                    max_x = max_x.max(point.x);
                    min_y = min_y.min(point.y);
                    max_y = max_y.max(point.y);
                }
            }
        }
        if min_x == f64::MAX || min_y == f64::MAX {
            return;
        }
        let (min_x, max_x, min_y, max_y) =
            apply_view((min_x, max_x, min_y, max_y), self.zoom, self.scroll);
        let span_x = (max_x - min_x).max(f64::EPSILON);
        let span_y = (max_y - min_y).max(f64::EPSILON);
        draw_x_ticks(context, &layout, min_x, max_x, self.x_tick_count, self.show_grid);
        draw_y_ticks(context, &layout, min_y, max_y, self.y_tick_count, self.show_grid);
        if !self.x_axis_label.is_empty() {
            context.draw_text(
                &self.x_axis_label,
                Point::from_f32(
                    layout.plot_x + layout.plot_w * 0.5 - 28.0,
                    layout.plot_y + layout.plot_h + 36.0,
                ),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        if !self.y_axis_label.is_empty() {
            context.draw_text(
                &self.y_axis_label,
                Point::from_f32(layout.plot_x - 56.0, layout.plot_y - 10.0),
                11.0,
                axis_chrome_color(0.45),
            );
        }
        let baseline = layout.plot_y + layout.plot_h;
        // Accumulated y-values for stacking mode. The totals buffer is already sized for this
        // frame, so the second pass restarts it at zero instead of allocating again; the
        // unstacked path leaves it empty and pays nothing (R5-02).
        if self.stacked {
            totals.fill(0.0);
        }
        let mut points = PooledVec::take(&AREA_POLYGON_SCRATCH, AREA_SCRATCH_MAX);
        for series in self.series.iter().filter(|series| series.visible) {
            if series.data.len() < 2 {
                continue;
            }
            // Build the polygon from baseline up to data points, across, and back down.
            // Stacked values are accumulated in place, so no `effective_y` vector is
            // materialised per series per frame. The vertex buffer is pooled and reused for
            // every series (R5-02).
            points.clear();
            points.reserve(series.data.len() * 2 + 2);
            let p0 = &series.data[0];
            let x0 = layout.plot_x + (((p0.x - min_x) / span_x) as f32) * layout.plot_w;
            let first_y = if self.stacked {
                let stacked_y = totals[0] + p0.y;
                totals[0] = stacked_y;
                stacked_y
            } else {
                p0.y
            };
            let y0 = baseline - (((first_y - min_y) / span_y) as f32) * layout.plot_h;
            points.push(Point::from_f32(x0, baseline));
            points.push(Point::from_f32(x0, y0));
            for (i, p) in series.data.iter().enumerate().skip(1) {
                let effective_y = if self.stacked {
                    let stacked_y = totals[i] + p.y;
                    totals[i] = stacked_y;
                    stacked_y
                } else {
                    p.y
                };
                let x = layout.plot_x + (((p.x - min_x) / span_x) as f32) * layout.plot_w;
                let y = baseline - (((effective_y - min_y) / span_y) as f32) * layout.plot_h;
                points.push(Point::from_f32(x, y));
            }
            let last = &series.data[series.data.len() - 1];
            let last_x = layout.plot_x + (((last.x - min_x) / span_x) as f32) * layout.plot_w;
            points.push(Point::from_f32(last_x, baseline));
            context.draw_polygon(&points, series.color.with_alpha_f32(0.3));
            // The top edge of the polygon is already the effective series line, so the
            // overlay reuses those points instead of recomputing (or storing) the values.
            for pair in points[1..points.len() - 1].windows(2) {
                context.draw_line(pair[0], pair[1], 2.0, series.color);
            }
        }
        draw_legend_rows(
            context,
            &layout,
            self.series.iter().filter(|series| series.visible),
            visible_count,
        );
        draw_attached_axes(context, &layout, &self.axes, (min_x, max_x), (min_y, max_y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::svg::MemoryChartContext;

    /// A short plot must thin the y-tick **labels** instead of stacking them.
    ///
    /// # The defect this pins
    ///
    /// The labels were emitted at every tick regardless of how far apart the ticks were. In a row
    /// only a few lines tall — the demo's chart row, a phone-sized card — five labels landed inside
    /// a band shorter than one of them, so "90.0/70.0/50.0/30.0/10.0" was a single black smear.
    /// The gridlines still belong at every tick (they carry the scale); only the text is thinned.
    #[test]
    fn a_short_plot_thins_the_y_tick_labels_instead_of_stacking_them() {
        // 120 px tall with a 52 px bottom margin leaves a plot of roughly 36 px for five ticks.
        let layout = compute_cartesian_layout(Rect::new(0, 0, 300, 120), true, true, 0);
        let mut context = MemoryChartContext::default();
        draw_y_ticks(&mut context, &layout, 0.0, 100.0, 4, true);

        let mut label_ys: Vec<f32> = Vec::new();
        for command in &context.commands {
            let Some(rest) = command.strip_prefix("text:") else { continue };
            let Some((_, position)) = rest.split_once('@') else { continue };
            let Some((_, y)) = position.split_once(',') else { continue };
            let Some((y, _)) = y.split_once(':') else { continue };
            label_ys.push(y.parse().expect("a recorded y is a number"));
        }
        assert!(
            label_ys.len() < 5,
            "five ticks cannot each carry a label in a 36 px plot: {label_ys:?}"
        );
        let line = layout.tick_label_height();
        let mut sorted = label_ys.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).expect("a recorded y is finite"));
        for pair in sorted.windows(2) {
            assert!(
                pair[1] - pair[0] >= line,
                "labels {pair:?} are closer than one {line} px line box"
            );
        }
        assert!(
            context.commands.iter().any(|command| command.starts_with("line:")),
            "the gridlines must still be drawn at every tick"
        );
    }

    /// A tall plot keeps every label.
    #[test]
    fn a_tall_plot_keeps_every_y_tick_label() {
        let layout = compute_cartesian_layout(Rect::new(0, 0, 300, 400), true, true, 0);
        let mut context = MemoryChartContext::default();
        draw_y_ticks(&mut context, &layout, 0.0, 100.0, 4, true);
        let labels = context.commands.iter().filter(|command| command.starts_with("text:")).count();
        assert_eq!(labels, 5, "five ticks, five labels, when the plot is tall enough");
    }

    /// CH-002: an unfixed step is chosen from the 1-2-5 sequence.
    #[test]
    fn auto_tick_steps_follow_the_one_two_five_sequence() {
        assert!((nice_tick_step(95.0, 5) - 20.0).abs() < 1e-9);
        assert!((nice_tick_step(1.0, 5) - 0.2).abs() < 1e-9);
        assert!((nice_tick_step(0.0, 5) - 1.0).abs() < 1e-9);
        let config = AxisConfig { auto_step: true, ..AxisConfig::default() };
        let mut values = [0.0f64; MAX_AXIS_TICKS];
        let count = axis_tick_values(0.0, 100.0, 5, config, &mut values);
        assert_eq!(&values[..count], &[0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
    }

    /// CH-003: a logarithmic axis maps equal ratios to equal lengths.
    #[test]
    fn a_logarithmic_axis_spaces_decades_evenly() {
        let config = AxisConfig { scale: AxisScale::Logarithmic, ..AxisConfig::default() };
        assert!((config.fraction(10.0, 1.0, 100.0) - 0.5).abs() < 1e-9);
        let mut values = [0.0f64; MAX_AXIS_TICKS];
        let count = axis_tick_values(1.0, 1000.0, 5, config, &mut values);
        assert_eq!(
            &values[..count],
            &[1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0]
        );
    }

    /// CH-004: a reversed axis puts its minimum at the far edge.
    #[test]
    fn a_reversed_axis_flips_its_fraction() {
        let config = AxisConfig { reversed: true, ..AxisConfig::default() };
        assert!((config.fraction(0.0, 0.0, 100.0) - 1.0).abs() < 1e-9);
        assert!((config.fraction(100.0, 0.0, 100.0) - 0.0).abs() < 1e-9);
        let mut values = [0.0f64; MAX_AXIS_TICKS];
        let count = axis_tick_values(0.0, 100.0, 4, config, &mut values);
        let layout = compute_cartesian_layout(Rect::new(0, 0, 300, 300), true, true, 0);
        let mut context = MemoryChartContext::default();
        draw_y_ticks_configured(&mut context, &layout, 0.0, 100.0, 4, config, false);
        let ys: Vec<f32> = context
            .commands
            .iter()
            .filter_map(|command| command.strip_prefix("text:"))
            .filter_map(|payload| payload.split_once('@').map(|(_, position)| position))
            .filter_map(|position| position.split_once(',').map(|(_, y)| y))
            .filter_map(|y| y.split_once(':').map(|(y, _)| y))
            .filter_map(|y| y.parse().ok())
            .collect();
        assert!(count >= 2);
        assert_eq!(ys.len(), count, "every configured tick carries a label here");
        let first = ys.first().copied().expect("a label");
        let last = ys.last().copied().expect("a label");
        assert!(first < last, "the reversed minimum is painted at the top: {ys:?}");
    }

    /// A y tick label is right-anchored inside the column the layout reserved for it.
    ///
    /// # The defect this pins
    ///
    /// The left margin is widened to the measured `widest_y_label`, but the labels were still
    /// drawn left-anchored at `plot_x - 44`. A wide value such as `1000000000.0` therefore began
    /// 44 px before the plot and ran ~26 px into it. Anchoring the label's measured width to
    /// `plot_x - 4` keeps every label inside the reserved column.
    #[test]
    fn y_tick_labels_are_right_anchored_inside_their_column() {
        let layout =
            compute_cartesian_layout_measured(Rect::new(0, 0, 300, 300), true, true, 0, 96.0);
        let mut context = MemoryChartContext::default();
        draw_y_ticks(&mut context, &layout, 0.0, 1_000_000_000.0, 4, false);

        let mut labels = 0;
        for command in &context.commands {
            let Some(rest) = command.strip_prefix("text:") else { continue };
            let Some((label, position)) = rest.split_once('@') else { continue };
            let Some((x, _)) = position.split_once(',') else { continue };
            let x: f32 = x.parse().expect("a recorded x is a number");
            let width = context.measure_text(label, 10.0);
            assert!(
                x + width <= layout.plot_x - 3.0,
                "label {label:?} reaches {} px, past the column edge {} px",
                x + width,
                layout.plot_x - 4.0
            );
            labels += 1;
        }
        assert!(labels > 0, "the y ticks painted labels");
    }
}
