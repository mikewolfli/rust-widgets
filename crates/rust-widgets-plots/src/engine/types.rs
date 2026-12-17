// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart data types, series, chart types, and core traits.

use rust_widgets::core::{Color, Point, Rect};

/// Whether every coordinate of a `(x, y)` sample is finite.
///
/// The cartesian controls (`LineChart`, `BarChart`, `Sparkline`) accept raw `f64` samples from public
/// setters. A `NaN` or infinite coordinate used to flow straight into the automatic range and the
/// pixel mapping, where it silently produced a fabricated position: `NaN as i32` is `0`, so a bad
/// sample landed on the plot edge as if it were a real minimum, and a lone `+Inf` stretched the range
/// so every genuine point collapsed onto one pixel. There is no correct pixel for a non-finite
/// datum, so the controls drop such samples rather than draw a lie; this predicate is the one place
/// that decision is stated, shared by all three (principle #51: one rule, not three drifting copies).
#[cfg(device_profile)]
pub(crate) fn is_finite_sample(sample: (f64, f64)) -> bool {
    sample.0.is_finite() && sample.1.is_finite()
}

/// Drops every non-finite sample from a `(x, y)` series, preserving order.
///
/// See [`is_finite_sample`] for why a non-finite sample cannot be drawn.
#[cfg(device_profile)]
pub(crate) fn finite_samples(points: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    points.into_iter().filter(|p| is_finite_sample(*p)).collect()
}

/// Chart data point
#[derive(Debug, Clone)]
pub struct DataPoint {
    /// Data-domain x coordinate.
    pub x: f64,
    /// Data-domain y coordinate.
    pub y: f64,
    /// Optional point label for legends/tooltips.
    pub label: Option<String>,
}

/// Chart series
#[derive(Debug, Clone)]
pub struct ChartSeries {
    /// Series display name.
    pub name: String,
    /// Ordered data points.
    pub data: Vec<DataPoint>,
    /// Series draw color.
    pub color: Color,
    /// Visibility flag for filtering/toggling.
    pub visible: bool,
}

/// The chart styles the drawing **engine** can render.
///
/// # Scope, and why this is not the same enum as the other `ChartType`s
///
/// This is the **engine layer**'s set — the superset, because the engine also
/// backs the SVG exporter and has an `Area` renderer that no widget exposes yet.
/// Two same-named enums exist in the control layer and are deliberately kept
/// separate (principle #49):
///
/// * `crate::engine::chart_surface::chart::ChartType` — `ChartWidget`'s four
///   runtime-switchable styles;
/// * [`rust_widgets::widget::display_widgets::mini_chart::ChartType`] — `MiniChart`'s two
///   styles.
///
/// The engine's concrete renderers are reached through
/// [`rust_widgets::widget::charts`], so the bare `ChartType` in this
/// module never competes with the widgets' same-named types.
pub enum ChartType {
    /// Polyline chart.
    Line,
    /// Vertical bar chart.
    Bar,
    /// Pie chart.
    Pie,
    /// Scatter chart.
    Scatter,
    /// Area chart.
    Area,
}

impl ChartType {
    /// Create a boxed chart instance from this variant.
    pub fn create_chart(&self) -> Box<dyn Chart> {
        match self {
            ChartType::Line => Box::new(crate::engine::charts::LineChart::new()),
            ChartType::Bar => Box::new(crate::engine::charts::BarChart::new()),
            ChartType::Pie => Box::new(crate::engine::charts::PieChart::new()),
            ChartType::Scatter => Box::new(crate::engine::charts::ScatterChart::new()),
            ChartType::Area => Box::new(crate::engine::charts::AreaChart::new()),
        }
    }
}

impl std::fmt::Display for ChartType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChartType::Line => write!(f, "Line"),
            ChartType::Bar => write!(f, "Bar"),
            ChartType::Pie => write!(f, "Pie"),
            ChartType::Scatter => write!(f, "Scatter"),
            ChartType::Area => write!(f, "Area"),
        }
    }
}

/// Which edge of a plot an attached axis sits on.
///
/// This is the single definition (principle #54). The chart engine owns it so builds without a
/// device profile (the `charts`-only configuration) still compile; the axis-picker companion and
/// the chart model both re-export this type, so an assignment needs no conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisEdge {
    /// The left edge — the usual primary Y axis.
    #[default]
    Left,
    /// The right edge — the usual secondary Y axis.
    Right,
    /// The top edge.
    Top,
    /// The bottom edge — the usual X axis.
    Bottom,
}

impl AxisEdge {
    /// Every edge, in the order the picker cycles through them.
    pub const ALL: [AxisEdge; 4] =
        [AxisEdge::Left, AxisEdge::Right, AxisEdge::Top, AxisEdge::Bottom];

    /// The published token used by the property contract.
    pub fn as_str(self) -> &'static str {
        match self {
            AxisEdge::Left => "left",
            AxisEdge::Right => "right",
            AxisEdge::Top => "top",
            AxisEdge::Bottom => "bottom",
        }
    }

    /// Parses the published token.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "left" => Some(AxisEdge::Left),
            "right" => Some(AxisEdge::Right),
            "top" => Some(AxisEdge::Top),
            "bottom" => Some(AxisEdge::Bottom),
            _ => None,
        }
    }

    /// The one-letter token painted in the compact series list.
    pub fn token(self) -> &'static str {
        match self {
            AxisEdge::Left => "L",
            AxisEdge::Right => "R",
            AxisEdge::Top => "T",
            AxisEdge::Bottom => "B",
        }
    }

    /// The next edge in the click cycle.
    #[cfg(device_profile)]
    pub(crate) fn next(self) -> Self {
        match self {
            AxisEdge::Left => AxisEdge::Right,
            AxisEdge::Right => AxisEdge::Top,
            AxisEdge::Top => AxisEdge::Bottom,
            AxisEdge::Bottom => AxisEdge::Left,
        }
    }
}

/// A secondary axis attached to a chart's plot.
///
/// An axis carries its own label and an optional explicit range. Without a range it
/// follows the chart's auto-computed range, which is what a caller that only wants a
/// second label expects.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    /// The axis caption.
    pub label: String,
    /// An explicit lower bound, or `None` to follow the chart's range.
    pub minimum: Option<f64>,
    /// An explicit upper bound, or `None` to follow the chart's range.
    pub maximum: Option<f64>,
}

impl Axis {
    /// Creates an axis with no explicit range.
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), minimum: None, maximum: None }
    }

    /// Sets an explicit range.
    pub fn with_range(mut self, minimum: f64, maximum: f64) -> Self {
        self.minimum = Some(minimum);
        self.maximum = Some(maximum);
        self
    }
}

/// Chart
pub trait Chart {
    /// Add a series
    fn add_series(&mut self, series: ChartSeries);
    /// Remove a series
    fn remove_series(&mut self, name: &str);
    /// Clear all series
    fn clear_series(&mut self);
    /// Set chart title
    fn set_title(&mut self, title: String);
    /// Set x-axis label
    fn set_x_axis_label(&mut self, label: String);
    /// Set y-axis label
    fn set_y_axis_label(&mut self, label: String);
    /// Zooms to a data-space rectangle `(x, y, width, height)`.
    ///
    /// Returns whether the renderer accepted the window. The default answers `false`: a
    /// renderer without a cartesian window (a pie chart) has no meaningful rectangle to zoom
    /// into, and reporting success there would be the "wire that never fires" this crate
    /// treats as a defect.
    fn zoom_in(&mut self, _rect: Rect) -> bool {
        false
    }
    /// Restores the auto-computed range after a zoom.
    fn zoom_reset(&mut self) {}
    /// Pans a zoomed window by `(dx, dy)` data units.
    fn scroll(&mut self, _dx: f64, _dy: f64) {}
    /// Attaches a secondary axis to one edge of the plot.
    fn attach_axis(&mut self, _axis: Axis, _edge: AxisEdge) {}
    /// Draw the chart
    fn draw(&self, rect: Rect, context: &mut dyn ChartContext);
}

/// Chart context
pub trait ChartContext {
    /// Draw line
    fn draw_line(&mut self, from: Point, to: Point, width: f32, color: Color);
    /// Draw rectangle
    fn draw_rect(&mut self, rect: Rect, color: Color);
    /// Draw an unfilled rectangle outline with the given stroke width.
    ///
    /// [`Self::draw_rect`] fills; callers that want a frame (empty figure cells, parasite
    /// canvases, selection rings) use this instead so they never cover what is already painted.
    /// The default implementation traces the closed four-edge path through [`Self::draw_path`],
    /// so every context keeps the same non-filling contract without a per-backend override.
    fn draw_rect_outline(&mut self, rect: Rect, width: f32, color: Color) {
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let right = rect.x.saturating_add(rect.width as i32);
        let bottom = rect.y.saturating_add(rect.height as i32);
        let points = [
            Point::new(rect.x, rect.y),
            Point::new(right, rect.y),
            Point::new(right, bottom),
            Point::new(rect.x, bottom),
            Point::new(rect.x, rect.y),
        ];
        self.draw_path(&points, width, color);
    }
    /// Draw text
    fn draw_text(&mut self, text: &str, pos: Point, font_size: f32, color: Color);
    /// Draw bold text.
    ///
    /// Backends that cannot select a bold face fall back to [`Self::draw_text`], so the
    /// contract stays implementable by every existing context.
    fn draw_text_bold(&mut self, text: &str, pos: Point, font_size: f32, color: Color) {
        self.draw_text(text, pos, font_size, color);
    }
    /// Draw text rotated clockwise by `angle_degrees` around its anchor.
    ///
    /// Backends without rotation support fall back to [`Self::draw_text`].
    fn draw_text_rotated(
        &mut self,
        text: &str,
        pos: Point,
        _angle_degrees: f32,
        font_size: f32,
        color: Color,
    ) {
        self.draw_text(text, pos, font_size, color);
    }
    /// The advance width of `text` at `font_size`, in chart units.
    ///
    /// A backend that can measure its font overrides this. The default is the same `0.6 em`
    /// advance the exporter's `sans-serif` labels assume, which is enough to anchor a label to
    /// its right edge: an approximate width still puts the ink's *right* edge where the caller
    /// asked, so it cannot leak into the plot beside it.
    fn measure_text(&self, text: &str, font_size: f32) -> f32 {
        text.chars().count() as f32 * font_size.max(1.0) * 0.6
    }
    /// The line box one line of `font_size` occupies when centred in `band`.
    ///
    /// [`Self::draw_text`] takes the glyph box's **top-left** edge, so a caller
    /// with a band in hand must not pass `band.y + band.height / 2`: that puts
    /// that top edge on the band's middle line and draws the label half a line
    /// low. This is the shared arithmetic that centres the box instead, so the
    /// chart engine and the widget renderer place a label on the same row.
    ///
    /// The line height is carried as an `f32` because that is the engine's unit
    /// space, while the returned `Rect` uses the same integer space as
    /// [`Self::draw_text`], which rounds its origin to whole pixels.
    fn text_line(&self, band: Rect, font_size: f32) -> Rect;
    /// Draw circle
    fn draw_circle(&mut self, center: Point, radius: f32, color: Color);
    /// Draw filled polygon from a list of points.
    fn draw_polygon(&mut self, points: &[Point], color: Color);
    /// Draw a filled triangle from three points.
    ///
    /// Backends that have a native triangle or polygon fill override this to
    /// avoid going through a slice; the default delegates to [`Self::draw_polygon`].
    fn fill_triangle(&mut self, a: Point, b: Point, c: Point, color: Color) {
        self.draw_polygon(&[a, b, c], color);
    }
    /// Draw a path segment (line) with specified width.
    fn draw_path_segment(&mut self, start: Point, end: Point, width: f32, color: Color);
    /// Draw an arc approximated by a series of line segments.
    ///
    /// `start_angle` and `end_angle` are **radians**, measured clockwise from 3 o'clock in
    /// screen space (positive angles turn toward +y, which is down). Both backends stroke the
    /// arc at one pixel; the arc is an open mark, not a filled wedge.
    fn draw_arc(
        &mut self,
        center: Point,
        radius: f32,
        start_angle: f64,
        end_angle: f64,
        color: Color,
    );
    /// Draw a multi-segment path from a list of points.
    fn draw_path(&mut self, points: &[Point], width: f32, color: Color);
    /// Draw a filled ellipse.
    fn draw_ellipse(&mut self, center: Point, radius_x: f32, radius_y: f32, color: Color);
    /// Set the fill color for subsequent draw operations.
    fn set_fill_color(&mut self, color: Color);
    /// Set the stroke color for subsequent draw operations.
    fn set_stroke_color(&mut self, color: Color);
}
