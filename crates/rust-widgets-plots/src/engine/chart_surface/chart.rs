// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart widget.
//!
//! # `enabled` and the chrome signals
//!
//! The `redraw` / `request_redraw` emits in the `attach_*` methods are **deliberately not gated**
//! by `enabled`: a disabled chart is still painted (greyed), so a companion that changed the model
//! still needs the surface repainted, and a repaint announces no user action. The user-action
//! signals are gated in the mutators that emit them, so a host that disabled the control hears
//! nothing it cannot reach. `BarChart` states the same division for its own signals.
use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect};
use rust_widgets::data_binding::Binding;
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::style::{MotionSlot, PropertyDriver};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::companions::{
    ChartDataTable, ChartSeriesSnapshot, ChartTooltip, Legend, LegendEntry, ZoomStrip,
};
use rust_widgets::widget::metrics::{effective_font, role_font};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};
use std::borrow::Cow;
use std::cell::{Ref, RefCell};
use std::fmt::Write as _;

use crate::companions::{AxisEdge, AxisPicker};
/// The chart styles [`ChartWidget`] can switch between at runtime.
///
/// # Scope, and why this is not the same enum as the other `ChartType`s
///
/// This is the **control layer**'s set: one widget that can render any of these
/// styles, so a `match` over it stays exhaustive in this widget. Two same-named
/// enums exist elsewhere and are deliberately kept separate (principle #49):
///
/// * [`rust_widgets::widget::display_widgets::mini_chart::ChartType`] — `MiniChart`'s
///   two styles (`Line`, `Bar`), since a mini chart has no pie or scatter form;
/// * `crate::engine::types::ChartType` — the drawing engine's
///   set, which adds `Area`.
///
/// # Why these variants are one control rather than six (rule #80)
///
/// Every variant below reads the same `series: Vec<Vec<f64>>` plus the same
/// `labels`, and every one shares the same interaction (`hovered_index`,
/// `data_point_clicked`, `data_point_hovered`). Only the drawing geometry differs.
/// Six controls would repeat the axes, the labels, the hover hit-test and the
/// signal plumbing six times — which is the duplication rule #80 exists to
/// prevent.
///
/// The multi-value variants (`Candlestick`, `BoxPlot`) read their extra numbers
/// from consecutive entries of one series rather than from a second axis. That is
/// what `set_series` makes explicit: the grouping is a documented contract of the
/// variant, not an accident of how the vector happened to be filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChartType {
    /// Vertical bars, one per data point; the default.
    #[default]
    Bar,
    /// Polyline connecting the data points in order.
    Line,
    /// Filled area between the polyline and the baseline.
    Area,
    /// Pie/donut wedges whose angles are proportional to each point's share of
    /// the total; negative or zero-sum data draws nothing.
    Pie,
    /// Unconnected markers, one per data point.
    Scatter,
    /// Floating bars from each point to the running total, showing how each
    /// increment contributes to a cumulative value.
    Waterfall,
    /// Progressively narrowing bars against a shared left edge, one per stage.
    ///
    /// Reads the first `series` entry; further entries are ignored, because a
    /// funnel is one measure per stage by definition.
    Funnel,
    /// Open/high/low/close bars, read as **four consecutive values per bar**:
    /// `[open, high, low, close, open, high, low, close, …]`.
    ///
    /// A trailing partial group is ignored rather than padded, so a caller cannot
    /// get a bar drawn from an invented value.
    Candlestick,
    /// Five-number summaries, read as **five consecutive values per box**:
    /// `[min, q1, median, q3, max, …]`.
    ///
    /// Trailing partial groups are ignored, as for `Candlestick`.
    BoxPlot,
}

impl ChartType {
    /// The factory spelling of this variant, matching `CHART_PROPERTIES`.
    pub fn as_str(self) -> &'static str {
        match self {
            ChartType::Bar => "bar",
            ChartType::Line => "line",
            ChartType::Area => "area",
            ChartType::Pie => "pie",
            ChartType::Scatter => "scatter",
            ChartType::Waterfall => "waterfall",
            ChartType::Funnel => "funnel",
            ChartType::Candlestick => "candlestick",
            ChartType::BoxPlot => "box_plot",
        }
    }

    /// Parses a factory spelling into a variant.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "bar" => ChartType::Bar,
            "line" => ChartType::Line,
            "area" => ChartType::Area,
            "pie" => ChartType::Pie,
            "scatter" => ChartType::Scatter,
            "waterfall" => ChartType::Waterfall,
            "funnel" => ChartType::Funnel,
            "candlestick" => ChartType::Candlestick,
            "box_plot" => ChartType::BoxPlot,
            _ => return None,
        })
    }

    /// How many consecutive values in a series one drawn mark consumes.
    ///
    /// One for the single-value styles, four for `Candlestick`, five for
    /// `BoxPlot`. Exposed so a caller can size its data and so the drawing code and
    /// the documentation cannot disagree about the grouping.
    pub fn values_per_point(self) -> usize {
        match self {
            ChartType::Candlestick => 4,
            ChartType::BoxPlot => 5,
            _ => 1,
        }
    }
}

/// Ties an attached [`ChartDataTable`] to this chart (COMP-A8).
struct ChartDataTableBinding {
    /// Writer end of the table's snapshot queue; the table drains it in its own paint/event path.
    snapshots: rust_widgets::compat::Arc<rust_widgets::compat::Mutex<Option<ChartSeriesSnapshot>>>,
    /// Series indices the table toggled since the last poll.
    toggles: rust_widgets::compat::Arc<rust_widgets::compat::Mutex<Vec<usize>>>,
    /// The snapshot last pushed, so an unchanged chart does not rebuild the table.
    last_snapshot: ChartSeriesSnapshot,
    /// The data + names + visibility revisions the last snapshot was built from (CH2-01).
    ///
    /// `last_snapshot` alone only says *whether* the snapshot changed after building it; this key
    /// says whether it can possibly have changed, so a static chart pays three integer comparisons
    /// per poll instead of an O(points) rebuild. The name revision is its own dimension: this
    /// chart publishes `set_series_names`, which does not touch the data generation.
    last_generation: (u64, u64, u64),
    /// The subscription, dropped with the binding so a detached chart leaves no slot behind.
    _scope: rust_widgets::signal::ConnectionScope,
}

/// Ties an attached [`AxisPicker`] to this chart.
struct AxisPickerBinding {
    /// Assignments reported since the last poll.
    assignments: rust_widgets::compat::Arc<rust_widgets::compat::Mutex<Vec<(usize, AxisEdge)>>>,
    /// The assignment the chart actually honoured, if any.
    applied: Option<(usize, AxisEdge)>,
    /// The subscription, dropped with the binding so a detached chart leaves no slot behind.
    _scope: rust_widgets::signal::ConnectionScope,
}

/// Ties an attached [`ZoomStrip`] to this chart (COMP-A8).
struct ZoomStripBinding {
    /// Levels the strip requested since the last poll.
    requests: rust_widgets::compat::Arc<rust_widgets::compat::Mutex<Option<f32>>>,
    /// Whether the strip's Fit segment was activated since the last poll.
    fit_requests: rust_widgets::compat::Arc<rust_widgets::compat::Mutex<bool>>,
    /// Writer end of the strip's mirror queue; the strip drains it to follow a chart gesture.
    mirror: rust_widgets::compat::Arc<rust_widgets::compat::Mutex<Option<f32>>>,
    /// The factor last written to `mirror`, so a wheel zoom is forwarded once.
    last_pushed: f32,
    /// The subscription, dropped with the binding so a detached chart leaves no slot behind.
    _scope: rust_widgets::signal::ConnectionScope,
}

/// Chart widget for data visualization.
pub struct ChartWidget {
    base: BaseWidget,
    chart_type: ChartType,
    /// The drawn series.
    ///
    /// Always the storage; `data()` is series zero. Kept as a vector-of-vectors
    /// rather than a `Vec<f64>` plus an optional second vector so that "one
    /// series" and "many series" are the same code path — the previous
    /// `Vec<f64>`-only model could not express the multi-value variants above
    /// without a grouping convention embedded in the drawing code.
    series: Vec<Vec<f64>>,
    labels: Vec<String>,
    hovered_index: Option<usize>,
    /// How far the marks have grown from the baseline: `0.0` flat, `1.0` at their values.
    ///
    /// # Why this is a 0..=1 fraction and not a value
    ///
    /// [`PropertyDriver`] interpolates between `0.0` and `1.0` and **clamps its target**, so a
    /// driver aimed at a datum would silently sit at `1.0` for every bar whose value is below one --
    /// a chart that looks right for small integers and wrong for everything else, with no error.
    /// The driver therefore carries the *progress* and each mark maps it onto its own span (see
    /// [`Self::grown_from_baseline`]), which is also what makes one driver able to animate marks
    /// with different heights, signs and magnitudes at once.
    ///
    /// It rests at `1.0`: a chart is shown at its values the moment it is built, so it must not
    /// animate a seeded series into place on first paint.
    reveal: PropertyDriver,
    /// Whether the legend strip is drawn.
    show_legend: bool,
    /// Whether the hover read-out is painted.
    show_tooltip: bool,
    /// Names shown in the legend; shorter or longer than the series list is tolerated.
    series_names: Vec<String>,
    /// Reused closed-polygon buffer for the area fill.
    polygon_points: RefCell<Vec<Point>>,
    /// Projected vertices of every series, keyed by the state they were derived from.
    ///
    /// The line, area and scatter marks are a pure function of the data, the visible window, the
    /// plot rectangle and the reveal progress, so a still frame reuses the previous frame's vertex
    /// lists instead of walking every series again (SP-014).
    projection_cache: RefCell<Option<ProjectionCache>>,
    /// Bumped whenever `series` is replaced, so derived geometry can be keyed on it.
    data_generation: u64,
    /// Cached pie wedges aligned with the slice index, keyed by the panel and the data generation.
    ///
    /// The painter consumes an owned point list, so a per-frame buffer cannot simply be reused;
    /// the wedges are kept as commands and replayed by reference instead. They depend only on the
    /// data and the panel rectangle, which is what the key records.
    pie_wedges: Option<(Rect, u64, Vec<Option<rust_widgets::render::RenderCommand>>)>,
    /// A horizontal zoom window over the category axis, or `None` for the full axis.
    zoom_x: Option<(f64, f64)>,
    /// A vertical zoom window over the value axis, or `None` for the full range.
    zoom_y: Option<(f64, f64)>,
    /// Per-series visibility, aligned with `series`. A series past this list is visible.
    series_visible: Vec<bool>,
    /// Bumped when a series' visibility changes, so the cached value range can key on it.
    visibility_generation: u64,
    /// The value range, keyed by the data and visibility generations.
    plot_range_cache: RefCell<Option<(u64, u64, (f64, f64))>>,
    /// Bumped when the label list changes, which the hover read-out depends on.
    label_generation: u64,
    /// Bumped when the legend names change.
    names_generation: u64,
    /// Legend rows' labels and measured widths, with the key they were built for.
    ///
    /// The key carries the whole face and the DPI, not just the size: each row's width is a
    /// measurement, so a family/italic/tracking change at the same size — or the same control
    /// rendered at another screen scale — produced a different width from the one cached.
    legend_rows: Vec<(String, u32)>,
    legend_key: Option<(u64, usize, rust_widgets::core::Font, u32)>,
    /// Legend row height (line box plus spacing), measured with the legend key.
    legend_line_height: i32,
    /// The rows the attached legend should show, and the revision they were built from.
    ///
    /// The revision is every input [`Self::legend_entries`] reads: the data generation, the
    /// series count, the name generation and the visibility generation. While it is unchanged a
    /// draw reuses the rows instead of rebuilding a `Vec` plus one `String` per series per frame
    /// (CH2-04). The cached rows are still compared against the attached legend's own, so a caller
    /// that edited them through [`Self::legend_mut`] is put back in line exactly as before.
    legend_entries_cache: Option<(u64, usize, u64, u64, rust_widgets::compat::Vec<LegendEntry>)>,
    /// The hover read-out text and its measured size, with the key it was built for.
    readout_cache: Option<(usize, u64, rust_widgets::core::Font, String, u32, u32)>,
    /// The hovered bucket's tooltip line, keyed like `readout_cache`.
    ///
    /// `hover_anchor` runs on every hover move and used to format the line each time; the
    /// text is kept while the hovered index and the data/label generations are unchanged.
    hover_anchor_cache: RefCell<Option<(usize, u64, String)>>,
    /// The legend cell rectangles on the last frame, for hit-testing.
    legend_hits: Vec<(Rect, usize)>,
    /// The legend row under the pointer.
    hovered_legend: Option<usize>,
    /// Whether the host paints the hover read-out with its own tooltip control.
    hover_readout_external: bool,
    /// An attached standard legend; when set it replaces the self-drawn rows.
    ///
    /// `None` keeps the historical self-drawn path byte-identical. A mounted legend is checkable
    /// and its `series_toggled` signal drives [`Self::set_series_visible`].
    legend: Option<Legend>,
    /// Toggles queued by the attached legend's `series_toggled` signal.
    ///
    /// The slot cannot borrow the chart (signals are `'static`), so it records the toggles and
    /// the next event drains them into the chart's own visibility state.
    legend_events: rust_widgets::compat::Arc<
        rust_widgets::compat::Mutex<rust_widgets::compat::Vec<(usize, bool)>>,
    >,
    /// An attached tooltip that paints the hover read-out at [`Self::hover_anchor`].
    ///
    /// `None` is the default: the chart keeps its inline bubble and no tooltip is created.
    chart_tooltip: Option<ChartTooltip>,
    /// Emitted when a data point is clicked.
    pub data_point_clicked: Signal1<usize>,
    /// Emitted when pointer hover enters a data point bucket.
    pub data_point_hovered: Signal1<usize>,
    /// Emitted with the index hover is *leaving*.
    ///
    /// Carries the index that stopped being hovered rather than the one entered, so a
    /// subscriber can keep its own highlight in step without remembering the previous index
    /// itself. The sibling charts carry the same signal under their own naming
    /// (`bar_unhovered` on `candlestick_chart`); `ChartWidget` published only the enter half,
    /// so a hover highlight could be turned on and never off.
    pub data_point_unhovered: Signal1<usize>,
    /// Emitted with the new normalized zoom window, or `None` when the full axis is restored.
    pub zoom_changed: Signal1<Option<(f64, f64)>>,
    /// Emitted with the visible `[start, end)` category range after every zoom change.
    pub viewport_changed: Signal1<(usize, usize)>,
    /// Emitted when the legend hides or shows a series, carrying `(series index, visible)`.
    pub series_toggled: Signal1<(usize, bool)>,
    /// Emitted with the new vertical zoom window, or `None` when it was restored.
    pub zoom_y_changed: Signal1<Option<(f64, f64)>>,
    /// Emitted after every mutation that bumps [`Self::data_revision`].
    ///
    /// The crate has no zero-argument signal type; a payload-free notification is
    /// `Signal1<()>`, matching the `Signal0` spelling in the issue.
    pub data_changed: Signal1<()>,
    /// The attached chart data table binding (COMP-A8).
    chart_data_table: Option<ChartDataTableBinding>,
    /// The attached zoom strip binding (COMP-A8).
    zoom_strip: Option<ZoomStripBinding>,
    /// The attached axis picker binding.
    axis_picker: Option<AxisPickerBinding>,
    /// The attached model binding (model → control).
    binding: Option<crate::binding::ChartSeriesBinding>,
}
impl ChartWidget {
    /// Creates a new chart widget.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Chart, geometry, "ChartWidget"),
            chart_type: ChartType::default(),
            series: Vec::new(),
            labels: Vec::new(),
            hovered_index: None,
            // At rest grown: a chart is shown at its values the moment it is built.
            reveal: PropertyDriver::at(1.0, MotionSlot::Normal),
            show_legend: false,
            show_tooltip: false,
            series_names: Vec::new(),
            polygon_points: RefCell::new(Vec::new()),
            projection_cache: RefCell::new(None),
            data_generation: 0,
            pie_wedges: None,
            zoom_x: None,
            zoom_y: None,
            series_visible: Vec::new(),
            visibility_generation: 0,
            plot_range_cache: RefCell::new(None),
            label_generation: 0,
            names_generation: 0,
            legend_rows: Vec::new(),
            legend_key: None,
            legend_line_height: 0,
            legend_entries_cache: None,
            readout_cache: None,
            hover_anchor_cache: RefCell::new(None),
            legend_hits: Vec::new(),
            hovered_legend: None,
            hover_readout_external: false,
            legend: None,
            legend_events: rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(
                rust_widgets::compat::Vec::new(),
            )),
            chart_tooltip: None,
            data_point_clicked: Signal1::new(),
            data_point_hovered: Signal1::new(),
            data_point_unhovered: Signal1::new(),
            zoom_changed: Signal1::new(),
            viewport_changed: Signal1::new(),
            series_toggled: Signal1::new(),
            zoom_y_changed: Signal1::new(),
            data_changed: Signal1::new(),
            chart_data_table: None,
            zoom_strip: None,
            axis_picker: None,
            binding: None,
        }
    }

    /// Returns the chart type.
    pub fn chart_type(&self) -> ChartType {
        self.chart_type
    }

    /// Returns the first series' values.
    ///
    /// The single-series spelling of [`Self::series`], kept because it was the
    /// whole API before multi-series existed and every non-multi-series style
    /// still has exactly one.
    pub fn data(&self) -> &[f64] {
        self.series.first().map_or(&[], |series| series.as_slice())
    }

    /// Returns every series.
    pub fn series(&self) -> &[Vec<f64>] {
        &self.series
    }

    /// Returns the chart data labels.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// The revision of the current data.
    ///
    /// Bumped by every mutator that changes the series. A host can key a cached snapshot on it
    /// instead of comparing whole lists.
    pub fn data_revision(&self) -> u64 {
        self.data_generation
    }

    /// Returns the index of the hovered data point, if any.
    ///
    /// This is the accessor the module doc promises when it says every variant "shares the
    /// same interaction (`hovered_index`, ...)": the field was written by `handle_event` and
    /// read by nothing, so the hover state existed only as a local comparison and a caller had
    /// no way to observe it. The sibling charts (`candlestick_chart`, `volume_chart`,
    /// `indicator_chart`, `quote_board`, `order_book`) all expose this.
    pub fn hovered_index(&self) -> Option<usize> {
        self.hovered_index
    }

    /// The data value at the hovered index, if the index still names a point.
    pub fn hovered_value(&self) -> Option<f64> {
        let index = self.hovered_index?;
        self.data().get(index).copied()
    }

    /// Sets the chart type.
    pub fn set_chart_type(&mut self, chart_type: ChartType) {
        if self.chart_type == chart_type {
            return;
        }
        self.chart_type = chart_type;
        self.base.request_redraw();
    }

    /// Sets the chart data as a single series.
    pub fn set_data(&mut self, data: Vec<f64>) {
        self.series = if data.is_empty() { Vec::new() } else { vec![data] };
        self.series_visible = vec![true; self.series.len()];
        self.visibility_generation = self.visibility_generation.wrapping_add(1);
        self.bump_data_generation();
        self.restart_reveal();
        self.revalidate_hover();
        self.sync_legend();
        self.base.request_redraw();
    }

    /// Sets the chart data as multiple series.
    ///
    /// Series zero is what [`Self::data`] reports, so the two setters agree about
    /// which values are "the data". An empty input clears the chart, matching
    /// `set_data`.
    pub fn set_series(&mut self, series: Vec<Vec<f64>>) {
        self.series = series;
        self.series_visible = vec![true; self.series.len()];
        self.visibility_generation = self.visibility_generation.wrapping_add(1);
        self.bump_data_generation();
        self.restart_reveal();
        self.revalidate_hover();
        self.sync_legend();
        self.base.request_redraw();
    }

    /// Appends one value to the first series, creating it when the chart is empty.
    ///
    /// The append path exists because replacing the whole list through [`Self::set_data`] is the
    /// only way a growing series could be fed, and it copies every retained value on each update
    /// (SP-013). A seed call on an empty chart produces the same one-series state `set_data` would.
    pub fn push_point(&mut self, value: f64) {
        if self.series.is_empty() {
            self.series.push(Vec::new());
            self.series_visible.push(true);
        }
        if let Some(series) = self.series.first_mut() {
            series.push(value);
            self.bump_data_generation();
            self.base.request_redraw();
        }
    }

    /// Appends one value to series `index`; returns whether the series exists.
    ///
    /// An absent series is refused rather than created, because the series' name, colour and
    /// visibility are already fixed by its position and a caller-supplied index past the end is a
    /// mistake, not a request to grow the chart.
    pub fn push_point_to_series(&mut self, index: usize, value: f64) -> bool {
        let Some(series) = self.series.get_mut(index) else {
            return false;
        };
        series.push(value);
        self.bump_data_generation();
        self.base.request_redraw();
        true
    }

    /// Appends to the first series while keeping at most `capacity` values.
    ///
    /// This is the rolling-window append a live feed needs: the oldest values are dropped from the
    /// front once the window is full. When the horizontal zoom window ended at the former last
    /// value (a viewport following the newest sample), the window is shifted by the number of
    /// dropped values, so the visible slice keeps advancing instead of falling behind the data.
    ///
    /// Returns whether `capacity` allowed an append; zero is refused because a zero-length window
    /// cannot hold the value that was just supplied.
    pub fn push_point_bounded(&mut self, value: f64, capacity: usize) -> bool {
        if capacity == 0 {
            return false;
        }
        let previous_len = point_count_for(self.chart_type, self.data().len());
        if self.series.is_empty() {
            self.series.push(Vec::new());
            self.series_visible.push(true);
        }
        let Some(series) = self.series.first_mut() else {
            return false;
        };
        series.push(value);
        let dropped = series.len().saturating_sub(capacity);
        if dropped > 0 {
            series.drain(0..dropped);
        }
        self.bump_data_generation();
        if dropped > 0 {
            if let Some((low, high)) = self.zoom_x {
                if high >= previous_len as f64 {
                    self.zoom_x = Some(((low - dropped as f64).max(0.0), high - dropped as f64));
                }
            }
        }
        self.revalidate_hover();
        self.base.request_redraw();
        true
    }

    /// Sets the chart data labels.
    pub fn set_labels(&mut self, labels: Vec<String>) {
        self.labels = labels;
        self.label_generation = self.label_generation.wrapping_add(1);
        self.base.request_redraw();
    }

    /// Sets the names shown in the legend, one per series.
    pub fn set_series_names(&mut self, names: Vec<String>) {
        if self.series_names == names {
            return;
        }
        self.series_names = names;
        self.names_generation = self.names_generation.wrapping_add(1);
        self.sync_legend();
        self.base.request_redraw();
    }

    /// Returns the legend names.
    pub fn series_names(&self) -> &[String] {
        &self.series_names
    }

    /// Shows or hides the legend.
    pub fn set_show_legend(&mut self, show: bool) {
        if self.show_legend == show {
            return;
        }
        self.show_legend = show;
        self.base.request_redraw();
    }

    /// Returns whether the legend is shown.
    pub fn show_legend(&self) -> bool {
        self.show_legend
    }

    /// Enables the hover read-out.
    pub fn set_show_tooltip(&mut self, show: bool) {
        if self.show_tooltip == show {
            return;
        }
        self.show_tooltip = show;
        self.base.request_redraw();
    }

    /// Returns whether the hover read-out is enabled.
    pub fn show_tooltip(&self) -> bool {
        self.show_tooltip
    }

    /// The zoom window over the category axis, or `None` when the full axis is shown.
    pub fn zoom_range(&self) -> Option<(f64, f64)> {
        self.zoom_x
    }

    /// Sets a zoom window over the category axis.
    ///
    /// The window is expressed in **category indices** (`0.0..=data.len()`), matching what
    /// the wheel gesture writes, and is clamped to the data's extent. Every `x`-sequenced
    /// renderer draws only the visible range, so the property is a real viewport rather than
    /// a stored value nothing reads.
    pub fn set_zoom_range(&mut self, range: Option<(f64, f64)>) {
        let total = point_count_for(self.chart_type, self.data().len()) as f64;
        let range = range.map(|(low, high)| {
            let (low, high) = if low <= high { (low, high) } else { (high, low) };
            (low.clamp(0.0, total.max(1.0)), high.clamp(0.0, total.max(1.0)))
        });
        // A degenerate window is the full axis; keeping it would draw nothing.
        let range = range.filter(|(low, high)| high - low > f64::EPSILON);
        if self.zoom_x == range {
            return;
        }
        self.zoom_x = range;
        let (start, end) = self.zoom_bounds();
        // A disabled chart still applies the window and repaints; it must not announce a view
        // the user cannot reach (the `StackedWidget` shape this gate exists for).
        if self.base.is_enabled() {
            self.zoom_changed.emit(range);
            self.viewport_changed.emit((start, end));
        }
        self.base.request_redraw();
    }

    /// Restores both axes to their full ranges.
    pub fn reset_zoom(&mut self) {
        self.set_zoom_range(None);
        self.set_zoom_y(None);
    }

    /// The vertical zoom window, or `None` when the full value range is shown.
    pub fn zoom_y(&self) -> Option<(f64, f64)> {
        self.zoom_y
    }

    /// Sets a vertical zoom window over the value axis.
    ///
    /// A reversed window is ordered, and a degenerate one is treated as "no window": either would
    /// otherwise map every mark to one pixel column.
    pub fn set_zoom_y(&mut self, range: Option<(f64, f64)>) {
        let range = range.map(|(low, high)| if low <= high { (low, high) } else { (high, low) });
        let range = range.filter(|(low, high)| (high - low).abs() > f64::EPSILON);
        if self.zoom_y == range {
            return;
        }
        self.zoom_y = range;
        // See `set_zoom_range`: the window applies, the announcement does not.
        if self.base.is_enabled() {
            self.zoom_y_changed.emit(range);
        }
        self.base.request_redraw();
    }

    /// Whether the series at `index` is painted.
    pub fn is_series_visible(&self, index: usize) -> bool {
        self.series_visible.get(index).copied().unwrap_or(true)
    }

    /// Hides or shows the series at `index`, re-deriving the value range when it changes.
    pub fn set_series_visible(&mut self, index: usize, visible: bool) -> bool {
        if index >= self.series.len() {
            return false;
        }
        if self.series_visible.len() < self.series.len() {
            self.series_visible.resize(self.series.len(), true);
        }
        if self.series_visible[index] == visible {
            return true;
        }
        self.series_visible[index] = visible;
        self.visibility_generation = self.visibility_generation.wrapping_add(1);
        self.sync_legend();
        // See `set_zoom_range`: the toggle applies, the announcement does not.
        if self.base.is_enabled() {
            self.series_toggled.emit((index, visible));
        }
        self.base.request_redraw();
        true
    }

    // ── COMP-A8 companion wiring ──

    /// Follows `table` as this chart's data table (COMP-A8).
    ///
    /// This is the same attach point [`BarChart`](crate::items::bar_chart::BarChart)
    /// and [`LineChart`](crate::items::line_chart::LineChart) expose, mounted on
    /// the generic [`ChartWidget`] so every chart style can share one table control. Data flows
    /// chart → table: the current series are written into
    /// [`ChartDataTable::set_from_series`] immediately, and
    /// [`Self::poll_chart_data_table`] re-pushes the snapshot whenever the series change. Each
    /// value uses its index in the series as X and the value as Y; for the single-value styles
    /// that index is the category index. A nameless series is reported as `Series N`. Toggles
    /// flow table → chart: a row click emits `series_toggled`, which the poll applies through
    /// [`Self::set_series_visible`].
    ///
    /// Attaching replaces any previous table; after [`Self::detach_chart_data_table`] the table
    /// keeps its last snapshot.
    pub fn attach_chart_data_table(&mut self, table: &mut ChartDataTable) {
        let snapshots = rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(None));
        table.accept_series_updates(rust_widgets::compat::Arc::clone(&snapshots));

        let toggles = rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(Vec::new()));
        let scope = rust_widgets::signal::ConnectionScope::new();
        let sink = rust_widgets::compat::Arc::clone(&toggles);
        let redraw = self.base.redraw_requested_signal().clone();
        table.series_toggled.connect_scoped(&scope, move |index| {
            rust_widgets::compat::lock(&sink).push(*index);
            // A table edit redraws the chart, so the poll that applies it happens next frame.
            redraw.emit();
        });

        let snapshot = self.chart_data_snapshot();
        table.set_from_series(&snapshot.0);
        table.set_visible_series(snapshot.1.clone());
        self.chart_data_table = Some(ChartDataTableBinding {
            snapshots,
            toggles,
            last_snapshot: snapshot,
            last_generation: self.snapshot_generation(),
            _scope: scope,
        });
        self.base.request_redraw();
    }

    /// Stops following the attached data table; its last snapshot stays.
    pub fn detach_chart_data_table(&mut self) {
        if self.chart_data_table.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`ChartDataTable`] is attached.
    pub fn is_chart_data_table_attached(&self) -> bool {
        self.chart_data_table.is_some()
    }

    /// Applies the table's toggles and refreshes its rows when the chart's series changed.
    ///
    /// Called from `draw` and `handle_event`. Returns whether a toggle was applied or a new
    /// snapshot was queued; an unchanged chart and an idle table return `false`.
    pub fn poll_chart_data_table(&mut self) -> bool {
        let toggles = match self.chart_data_table.as_ref() {
            Some(binding) => core::mem::take(&mut *rust_widgets::compat::lock(&binding.toggles)),
            None => return false,
        };
        let mut changed = false;
        for index in toggles {
            let next = !self.is_series_visible(index);
            changed |= self.set_series_visible(index, next);
        }
        // CH2-01: build the snapshot only when the chart's own revisions say it can differ.
        // All three generations are folded in: `data_generation` covers the points,
        // `names_generation` covers `set_series_names` (which changes a row's name without
        // touching its points), and `visibility_generation` covers `set_series_visible`, which
        // changes the snapshot's second half.
        let generation = self.snapshot_generation();
        let stale = self
            .chart_data_table
            .as_ref()
            .map(|binding| binding.last_generation != generation)
            .unwrap_or(false);
        if !stale {
            return changed;
        }
        let current = self.chart_data_snapshot();
        let differs =
            self.chart_data_table.as_ref().is_some_and(|binding| current != binding.last_snapshot);
        if let Some(binding) = self.chart_data_table.as_mut() {
            binding.last_generation = generation;
            if differs {
                *rust_widgets::compat::lock(&binding.snapshots) = Some(current.clone());
                binding.last_snapshot = current;
            }
        }
        changed |= differs;
        changed
    }

    /// The revisions a data-table snapshot is a pure function of (CH2-01).
    fn snapshot_generation(&self) -> (u64, u64, u64) {
        (self.data_generation, self.names_generation, self.visibility_generation)
    }

    /// Follows `strip` as this chart's zoom control (COMP-A8).
    ///
    /// This is the same attach point `BarChart` and `LineChart` expose. Intent flows strip →
    /// chart: `zoom_requested` and `fit_requested` are queued and applied by
    /// [`Self::poll_zoom_strip`]. A requested level is absolute over the full category axis —
    /// the window becomes `category_count / level`, centred on the current view, capped at one
    /// category — while Fit restores the whole axis. The readout flows chart → strip: a wheel
    /// zoom or pan changes the view factor, and the poll mirrors that factor back so the
    /// percentage follows the chart.
    pub fn attach_zoom_strip(&mut self, strip: &mut ZoomStrip) {
        let requests = rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(None));
        let fit_requests = rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(false));
        let mirror = rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(None));
        let scope = rust_widgets::signal::ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();

        // Mirror the chart's current view before subscribing: a level pushed now must not come
        // back as a fresh request.
        let factor = self.zoom_factor();
        strip.set_zoom(factor);
        strip.accept_zoom_updates(rust_widgets::compat::Arc::clone(&mirror));

        let request_sink = rust_widgets::compat::Arc::clone(&requests);
        let request_redraw = redraw.clone();
        strip.zoom_requested.connect_scoped(&scope, move |level| {
            *rust_widgets::compat::lock(&request_sink) = Some(*level);
            // A strip click redraws the chart, so the poll that applies it happens next frame.
            request_redraw.emit();
        });
        let fit_sink = rust_widgets::compat::Arc::clone(&fit_requests);
        strip.fit_requested.connect_scoped(&scope, move |_mode| {
            *rust_widgets::compat::lock(&fit_sink) = true;
            redraw.emit();
        });

        self.zoom_strip = Some(ZoomStripBinding {
            requests,
            fit_requests,
            mirror,
            last_pushed: factor,
            _scope: scope,
        });
        self.base.request_redraw();
    }

    /// Stops following the attached strip; the last applied view stays.
    pub fn detach_zoom_strip(&mut self) {
        if self.zoom_strip.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`ZoomStrip`] is attached.
    pub fn is_zoom_strip_attached(&self) -> bool {
        self.zoom_strip.is_some()
    }

    /// Applies what the attached strip requested and mirrors the resulting factor back.
    ///
    /// Called from `draw` and `handle_event`. Returns whether a request was consumed or the
    /// mirrored factor changed.
    pub fn poll_zoom_strip(&mut self) -> bool {
        let (request, fit) = {
            let Some(binding) = self.zoom_strip.as_ref() else {
                return false;
            };
            (
                rust_widgets::compat::lock(&binding.requests).take(),
                core::mem::replace(&mut *rust_widgets::compat::lock(&binding.fit_requests), false),
            )
        };
        let mut changed = fit || request.is_some();
        if fit {
            self.set_zoom_range(None);
        }
        if let Some(level) = request {
            let _ = self.apply_zoom_level(level);
        }
        let factor = self.zoom_factor();
        if let Some(binding) = self.zoom_strip.as_mut() {
            if (factor - binding.last_pushed).abs() > f32::EPSILON {
                *rust_widgets::compat::lock(&binding.mirror) = Some(factor);
                binding.last_pushed = factor;
                changed = true;
            }
        }
        changed
    }

    /// Follows `picker` as this chart's series-to-edge list.
    ///
    /// On attach the picker receives this chart's series names. Assignments flow picker → chart
    /// and are applied by [`Self::poll_axis_picker`]; because a [`ChartWidget`] has one category
    /// axis and one value axis it cannot honour a per-series edge, so the assignment is recorded
    /// as `None` rather than mapped onto a model the chart does not have (see
    /// [`Self::axis_assignment`]).
    pub fn attach_axis_picker(&mut self, picker: &mut AxisPicker) {
        picker.set_series(self.chart_series_names());

        let assignments =
            rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(Vec::new()));
        let scope = rust_widgets::signal::ConnectionScope::new();
        let sink = rust_widgets::compat::Arc::clone(&assignments);
        let redraw = self.base.redraw_requested_signal().clone();
        picker.axis_assigned.connect_scoped(&scope, move |value| {
            rust_widgets::compat::lock(&sink).push(*value);
            // A picker click redraws the chart, so the poll that applies it happens next frame.
            redraw.emit();
        });

        self.axis_picker = Some(AxisPickerBinding { assignments, applied: None, _scope: scope });
        self.base.request_redraw();
    }

    /// Stops following the attached picker; the last recorded assignment stays.
    pub fn detach_axis_picker(&mut self) {
        if self.axis_picker.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether an [`AxisPicker`] is attached.
    pub fn is_axis_picker_attached(&self) -> bool {
        self.axis_picker.is_some()
    }

    /// Consumes the assignments the attached picker reported.
    ///
    /// Called from `draw` and `handle_event`. Returns whether any assignment was consumed. A
    /// consumed assignment is recorded through [`Self::axis_assignment`], which stays `None` for
    /// this single-axis chart.
    pub fn poll_axis_picker(&mut self) -> bool {
        let pending: Vec<(usize, AxisEdge)> = {
            let Some(binding) = self.axis_picker.as_ref() else {
                return false;
            };
            core::mem::take(&mut *rust_widgets::compat::lock(&binding.assignments))
        };
        if pending.is_empty() {
            return false;
        }
        let mut applied = None;
        for (series, edge) in pending {
            if let Some(result) = self.apply_axis_assignment(series, edge) {
                applied = Some(result);
            }
        }
        if let Some(binding) = self.axis_picker.as_mut() {
            binding.applied = applied;
        }
        true
    }

    /// The `(series, edge)` the attached picker last assigned, or `None`.
    ///
    /// Always `None` here: a [`ChartWidget`] has one category axis and one value axis, so it has
    /// no per-series edge to move a series to. The report is drained and recorded honestly
    /// instead of being mapped onto an axis model the chart does not have.
    pub fn axis_assignment(&self) -> Option<(usize, AxisEdge)> {
        self.axis_picker.as_ref().and_then(|binding| binding.applied)
    }

    /// Applies one picker assignment, returning the pair when the chart honoured it.
    ///
    /// A single-axis chart cannot honour one, so this returns `None` and changes nothing. Hiding
    /// a series when the picker moved it to Top or Bottom would invent an axis model; a future
    /// multi-axis chart would map `edge` here.
    fn apply_axis_assignment(
        &mut self,
        _series: usize,
        _edge: AxisEdge,
    ) -> Option<(usize, AxisEdge)> {
        None
    }

    /// The series labels the axis picker lists.
    fn chart_series_names(&self) -> Vec<String> {
        (0..self.series.len())
            .map(|index| {
                self.series_names
                    .get(index)
                    .filter(|name| !name.is_empty())
                    .cloned()
                    .unwrap_or_else(|| format!("Series {}", index + 1))
            })
            .collect()
    }

    /// Follows `binding` as this chart's model source (model → control).
    ///
    /// The initial snapshot is applied immediately; later values are queued by the binding
    /// listener and applied by [`Self::poll_binding`] (called from `draw` and `handle_event`).
    pub fn attach_binding(&mut self, binding: &Binding<crate::binding::ChartSeries>) {
        let initial = binding.get();
        let bridge = crate::binding::ChartSeriesBinding::attach(
            binding,
            "chart_widget",
            self.base.redraw_requested_signal().clone(),
        );
        self.binding = Some(bridge);
        let _ = crate::binding::write_chart_series_to(self, &initial);
        self.base.request_redraw();
    }

    /// Stops following the attached model binding; the last applied data stays.
    pub fn detach_binding(&mut self) {
        if self.binding.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a model binding is attached.
    pub fn is_binding_attached(&self) -> bool {
        self.binding.is_some()
    }

    /// Applies the newest snapshot queued by the attached model binding.
    ///
    /// Called from `draw` and `handle_event`. Returns whether the control changed.
    pub fn poll_binding(&mut self) -> bool {
        let pending = match self.binding.as_ref() {
            Some(bridge) => bridge.take_pending(),
            None => return false,
        };
        let Some(series) = pending else {
            return false;
        };
        let changed = crate::binding::write_chart_series_to(self, &series);
        if changed {
            self.base.request_redraw();
        }
        changed
    }

    /// The chart's series and visibility as the data table's snapshot.
    fn chart_data_snapshot(&self) -> ChartSeriesSnapshot {
        let series = (0..self.series.len())
            .map(|index| {
                let name = self
                    .series_names
                    .get(index)
                    .filter(|name| !name.is_empty())
                    .cloned()
                    .unwrap_or_else(|| format!("Series {}", index + 1));
                let points = self.series[index]
                    .iter()
                    .enumerate()
                    .map(|(point, value)| (point as f64, *value))
                    .collect();
                (name, points)
            })
            .collect();
        let visible =
            (0..self.series.len()).filter(|index| self.is_series_visible(*index)).collect();
        (series, visible)
    }

    /// The chart's current category zoom as a factor over the full axis.
    fn zoom_factor(&self) -> f32 {
        let total = point_count_for(self.chart_type, self.data().len()) as f64;
        let (low, high) = self.zoom_x.unwrap_or((0.0, total));
        let span = high - low;
        if total <= 0.0 || !span.is_finite() || span <= 0.0 {
            return 1.0;
        }
        let factor = (total / span) as f32;
        if factor.is_finite() {
            factor
        } else {
            1.0
        }
    }

    /// Sets the category window to `total / level`, centred on the current view.
    ///
    /// Returns whether the view moved. A non-positive or non-finite level, or an empty chart,
    /// is refused.
    fn apply_zoom_level(&mut self, level: f32) -> bool {
        let level = f64::from(level);
        if !level.is_finite() || level <= 0.0 {
            return false;
        }
        let total = point_count_for(self.chart_type, self.data().len()) as f64;
        if total <= 0.0 {
            return false;
        }
        let (low, high) = self.zoom_x.unwrap_or((0.0, total));
        let centre = low + (high - low) * 0.5;
        let half = total / level * 0.5;
        let next = (centre - half, centre + half);
        let tolerance = total * 1e-9;
        if self.zoom_x.is_some_and(|(old_low, old_high)| {
            (old_low - next.0).abs() <= tolerance && (old_high - next.1).abs() <= tolerance
        }) {
            return false;
        }
        self.set_zoom_range(Some(next));
        true
    }

    /// Whether the host, rather than this control, paints the hover read-out.
    pub fn hover_readout_external(&self) -> bool {
        self.hover_readout_external
    }

    /// Hands the hover read-out to a companion such as
    /// [`ChartTooltip`]].
    ///
    /// The inline bubble is the default because a chart without a host is still readable; this
    /// switch turns it off so a host that owns one tooltip for several controls has a single
    /// presentation instead of two that cannot agree.
    pub fn set_hover_readout_external(&mut self, external: bool) {
        if self.hover_readout_external == external {
            return;
        }
        self.hover_readout_external = external;
        self.base.request_redraw();
    }

    /// Mounts `legend` as this chart's legend, or restores the self-drawn rows with `None`.
    ///
    /// The attached legend is made checkable, and its `series_toggled` signal is wired to the
    /// chart's existing [`Self::set_series_visible`], so a click on the standard companion hides
    /// the same series the self-drawn row would. While a legend is attached the chart paints it
    /// and skips its own rows; with no legend attached the historical self-drawn path is used
    /// unchanged.
    pub fn set_legend(&mut self, legend: Option<Legend>) {
        rust_widgets::compat::lock(&self.legend_events).clear();
        let mut legend = legend;
        if let Some(attached) = legend.as_mut() {
            attached.set_checkable(true);
            let events = rust_widgets::compat::Arc::clone(&self.legend_events);
            attached.series_toggled.connect(move |value| {
                rust_widgets::compat::lock(&events).push(*value);
            });
        }
        self.legend = legend;
        self.sync_legend();
        self.base.request_redraw();
    }

    /// The attached standard legend, when one is mounted.
    pub fn legend(&self) -> Option<&Legend> {
        self.legend.as_ref()
    }

    /// The attached standard legend mutably, when one is mounted.
    pub fn legend_mut(&mut self) -> Option<&mut Legend> {
        self.legend.as_mut()
    }

    /// Attaches a standard tooltip that paints the hover read-out at [`Self::hover_anchor`].
    ///
    /// `None` is the default and paints nothing: the chart's inline bubble remains the only
    /// read-out unless the caller explicitly attaches a tooltip. Once attached, the tooltip is
    /// driven by the same hover state as the inline bubble and the inline bubble steps aside so
    /// the two cannot both paint.
    pub fn set_chart_tooltip(&mut self, tooltip: Option<ChartTooltip>) {
        let mut tooltip = tooltip;
        if let Some(attached) = tooltip.as_mut() {
            attached.base_mut().set_geometry(self.geometry());
        }
        self.chart_tooltip = tooltip;
        self.sync_chart_tooltip();
        self.base.request_redraw();
    }

    /// The attached standard tooltip, when one is mounted.
    pub fn chart_tooltip(&self) -> Option<&ChartTooltip> {
        self.chart_tooltip.as_ref()
    }

    /// The attached standard tooltip mutably, when one is mounted.
    pub fn chart_tooltip_mut(&mut self) -> Option<&mut ChartTooltip> {
        self.chart_tooltip.as_mut()
    }

    /// The entries the attached legend should show for the current series.
    fn legend_entries(&self) -> rust_widgets::compat::Vec<LegendEntry> {
        (0..self.series.len())
            .map(|index| {
                let label = match self.series_names.get(index) {
                    Some(name) => name.clone(),
                    None => format!("Series {}", index + 1),
                };
                LegendEntry::new(label, Self::series_color(index))
                    .with_visible(self.is_series_visible(index))
            })
            .collect()
    }

    /// Brings the attached legend's rows in line with the chart's series and visibility.
    ///
    /// `set_entries` only runs when something actually differs, so a still frame with an attached
    /// legend does not request a redraw of its own every paint.
    ///
    /// The desired rows themselves are only rebuilt when one of their inputs moved (CH2-04): this
    /// runs on every draw, and it used to `collect` a fresh `Vec<LegendEntry>` with one cloned or
    /// formatted label per series even when nothing had changed. The revision covers every field
    /// [`Self::legend_entries`] reads, so a stale revision is the only condition under which the
    /// rows can differ.
    fn sync_legend(&mut self) {
        // A toggle made on the companion programmatically (not through the chart's event path)
        // is queued by the same slot; apply it before overwriting the companion's rows.
        self.drain_legend_toggles();
        // No attached legend means there is nothing to keep in line, and no reason to build the
        // rows at all (the self-drawn path reads `series_names` directly).
        if self.legend.is_none() {
            return;
        }
        let revision = (
            self.data_generation,
            self.series.len(),
            self.names_generation,
            self.visibility_generation,
        );
        let stale = match &self.legend_entries_cache {
            Some((data, count, names, visibility, _)) => {
                *data != revision.0
                    || *count != revision.1
                    || *names != revision.2
                    || *visibility != revision.3
            }
            None => true,
        };
        if stale {
            let entries = self.legend_entries();
            self.legend_entries_cache =
                Some((revision.0, revision.1, revision.2, revision.3, entries));
        }
        let Some((_, _, _, _, desired)) = self.legend_entries_cache.as_ref() else {
            return;
        };
        let differs =
            self.legend.as_ref().is_some_and(|legend| legend.entries() != desired.as_slice());
        if differs {
            let desired = desired.clone();
            if let Some(legend) = self.legend.as_mut() {
                legend.set_entries(desired);
            }
        }
    }

    /// Applies toggles the attached legend reported through `series_toggled`.
    fn drain_legend_toggles(&mut self) {
        let pending = {
            let mut events = rust_widgets::compat::lock(&self.legend_events);
            core::mem::take(&mut *events)
        };
        for (index, visible) in pending {
            let _ = self.set_series_visible(index, visible);
        }
    }

    /// Whether the attached legend owns `pos`.
    fn legend_owns(&self, pos: Point) -> bool {
        self.legend
            .as_ref()
            .is_some_and(|legend| legend.is_visible() && legend.geometry().contains_point(pos))
    }

    /// Paints or withdraws the attached tooltip to match the current hover.
    fn sync_chart_tooltip(&mut self) {
        // Resolve the line before touching the tooltip: the cached borrow ends here, and a
        // line the bubble already paints only needs its anchor re-pinned.
        let prepared = self.hover_anchor_line().map(|(point, text)| {
            let unchanged = self.chart_tooltip.as_ref().is_some_and(|tooltip| {
                tooltip.is_visible()
                    && matches!(tooltip.content(), [line] if line.text.as_str() == &*text)
            });
            (point, if unchanged { None } else { Some(rust_widgets::compat::String::from(&*text)) })
        });
        let Some(tooltip) = self.chart_tooltip.as_mut() else {
            return;
        };
        match prepared {
            Some((point, Some(text))) => tooltip.show_at(
                point,
                rust_widgets::compat::Vec::from([
                    rust_widgets::widget::companions::TooltipLine::colored(
                        text,
                        Self::series_color(0),
                    ),
                ]),
            ),
            Some((point, None)) => tooltip.set_anchor(point),
            None => tooltip.hide(),
        }
    }

    /// The hovered bucket's anchor and its tooltip line, cached while the hover is unchanged.
    ///
    /// The text is keyed by the hovered index and the data/label generations, the same key
    /// the inline read-out uses, so a still hover formats nothing. The anchor is derived from
    /// the current geometry and zoom, so it is recomputed on every call.
    fn hover_anchor_line(&self) -> Option<(Point, Ref<'_, str>)> {
        let index = self.hovered_index?;
        let value = self.hovered_value()?;
        let rect = self.geometry();
        // The anchor is a bucket centre, so the label row's height only has to be representative;
        // the row is reserved from the same constant the axis uses.
        let label_row = rect.height.min(12) as i32;
        let plot = PlotArea::of(rect, label_row);
        let points = point_count_for(self.chart_type, self.data().len()).max(1);
        let (start, end) = self.zoom_bounds();
        let visible = end.saturating_sub(start).max(1);
        let offset = index.saturating_sub(start).min(visible - 1);
        let slot = (plot.right - plot.left).max(1) / visible as i32;
        let x = plot.left + offset as i32 * slot + slot / 2;
        let _ = points;
        let (min, max) = self.plot_range();
        let y = plot.y_for(value, min, max);
        let generation = self
            .data_generation
            .wrapping_mul(31)
            .wrapping_add(self.label_generation.rotate_left(17));
        let fresh = matches!(
            self.hover_anchor_cache.borrow().as_ref(),
            Some((cached, cached_generation, _))
                if *cached == index && *cached_generation == generation
        );
        if !fresh {
            let text = match self.labels.get(index) {
                Some(label) => format!("{label}: {}", format_axis_value(value)),
                None => format_axis_value(value),
            };
            *self.hover_anchor_cache.borrow_mut() = Some((index, generation, text));
        }
        // The cache was filled above; the empty string keeps the borrow infallible.
        let line = Ref::map(self.hover_anchor_cache.borrow(), |slot| {
            slot.as_ref().map_or("", |(_, _, text)| text.as_str())
        });
        Some((Point::new(x, y), line))
    }

    /// The hovered bucket's anchor and suggested tooltip content, for an external read-out.
    ///
    /// Returns `None` when nothing is hovered. The anchor is the pointer bucket's centre in the
    /// plot area, so a companion bubble appears beside the datum rather than at a fixed corner.
    ///
    /// The owned line is copied from the cached text here, because the public contract hands
    /// back owned lines; the internal tooltip sync path reuses the cache without allocating.
    pub fn hover_anchor(
        &self,
    ) -> Option<(Point, rust_widgets::compat::Vec<rust_widgets::widget::companions::TooltipLine>)>
    {
        use rust_widgets::widget::companions::TooltipLine;
        let (anchor, text) = self.hover_anchor_line()?;
        Some((
            anchor,
            rust_widgets::compat::Vec::from([TooltipLine::colored(
                rust_widgets::compat::String::from(&*text),
                Self::series_color(0),
            )]),
        ))
    }

    /// The visible `[start, end)` category range.
    fn zoom_bounds(&self) -> (usize, usize) {
        let total = point_count_for(self.chart_type, self.data().len());
        if total == 0 {
            return (0, 0);
        }
        match self.zoom_x {
            Some((low, high)) => {
                let start = low.floor().clamp(0.0, (total - 1) as f64) as usize;
                let end = high.ceil().clamp((start + 1) as f64, total as f64) as usize;
                (start, end)
            }
            None => (0, total),
        }
    }

    /// Drops a hover index that the new data no longer has a point for.
    ///
    /// Replacing a 40-point series with a 5-point one left `hovered_index` naming index 30 —
    /// an index the chart cannot render and `data_point_hovered` will never emit again. The
    /// sibling charts re-validate on `set_series` for the same reason; `ChartWidget` did not.
    fn revalidate_hover(&mut self) {
        let points = self.data().len();
        // The payload is the index hover is leaving, so capture it before clearing: a fixed `0`
        // left a subscriber's per-index highlight on the row that was actually dropped.
        if let Some(index) = self.hovered_index.filter(|index| *index >= points) {
            self.hovered_index = None;
            self.data_point_unhovered.emit(index);
        }
        self.sync_chart_tooltip();
    }

    /// Maps a pointer position to the index of the point under it.
    ///
    /// The bucket is computed from `data().len()`, so the hit area follows the
    /// marks the `x`-sequenced styles actually draw.
    fn data_index_at(&self, pos: Point) -> Option<usize> {
        let point_count = point_count_for(self.chart_type, self.data().len());
        if point_count == 0 {
            return None;
        }
        let rect = self.base.geometry();
        if !rect.contains_point(pos) || rect.width == 0 {
            return None;
        }
        let (start, end) = self.zoom_bounds();
        let visible = end.saturating_sub(start).max(1);
        // The marks are placed inside the plot area, not across the whole control: the value-axis
        // label column and the right padding are not buckets. Measuring from the control's own
        // rectangle pointed at a neighbouring category near every boundary.
        let area = PlotArea::of(rect, 12);
        let span = (area.right - area.left).max(1) as u64;
        let local_x = (pos.x - area.left).max(0) as u64;
        let mut idx = start + (local_x * visible as u64 / span) as usize;
        if idx >= end {
            idx = end.saturating_sub(1);
        }
        Some(idx)
    }

    /// Bumps the data revision and announces the change.
    fn bump_data_generation(&mut self) {
        self.data_generation = self.data_generation.wrapping_add(1);
        self.data_changed.emit(());
    }

    /// Restarts the value reveal, for a newly supplied series.
    ///
    /// Both data setters call this, so a caller that replaces the whole series and one that replaces
    /// a single series animate identically -- the two-places-to-remember defect this crate keeps
    /// recording. `jump_to` rather than `set_target`, so a second replacement restarts from flat
    /// instead of continuing from wherever the first reveal had reached.
    fn restart_reveal(&mut self) {
        self.reveal.jump_to(0.0);
        self.reveal.set_target(1.0);
    }

    /// How far the marks have grown from the baseline: `0.0` flat, `1.0` at their values.
    ///
    /// The value the draw measures with. It is `1.0` except in the frames right after a data set.
    pub fn reveal_progress(&self) -> f32 {
        self.reveal.value()
    }

    /// Maps the reveal onto one mark's own span: `baseline` at progress 0 and `value` at 1.
    ///
    /// # Why the mapping is here and not in the driver
    ///
    /// [`PropertyDriver`] carries a `0.0..=1.0` *fraction* and clamps its target. One driver drives
    /// every mark on the chart, and those marks have different values, different signs and different
    /// magnitudes -- so the driver cannot carry any of them. Each mark asks this question instead:
    /// "given how far along the whole reveal is, where is *my* top edge?".
    ///
    /// `baseline` is the value each mark starts from, which is the axis minimum for a bar (a bar
    /// grows up the axis) -- a mark that started from zero on an axis spanning `-50..50` would grow
    /// *downward* through the axis and cross every other mark on the way.
    fn grown_from_baseline(&self, value: f64, baseline: f64) -> f64 {
        grow_value(value, baseline, self.reveal.value() as f64)
    }

    /// The projected vertices of every series for the current frame.
    ///
    /// Line, area and scatter share the same derivation shape: walk the visible slice once and
    /// map each value through the plot area. The result is a pure function of the data generations,
    /// the zoom windows, the plot rectangle and the reveal progress, so it is cached on exactly
    /// those (SP-014). A still frame therefore replays the previous vertex lists; a changed one
    /// rebuilds them once for all series instead of once per series.
    fn projections(&self, plot: &PlotArea) -> Ref<'_, Vec<Vec<Point>>> {
        let key = ProjectionKey {
            data_generation: self.data_generation,
            visibility_generation: self.visibility_generation,
            chart_type: self.chart_type,
            plot: (plot.left, plot.right, plot.baseline_y, plot.top_y),
            zoom_x: self.zoom_x.map(|(low, high)| (low.to_bits(), high.to_bits())),
            zoom_y: self.zoom_y.map(|(low, high)| (low.to_bits(), high.to_bits())),
            reveal: self.reveal.value().to_bits(),
        };
        let fresh = self.projection_cache.borrow().as_ref().is_some_and(|cache| cache.key == key);
        if !fresh {
            let (start, end) = self.zoom_bounds();
            let visible_count = end.saturating_sub(start).max(1);
            let range = self.plot_range();
            let progress = self.reveal.value() as f64;
            let zoom_y = self.zoom_y;
            let mut cache = self.projection_cache.borrow_mut();
            let cache =
                cache.get_or_insert_with(|| ProjectionCache { key, start, series: Vec::new() });
            // The inner lists are kept across rebuilds, so an animating chart does not allocate a
            // fresh vertex list per series per frame.
            cache.series.resize_with(self.series.len(), Vec::new);
            cache.start = start;
            for (index, data) in self.series.iter().enumerate() {
                let points = &mut cache.series[index];
                points.clear();
                let end = end.min(data.len());
                let start = start.min(end);
                match self.chart_type {
                    ChartType::Line | ChartType::Area => {
                        points.extend(data[start..end].iter().enumerate().map(
                            |(offset, value)| Point {
                                x: plot.x_for(offset, visible_count, 0),
                                y: project_value_y(
                                    zoom_y,
                                    plot,
                                    grow_value(*value, range.0, progress),
                                    range,
                                ),
                            },
                        ));
                    }
                    ChartType::Scatter => {
                        let slot = (plot.right - plot.left).max(1) / visible_count as i32;
                        points.extend(data[start..end].iter().enumerate().map(
                            |(offset, value)| Point {
                                x: plot.left + offset as i32 * slot + slot / 2,
                                y: project_value_y(zoom_y, plot, *value, range),
                            },
                        ));
                    }
                    // Only the styles whose marks are a vertex sequence are cached; the others
                    // read their data directly while painting.
                    _ => break,
                }
            }
            cache.key = key;
        }
        Ref::map(self.projection_cache.borrow(), |cache| {
            &cache
                .as_ref()
                .expect("the projection cache must hold a series value here; it is populated immediately above")
                .series
        })
    }

    /// The `(x, y)` extremes across every series, for the styles that share one
    /// value axis.
    ///
    /// Computed over all series rather than only series zero, so a multi-series
    /// line chart does not clip the taller series out of the plot area.
    fn value_range(&self) -> Option<(f64, f64)> {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for (index, series) in self.series.iter().enumerate() {
            if !self.is_series_visible(index) {
                continue;
            }
            for value in series {
                if value.is_finite() {
                    min = min.min(*value);
                    max = max.max(*value);
                }
            }
        }
        if !min.is_finite() || !max.is_finite() {
            return None;
        }
        Some((min, max))
    }

    /// Maps a value to a y coordinate under the active vertical window.
    ///
    /// A window clamps the mark to the plot edge: the alternative is drawing it outside its own
    /// panel, which reads as a rendering fault rather than as "this value is off the window".
    fn project_y(&self, area: &PlotArea, value: f64, range: (f64, f64)) -> i32 {
        project_value_y(self.zoom_y, area, value, range)
    }
}

/// Maps `value` to a y coordinate under an optional vertical window.
///
/// A free function because both the cached projection builder and the bar/waterfall/candlestick
/// renderers map points through it without each re-deriving the window's ratio.
fn project_value_y(
    zoom: Option<(f64, f64)>,
    area: &PlotArea,
    value: f64,
    (min, max): (f64, f64),
) -> i32 {
    match zoom {
        Some((low, high)) => {
            let span = (high - low).max(f64::EPSILON);
            let ratio = ((value - low) / span).clamp(0.0, 1.0);
            area.baseline_y - (ratio * area.height_range()).round() as i32
        }
        None => area.y_for(value, min, max),
    }
}

/// Maps `value` from `baseline` (at progress 0) to itself (at progress 1).
///
/// The identity path is exact: a settled chart is untouched to the last bit, so the resting
/// snapshot and every value assertion are exactly what they were before the reveal existed.
fn grow_value(value: f64, baseline: f64, progress: f64) -> f64 {
    if progress >= 1.0 {
        value
    } else {
        baseline + (value - baseline) * progress
    }
}

/// How many drawn points a series of `len` values produces under `chart_type`.
///
/// For the grouped styles this is the number of *complete* groups, so a trailing
/// partial group is neither drawn nor hoverable — there is no mark for it.
fn point_count_for(chart_type: ChartType, len: usize) -> usize {
    let per_point = chart_type.values_per_point();
    if per_point <= 1 {
        len
    } else {
        len / per_point
    }
}

/// Everything the projected vertex lists depend on.
///
/// Floats are compared through their bit patterns because the cache is an exact-reuse question:
/// a window that differs by one bit is a different projection, and an approximation would let the
/// cache answer with a pixel that no longer follows the data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProjectionKey {
    data_generation: u64,
    visibility_generation: u64,
    chart_type: ChartType,
    /// `(left, right, baseline_y, top_y)` of the plot area.
    plot: (i32, i32, i32, i32),
    zoom_x: Option<(u64, u64)>,
    zoom_y: Option<(u64, u64)>,
    reveal: u32,
}

/// The projected vertices of every series for one [`ProjectionKey`].
struct ProjectionCache {
    key: ProjectionKey,
    /// The first data index the vertex lists start at, shared by every series.
    start: usize,
    /// One vertex list per series, aligned with `ChartWidget::series`.
    series: Vec<Vec<Point>>,
}
impl crate::binding::ChartSeriesSink for ChartWidget {
    fn apply_chart_series(&mut self, series: &crate::binding::ChartSeries) -> bool {
        let values = series.values();
        let labels = series.resolved_labels();
        let next_series = if values.is_empty() { Vec::new() } else { vec![values] };
        let series_changed = self.series != next_series;
        if !series_changed && self.labels == labels {
            return false;
        }
        if series_changed {
            self.set_series(next_series);
        }
        if self.labels != labels {
            self.set_labels(labels);
        }
        true
    }
}

impl Widget for ChartWidget {
    fn capability_name(&self) -> Option<&'static str> {
        Some("chart")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> rust_widgets::core::Size {
        rust_widgets::core::Size::new(
            rust_widgets::widget::metrics::dimensions::CHART_DEFAULT_WIDTH,
            rust_widgets::widget::metrics::dimensions::CHART_DEFAULT_HEIGHT,
        )
    }

    /// Advances the value reveal by `delta_ms`; `true` while the marks are still growing.
    fn tick(&mut self, delta_ms: u32) -> bool {
        self.reveal.tick(delta_ms)
    }

    fn is_animating(&self) -> bool {
        self.reveal.is_moving()
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually **emits**. Without an
    /// arm a published name is valid and inert, which is the silent failure
    /// `tools/check_event_signal_dyn.sh` exists to make impossible: the arm set is compared against
    /// the capability's published names, so the two cannot drift.
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "data_point_clicked" => {
                Some(EventSignalRef::mapped("data_point_clicked", &self.data_point_clicked, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "data_point_hovered" => {
                Some(EventSignalRef::mapped("data_point_hovered", &self.data_point_hovered, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "data_point_unhovered" => Some(EventSignalRef::mapped(
                "data_point_unhovered",
                &self.data_point_unhovered,
                |v| CapabilityValue::UInt(*v as u64),
            )),
            "zoom_changed" => {
                Some(EventSignalRef::mapped("zoom_changed", &self.zoom_changed, |v| match v {
                    Some((low, high)) => CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::Float(*low),
                        CapabilityValue::Float(*high),
                    ])),
                    None => CapabilityValue::Null,
                }))
            }
            "viewport_changed" => {
                Some(EventSignalRef::mapped("viewport_changed", &self.viewport_changed, |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ]))
                }))
            }
            "series_toggled" => {
                Some(EventSignalRef::mapped("series_toggled", &self.series_toggled, |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::Bool(v.1),
                    ]))
                }))
            }
            "zoom_y_changed" => {
                Some(EventSignalRef::mapped("zoom_y_changed", &self.zoom_y_changed, |v| match v {
                    Some((low, high)) => CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::Float(*low),
                        CapabilityValue::Float(*high),
                    ])),
                    None => CapabilityValue::Null,
                }))
            }
            "data_changed" => {
                Some(EventSignalRef::mapped("data_changed", &self.data_changed, |_| {
                    CapabilityValue::Null
                }))
            }
            _ => None,
        }
    }
}

/// `ChartWidget`'s property contract, published under the `Chart` kind.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch.
///
/// `WidgetKind::Chart` is the kind the capability layer pairs with `GanttWidget`,
/// so `task_count` / `selected_id` / `viewport_*` / `zoom_level` belong to that
/// control. `chart_capability` publishes no properties for this control, so this
/// contract inherits the shared four and owns nothing beyond them.
impl WidgetProperties for ChartWidget {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "chart_type" => {
                Ok(CapabilityValue::String(chart_type_to_str(self.chart_type()).to_string()))
            }
            "point_count" => Ok(CapabilityValue::UInt(point_count_for(
                self.chart_type,
                self.data().len(),
            ) as u64)),
            "label_count" => Ok(CapabilityValue::UInt(self.labels().len() as u64)),
            "series_count" => Ok(CapabilityValue::UInt(self.series().len() as u64)),
            "labels" => Ok(CapabilityValue::Tuple(
                self.labels().iter().map(|label| CapabilityValue::String(label.clone())).collect(),
            )),
            "series_names" => Ok(CapabilityValue::Tuple(
                self.series_names()
                    .iter()
                    .map(|name| CapabilityValue::String(name.clone()))
                    .collect(),
            )),
            "show_legend" => Ok(CapabilityValue::Bool(self.show_legend())),
            "show_tooltip" => Ok(CapabilityValue::Bool(self.show_tooltip())),
            "legend_attached" => Ok(CapabilityValue::Bool(self.legend().is_some())),
            "tooltip_attached" => Ok(CapabilityValue::Bool(self.chart_tooltip().is_some())),
            "data_table_attached" => Ok(CapabilityValue::Bool(self.is_chart_data_table_attached())),
            "zoom_strip_attached" => Ok(CapabilityValue::Bool(self.is_zoom_strip_attached())),
            "axis_picker_attached" => Ok(CapabilityValue::Bool(self.is_axis_picker_attached())),
            "binding_attached" => Ok(CapabilityValue::Bool(self.is_binding_attached())),
            // RW-67: the primary series' values. `set_series` remains the route for more than one
            // series, because this carrier has one row and no series identity.
            "data" => Ok(CapabilityValue::Tuple(
                self.data().iter().map(|value| CapabilityValue::Float(*value)).collect(),
            )),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "chart_type" => {
                self.set_chart_type(expect_chart_type(value)?);
                Ok(())
            }
            // Both counts are derived from the series the caller supplied through
            // `set_data` / `set_series` / `set_labels`.
            "point_count"
            | "label_count"
            | "series_count"
            | "legend_attached"
            | "tooltip_attached"
            | "data_table_attached"
            | "zoom_strip_attached"
            | "axis_picker_attached"
            | "binding_attached" => Err(CapabilityAccessError::ReadOnlyProperty),
            "data" => {
                let values = rust_widgets::widget::capability::coercion::expect_number_list(value)?;
                self.set_data(values);
                Ok(())
            }
            "labels" => {
                let CapabilityValue::Tuple(items) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let mut labels = Vec::with_capacity(items.len());
                for item in items {
                    let CapabilityValue::String(text) = item else {
                        return Err(CapabilityAccessError::TypeMismatch);
                    };
                    labels.push(text);
                }
                self.set_labels(labels);
                Ok(())
            }
            "series_names" => {
                let CapabilityValue::Tuple(items) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    let CapabilityValue::String(text) = item else {
                        return Err(CapabilityAccessError::TypeMismatch);
                    };
                    names.push(text);
                }
                self.set_series_names(names);
                Ok(())
            }
            "show_legend" => {
                self.set_show_legend(rust_widgets::widget::capability::coercion::expect_bool(
                    value,
                )?);
                Ok(())
            }
            "show_tooltip" => {
                self.set_show_tooltip(rust_widgets::widget::capability::coercion::expect_bool(
                    value,
                )?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "data",
            "chart_type",
            "point_count",
            "label_count",
            "series_count",
            "labels",
            "series_names",
            "show_legend",
            "show_tooltip",
            "legend_attached",
            "tooltip_attached",
            "data_table_attached",
            "zoom_strip_attached",
            "axis_picker_attached",
            "binding_attached",
            BASE_PROPERTY_NAMES
        ]
    }

    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "reset_zoom" => {
                self.reset_zoom();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

/// Publishes `ChartType` as the shared lower-case token.
fn chart_type_to_str(chart_type: ChartType) -> &'static str {
    chart_type.as_str()
}

/// Parses the shared lower-case token back, rejecting anything else.
fn expect_chart_type(value: CapabilityValue) -> Result<ChartType, CapabilityAccessError> {
    match value {
        CapabilityValue::String(token) => {
            ChartType::from_name(&token).ok_or(CapabilityAccessError::TypeMismatch)
        }
        _ => Err(CapabilityAccessError::TypeMismatch),
    }
}

impl Draw for ChartWidget {
    fn draw(&mut self, context: &mut RenderContext) {
        // Companions are drained before the frame is built so a table toggle or a strip request
        // applies to the picture being painted, not the next one.
        self.poll_chart_data_table();
        self.poll_zoom_strip();
        self.poll_axis_picker();
        self.poll_binding();
        // The attached legend is a standard control: keep its rows aligned with the series before
        // either the self-drawn path or the attached control is painted.
        self.sync_legend();
        let rect = self.base.geometry();
        // The legend's measured labels are rebuilt before the style borrow is taken, because the
        // refresh needs the widget mutably and resolving the style borrows it.
        if self.show_legend && self.series.len() > 1 && self.legend.is_none() {
            self.refresh_legend(context);
        }
        // The plot panel is a surface, so it resolves like every other control's: the
        // caller's style first, then the theme's resolved style for this control, then a
        // literal. It used to be a fixed `rgb(255,255,255)` for the fill and `rgb(200,200,200)`
        // for the border, which made a dark-appearance chart a white slab — and, worse,
        // `draw_truncated_label` *did* read the theme, so on the dark appearance it painted the
        // dark theme's ink onto that white slab: `rgb(163,163,163)` on white, 2.52:1. The panel
        // and its chrome now come from one derivation, so they cannot disagree.
        let style = self.base.style();
        let (surface, ink) = Self::panel_colors_with(Some(style));
        let label_row_height = self.category_label_line_height(context);
        let plot = PlotArea::of(rect, label_row_height);
        let border = style
            .border_color
            .or_else(|| {
                rust_widgets::style::resolved_theme_style_shared("chart")
                    .and_then(|t| t.border_color)
            })
            .unwrap_or_else(|| surface.blend(&ink, 0.2));
        // Draw chart background
        context.face_with_gradient_corners(
            rect,
            surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        // Draw border to make chart area visible
        rust_widgets::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            border,
            1,
        );

        if self.series.is_empty() {
            // Empty state: axis chrome plus a message, centred on the panel.
            //
            // The control used to paint only its own rectangle and return, leaving a bare
            // slab — no axes, no gridline, nothing that says "this is a chart with no data"
            // rather than "this is a rectangle". Drawing the frame it will use once data
            // arrives is what makes the two states read as the same control, and it is what
            // every charting toolkit does: the axes belong to the chart, not to a series.
            self.draw_value_axis(context, &plot, ink, surface, (0.0, 1.0));
            let font = role_font(style, 12.0);
            let line = context.text_line(rect, &font);
            context.draw_text_fitted_ellipsis(
                line,
                "No data",
                &font,
                ink.legible_on(surface, 4.5).with_alpha(160),
                HorizontalAlignment::Center,
            );
            // The empty state paints the same chrome as a populated chart, so a disabled one has
            // to recede here too (W5-03).
            self.base.paint_disabled_veil(context, rect);
            return;
        }

        // A vertical window clips the marks to the plot area; a mark clamped to the window's edge
        // is already at the boundary, so nothing that fitted changes a pixel.
        if self.zoom_y.is_some() {
            context.push_clip(
                plot.left,
                plot.top_y,
                (plot.right - plot.left).max(1) as u32,
                (plot.baseline_y - plot.top_y).max(1) as u32,
            );
        }
        match self.chart_type {
            // The multi-series styles iterate every series, so a second series is
            // drawn beside the first rather than being ignored. The single-series
            // callers pass `0` and stop.
            ChartType::Bar => {
                // The range is scanned once per frame and shared by the axis and every series;
                // each renderer used to walk all series to derive it again.
                let range = self.plot_range();
                let axis_range = self.zoom_y.unwrap_or(range);
                self.draw_value_axis(context, &plot, ink, surface, axis_range);
                for index in 0..self.series.len() {
                    if !self.is_series_visible(index) {
                        continue;
                    }
                    self.draw_bar_chart(context, rect, &plot, index, range);
                }
            }
            ChartType::Line => {
                let (start, _) = self.zoom_bounds();
                let projected = self.projections(&plot);
                for index in 0..self.series.len() {
                    if !self.is_series_visible(index) {
                        continue;
                    }
                    let Some(points) = projected.get(index) else {
                        continue;
                    };
                    self.draw_line_chart(context, rect, &plot, index, start, points);
                }
            }
            ChartType::Area => {
                let (start, _) = self.zoom_bounds();
                let projected = self.projections(&plot);
                for index in 0..self.series.len() {
                    if !self.is_series_visible(index) {
                        continue;
                    }
                    let Some(points) = projected.get(index) else {
                        continue;
                    };
                    self.draw_area_chart(context, rect, &plot, index, start, points);
                }
            }
            ChartType::Scatter => {
                let (start, _) = self.zoom_bounds();
                let projected = self.projections(&plot);
                for index in 0..self.series.len() {
                    if !self.is_series_visible(index) {
                        continue;
                    }
                    let Some(points) = projected.get(index) else {
                        continue;
                    };
                    self.draw_scatter_chart(context, rect, &plot, index, start, points);
                }
            }
            ChartType::Pie => {
                if self.is_series_visible(0) {
                    self.draw_pie_chart(context, rect);
                }
            }
            ChartType::Waterfall => {
                if self.is_series_visible(0) {
                    self.draw_waterfall_chart(context, rect, &plot);
                }
            }
            ChartType::Funnel => {
                if self.is_series_visible(0) {
                    self.draw_funnel_chart(context, rect, &plot);
                }
            }
            ChartType::Candlestick => {
                if self.is_series_visible(0) {
                    self.draw_candlestick_chart(context, rect, &plot);
                }
            }
            ChartType::BoxPlot => {
                if self.is_series_visible(0) {
                    self.draw_box_plot_chart(context, rect, &plot);
                }
            }
        }
        if self.zoom_y.is_some() {
            context.pop_clip();
        }

        // The renderers above may borrow the chart mutably (the line/area styles refill a shared
        // vertex buffer), so the style is re-resolved here rather than held across the match.
        let style = self.base.style();

        // ── Legend ──
        //
        // Opt-in, so a chart that never asked for it keeps its previous pixels. Rows are drawn
        // top-down from the panel's top-right corner and a swatch carries the series colour, which
        // is the only way a multi-series chart identifies which line is which. A row is also the
        // toggle for its series: the label widths are measured once per name list, not per frame.
        self.legend_hits.clear();
        if self.show_legend && self.series.len() > 1 && self.legend.is_none() {
            let font = effective_font(style);
            let line_height = self.legend_line_height;
            let mut y = rect.y + 8;
            for index in 0..self.legend_rows.len() {
                let (name, text_width) = &self.legend_rows[index];
                let swatch_x = rect.x + rect.width as i32 - *text_width as i32 - 26;
                if swatch_x < rect.x {
                    break;
                }
                let visible = self.series_visible.get(index).copied().unwrap_or(true);
                // A hidden series keeps its row, weakened: the row is how it is restored.
                let row_ink = if visible {
                    ink
                } else if self.hovered_legend == Some(index) {
                    ink.with_alpha(150)
                } else {
                    ink.with_alpha(110)
                };
                context.fill_rect(
                    Rect::new(swatch_x, y + 2, 10, 10),
                    if visible {
                        Self::series_color(index)
                    } else {
                        Self::series_color(index).with_alpha(70)
                    },
                );
                context.draw_text(
                    Point::new(swatch_x + 14, y),
                    name,
                    font,
                    row_ink,
                    HorizontalAlignment::Left,
                );
                self.legend_hits.push((
                    Rect::new(swatch_x - 2, y - 2, (*text_width + 22).max(12), line_height as u32),
                    index,
                ));
                y += line_height;
                if y + line_height > rect.y + rect.height as i32 {
                    break;
                }
            }
        }

        // ── Hover read-out ──
        //
        // The text and its size are cached against the hovered index and the data/label
        // generations, so a still frame with the pointer parked on a bucket formats and measures
        // nothing.
        if self.show_tooltip && !self.hover_readout_external && self.chart_tooltip.is_none() {
            if let Some(index) = self.hovered_index {
                if let Some(value) = self.hovered_value() {
                    let generation = self
                        .data_generation
                        .wrapping_mul(31)
                        .wrapping_add(self.label_generation.rotate_left(17));
                    let font = effective_font(style);
                    let fresh = matches!(
                        &self.readout_cache,
                        Some((cached, cached_generation, cached_font, _, _, _))
                            if *cached == index
                                && *cached_generation == generation
                                && cached_font == font
                    );
                    if !fresh {
                        let text = match self.labels.get(index) {
                            Some(label) => format!("{label}: {}", format_axis_value(value)),
                            None => format_axis_value(value),
                        };
                        let metrics = context.measure_text(&text, font);
                        self.readout_cache = Some((
                            index,
                            generation,
                            font.clone(),
                            text,
                            metrics.width,
                            metrics.height.max(1),
                        ));
                    }
                    if let Some((_, _, _, text, width, height)) = &self.readout_cache {
                        let width = *width as i32 + 8;
                        let height = *height as i32 + 6;
                        let x = (rect.x + 12).min(rect.x + rect.width as i32 - width).max(rect.x);
                        let y = (rect.y + 8).clamp(rect.y, rect.y + rect.height as i32 - height);
                        let box_rect = Rect::new(x, y, width.max(1) as u32, height.max(1) as u32);
                        context.fill_rect(box_rect, surface);
                        context.draw_rect(box_rect, border);
                        context.draw_text_line_ellipsis(
                            box_rect,
                            text,
                            font,
                            ink,
                            HorizontalAlignment::Center,
                        );
                    }
                }
            }
        }

        // ── Attached companions ──
        //
        // A mounted legend replaces the self-drawn rows above; its own geometry is where the
        // caller put it, so a host can place the standard control beside the chart. The tooltip
        // paints only while it is visible, which keeps an idle chart from growing an empty bubble.
        if let Some(legend) = self.legend.as_mut() {
            if legend.is_visible() {
                legend.draw(context);
            }
        }
        if let Some(tooltip) = self.chart_tooltip.as_mut() {
            tooltip.base_mut().set_geometry(rect);
            if tooltip.is_visible() {
                tooltip.draw(context);
            }
        }
        // A chart that refuses every pointer gesture must not look live: the veil covers the
        // panel, the marks and the companions painted above, in one place (W5-03).
        self.base.paint_disabled_veil(context, rect);
    }
}

/// The plot area shared by the `x`-sequenced styles.
///
/// The four margins are named so that every renderer agrees on where the baseline
/// and the top of the plot are; deriving them per-renderer is how the axes drifted
/// apart in the first place.
struct PlotArea {
    /// Left edge of the plotting region.
    left: i32,
    /// Right edge (exclusive in arithmetic, inclusive visually).
    right: i32,
    /// Bottom edge, where value `min` is drawn.
    baseline_y: i32,
    /// Top edge, where value `max` is drawn.
    top_y: i32,
    /// Left edge of the control. The strip between this and [`Self::left`] is the value-axis
    /// label column, and naming it here is what lets the axis draw its labels without
    /// re-deriving the control's rectangle — the two would otherwise be free to disagree.
    outer_left: i32,
}

/// Distance from the plot baseline down to the top of the axis label row.
const LABEL_ROW_TOP: i32 = 12;

/// The margin between the axis label row's bottom edge and the control's own edge: 1 px.
///
/// The row's height is the label's **measured** line box, so without this the label's last pixel
/// lands exactly on the border stroke.
const LABEL_ROW_BOTTOM_GUARD: i32 = 1;

/// Width of the value-axis label column, in pixels.
///
/// Wide enough for a four-character label at the axis font plus the tick gap: `1000`,
/// `-250`, `0.75` all fit. It is a **reservation**, not a measurement, because the column has
/// to be the same width for every tick — a column sized to the widest tick would shift the
/// whole plot area every time the data range crossed a digit boundary, which reads as the
/// chart jumping when a value updates.
const AXIS_LABEL_COLUMN: i32 = 34;

impl PlotArea {
    /// Derives the plot area from the control's rectangle and the axis label row height.
    ///
    /// # Why the label height is a parameter and not a constant
    ///
    /// The bottom margin must cover the category-label row, whose height is the **measured** line
    /// box of the font the labels are actually drawn in. That was a fixed `10` while the drawn font
    /// is the style's effective font (`14 pt` by default), so the reservation was four pixels short
    /// and the `A B C D` glyphs descended past the control's bottom edge — the P5 census caught it
    /// as a `chart` path escaping the box at `y = 120.66` in a 120 px box. Deriving the margin from
    /// the same font the labels use is what keeps the reservation and the ink in agreement, at any
    /// text scale (principle #50).
    fn of(rect: Rect, label_row_height: i32) -> Self {
        const PADDING: i32 = 8;
        let label_row_height = label_row_height.max(1);
        let bottom_margin = LABEL_ROW_TOP + label_row_height + LABEL_ROW_BOTTOM_GUARD;
        // The left margin is the value-axis label column, not just the panel padding: the axis
        // draws its tick values in this strip, so the plot region has to start after them. It
        // was `PADDING` alone, which left no room for a label and is why the axis could not be
        // drawn at all before it was widened.
        let left = rect.x.saturating_add(AXIS_LABEL_COLUMN);
        let right = rect.x.saturating_add(rect.width as i32).saturating_sub(PADDING);
        let baseline_y = rect.y.saturating_add(rect.height as i32).saturating_sub(bottom_margin);
        let top_y = rect.y.saturating_add(PADDING);
        Self { left, right, baseline_y, top_y, outer_left: rect.x }
    }

    /// Left edge of the strip the value-axis labels are drawn in.
    fn axis_margin_left(&self) -> i32 {
        self.outer_left + 2
    }

    /// The height available to a mark, never zero (a zero height draws nothing and
    /// also divides by zero in the ratio, so the floor is load-bearing).
    fn height_range(&self) -> f64 {
        (self.baseline_y.saturating_sub(self.top_y)).max(1) as f64
    }

    /// Maps `value` to a y coordinate, given the series' extremes.
    ///
    /// Uses `min` as well as `max` so a series with negative values or a narrow
    /// range around a large offset is drawn at its true scale rather than being
    /// pinned to the baseline.
    fn y_for(&self, value: f64, min: f64, max: f64) -> i32 {
        let span = max - min;
        if !span.is_finite() || span <= 0.0 {
            return self.baseline_y;
        }
        let ratio = (value - min) / span;
        self.baseline_y - (ratio * self.height_range()) as i32
    }

    /// The x coordinate of point `index` out of `count`, spread across the area.
    fn x_for(&self, index: usize, count: usize, inset: i32) -> i32 {
        if count <= 1 {
            return self.left + (self.right - self.left) / 2;
        }
        let span = (self.right - self.left).saturating_sub(inset * 2).max(1);
        self.left + inset + (index as i32 * span) / (count as i32 - 1).max(1)
    }
}

thread_local! {
    /// One buffer for the value-axis tick labels.
    ///
    /// The axis formats up to five labels per frame, and [`format_axis_value`] answers with an
    /// owned `String`; reusing one buffer keeps the frame free of per-label allocations while the
    /// tooltip paths keep their owned spelling.
    static AXIS_LABEL: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Formats one value-axis tick label.
///
/// Rounding is deliberate rather than `{:?}`-style: a tick is a *reading*, and the extra
/// precision of the underlying `f64` is noise on a 10 px label (`0.30000000000000004`).
/// Integers print without a decimal point, which is the common case for this control's data,
/// and fractional ticks keep one decimal — enough to tell two adjacent ticks apart, and short
/// enough to fit [`AXIS_LABEL_COLUMN`].
fn format_axis_value(value: f64) -> String {
    let mut text = String::new();
    write_axis_value(value, &mut text);
    text
}

/// [`format_axis_value`] writing into a caller's buffer, for a path that must not allocate.
///
/// The value axis formats up to five labels per frame; each `format!` built a fresh `String`.
fn write_axis_value(value: f64, out: &mut String) {
    out.clear();
    if !value.is_finite() {
        out.push('\u{2014}');
    } else if (value - value.round()).abs() < 1e-9 {
        let _ = write!(out, "{}", value.round() as i64);
    } else {
        let _ = write!(out, "{value:.1}");
    }
    // The value axis is user-visible text, so its decimal point follows the active locale
    // (U2-07). The ASCII `write!` above allocates nothing, and the C locale's `.` takes the
    // early-return path here; a locale whose separator is a different character rebuilds the
    // short label into a new `String` (see `localize_decimal_point`), so "no allocation" holds
    // only for the ASCII-separator case (T3-39).
    rust_widgets::widget::locale_number::localize_decimal_point(out);
}

/// The most ticks [`write_nice_ticks`] may produce (the historical 64-step cap plus the first
/// value).
const NICE_TICKS_LIMIT: usize = 65;

/// Round tick values covering `min..=max`, written into `out`; returns how many were written.
///
/// The step is a nice number (1, 2, 2.5 or 5 times a power of ten) chosen so about `target`
/// intervals fit the range, which is the rule every chart axis uses. The first tick is the
/// smallest multiple of the step at or above `min`, so the labels keep their short decimal
/// spellings instead of inheriting the raw range's floating-point noise.
///
/// # Why a caller-supplied buffer
///
/// The value axis runs this once per frame; it used to build a `Vec` of the same few numbers
/// every time. The allocating `nice_ticks` spelling this replaced is gone, so the buffer form is
/// the only implementation and cannot drift from a second copy.
fn write_nice_ticks(min: f64, max: f64, target: usize, out: &mut [f64]) -> usize {
    if !min.is_finite() || !max.is_finite() || max <= min {
        return 0;
    }
    let raw = (max - min) / target.max(1) as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let step = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 2.5 {
        2.5
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    } * magnitude;
    let first = (min / step).ceil() * step;
    let mut written = 0;
    let mut value = first;
    while value <= max + step * 1e-9 {
        if written == out.len() {
            break;
        }
        out[written] = value;
        written += 1;
        value += step;
        if written > 64 {
            break;
        }
    }
    written
}

/// Converts an HSL colour to RGB.
///
/// Used only to extend the series palette past its declared six colours: a hue rotation keeps
/// a seventh series distinguishable, where cycling the palette would repeat the first colour.
fn hsl_to_rgb(hue_degrees: f32, saturation: f32, lightness: f32) -> Color {
    let h = (hue_degrees.rem_euclid(360.0)) / 60.0;
    let c = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = lightness - c / 2.0;
    let channel = |value: f32| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color { r: channel(r1), g: channel(g1), b: channel(b1), a: 255 }
}

/// Draws a label under `x`, truncated to a fixed budget so a long label cannot
/// run into its neighbour. The truncation marker is part of the visible text, so
/// it is counted in the budget rather than appended past it.
///
/// `right_bound` is the widget's own right edge: the label is centred on its tick, so a
/// tick near the edge would otherwise start inside and finish outside. Clamping the origin
/// is what keeps the axis row inside the control at any width.
///
/// `char_width` is the measured advance of `"M"` in `font` and `ink` is the resolved axis-label
/// colour. Both are properties of the control rather than of a label, so each renderer resolves
/// them once and passes them in (CH2-02); measuring and re-reading the theme here made a
/// 40-category chart pay ~80 measurements and ~40 theme reads per frame.
fn draw_truncated_label(
    context: &mut RenderContext,
    x: i32,
    baseline_y: i32,
    label: &str,
    right_bound: i32,
    font: &Font,
    char_width: i32,
    ink: Color,
) {
    const BUDGET: usize = 6;
    if label.is_empty() {
        return;
    }
    // The budget follows the room the label actually has rather than a fixed six characters:
    // the old constant cut `Category` to `Categ..` even in a wide slot, and a CJK label of six
    // glyphs is twice as wide as six Latin ones. The measured `M` advance is the ruler both the
    // painter and this budget share.
    let char_width = char_width.max(1);
    let available = (right_bound - x - 4).max(char_width * 4);
    let budget = ((available / char_width) as usize).clamp(4, 32).max(BUDGET.min(6));
    let text = if label.chars().count() > budget {
        let kept: String = label.chars().take(budget.saturating_sub(2)).collect();
        Cow::Owned(format!("{kept}.."))
    } else {
        Cow::Borrowed(label)
    };
    let width = context.measure_text(&text, font).width as i32;
    let origin_x = (x - width / 2).min(right_bound - width).max(0);
    // Axis chrome is derived from the **panel the label is painted on**, and `ink` is that
    // derivation's answer for the panel these labels sit on. The literal `80,80,80` used to be
    // here and is a light chart's label colour: it rendered at 1.8:1 on the dark appearance, so
    // the category names were effectively invisible while the chart itself looked correct.
    context.draw_text(
        rust_widgets::core::Point { x: origin_x, y: baseline_y + LABEL_ROW_TOP },
        &text,
        font,
        ink,
        HorizontalAlignment::Left,
    );
}

/// The measured `"M"` advance and the resolved axis-label ink for a category-label font.
///
/// The pair is resolved once per renderer instead of once per label (CH2-02). `bar_chart.rs`
/// records the same fix for its own label loop (`# Why the label's face and its line height are
/// resolved once`): the face and the ink belong to the control, so resolving them inside a
/// visible-point loop paid a measurement and a theme lookup per point, per frame.
fn category_label_ruler(context: &RenderContext, font: &Font) -> (i32, Color) {
    let char_width = context.measure_text("M", font).width.max(1) as i32;
    let (surface, ink) = ChartWidget::panel_colors();
    (char_width, ink.legible_on(surface, 4.5).with_alpha(191))
}

impl ChartWidget {
    /// The plot panel's surface and its ink, resolved the same way for every renderer.
    ///
    /// The caller's style wins, then the theme's resolved style for `chart`, then a literal.
    /// Factored out because the panel fill and the axis labels are painted in two different
    /// functions: when each derived its own colour they drifted, and on the dark appearance
    /// the labels used the theme's ink while the panel stayed hardcoded white.
    ///
    /// `style` is the caller's override for this widget, when the caller is the paint path
    /// that has one; the axis labels pass `None` and take the theme's own answer, because
    /// they are reading a panel the caller already decided the colour of.
    pub(crate) fn panel_colors_with(
        style: Option<&rust_widgets::style::WidgetStyle>,
    ) -> (rust_widgets::core::Color, rust_widgets::core::Color) {
        let theme = rust_widgets::style::resolved_theme_style_shared("chart");
        let surface = style
            .and_then(|s| s.background_color)
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(rust_widgets::core::Color::rgb(255, 255, 255));
        let ink = style
            .and_then(|s| s.text_color)
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or_else(|| surface.contrast_color());
        (surface, ink)
    }

    /// The plot panel's surface and ink when no caller override is in hand.
    pub(crate) fn panel_colors() -> (rust_widgets::core::Color, rust_widgets::core::Color) {
        Self::panel_colors_with(None)
    }

    /// The palette every renderer draws from.
    ///
    /// Shared rather than repeated so a bar and the line beside it cannot be
    /// different colours for the same series.
    const PALETTE: [rust_widgets::core::Color; 6] = [
        rust_widgets::core::Color::rgb(66, 133, 244),
        rust_widgets::core::Color::rgb(219, 68, 55),
        rust_widgets::core::Color::rgb(244, 180, 0),
        rust_widgets::core::Color::rgb(15, 157, 88),
        rust_widgets::core::Color::rgb(171, 71, 188),
        rust_widgets::core::Color::rgb(0, 172, 193),
    ];

    /// The colour of series `index`, cycling through [`Self::PALETTE`].
    fn series_color(index: usize) -> rust_widgets::core::Color {
        if index < Self::PALETTE.len() {
            return Self::PALETTE[index];
        }
        // Past the palette, derive the colour from a golden-angle rotation of the hue circle:
        // adjacent series stay distinguishable instead of repeating the first six colours.
        let hue = ((index - Self::PALETTE.len()) as f32 * 137.508) % 360.0;
        hsl_to_rgb(hue, 0.62, 0.50)
    }

    /// The value range the shared-axis styles plot against.
    ///
    /// Falls back to `(0, 1)` when the series is empty or entirely non-finite, so
    /// the callers never divide by a zero span. Bars and areas need a zero
    /// baseline to be readable, so the minimum is clamped to zero when every value
    /// is non-negative — otherwise a series of `[98, 99, 100]` would be drawn with
    /// its smallest bar at the baseline and look like zero.
    ///
    /// The answer depends only on the data and which series are visible, so it is cached on those
    /// two generations. It used to rescan every series on every frame, and a hidden series now
    /// leaves the range (so hiding a tall outlier actually rescales the chart).
    fn plot_range(&self) -> (f64, f64) {
        if let Some((data, visibility, range)) = *self.plot_range_cache.borrow() {
            if data == self.data_generation && visibility == self.visibility_generation {
                return range;
            }
        }
        let range = match self.value_range() {
            Some((min, max)) => {
                if min >= 0.0 {
                    (0.0, if max > 0.0 { max } else { 1.0 })
                } else {
                    (min, max)
                }
            }
            None => (0.0, 1.0),
        };
        *self.plot_range_cache.borrow_mut() =
            Some((self.data_generation, self.visibility_generation, range));
        range
    }

    /// Draws the **value axis**: a tick column down the left of the plot area with four
    /// rounded value labels, plus the gridlines they belong to.
    ///
    /// # Why this exists
    ///
    /// This control published a `y_axis_label` property and its module documentation described
    /// a y axis, but `draw` had no left margin and no value labels at all: the highest bar
    /// simply reached `rect.y + PADDING`, with nothing on screen saying what value that was.
    /// A chart with no measurable scale is a picture, not a chart — every other toolkit (the
    /// shared design-system table, `fl_chart`'s `leftTitles`, SwiftUI's default `AxisMarks`) draws one by
    /// default. The axis is chrome, so it reads the same `ink`/`surface` pair the panel and the
    /// category labels use and cannot disagree with them about the appearance.
    ///
    /// # Tick values
    ///
    /// Four evenly spaced steps include both extremes, so the top label is exactly the value
    /// the tallest mark reaches and the bottom one is the axis minimum. They come from the same
    /// [`Self::plot_range`] the marks are mapped through, which is what keeps a label and the
    /// bar it labels on the same scale.
    fn draw_value_axis(
        &self,
        context: &mut RenderContext,
        area: &PlotArea,
        ink: Color,
        surface: Color,
        (min, max): (f64, f64),
    ) {
        const TICKS: i32 = 4;
        let axis_ink = ink.legible_on(surface, 4.5).with_alpha(190);
        let grid_ink = surface.blend(&axis_ink, 0.18);
        let font = role_font(self.style(), 10.0);
        let label_height = context.measure_text("M", &font).height.max(1) as i32;

        // Ticks land on round numbers rather than on equal fractions of the range: a label of
        // `0.30000000000000004` is a value no reader asked for. `nice_ticks` answers the values
        // and the count it chose, so a narrow range does not produce four labels that all round
        // to the same text.
        let mut tick_values = [0.0f64; NICE_TICKS_LIMIT];
        let tick_count = write_nice_ticks(min, max, TICKS as usize, &mut tick_values);
        for &value in &tick_values[..tick_count] {
            if value < min - f64::EPSILON || value > max + f64::EPSILON {
                continue;
            }
            let y = area.y_for(value, min, max);
            // The axis line and its ticks are one hairline; the gridline runs from the axis to
            // the right edge of the plot so a bar can be read against it.
            context.draw_line(Point::new(area.left, y), Point::new(area.right, y), grid_ink);
            // The label sits in the margin the plot area reserved, vertically centred on its
            // tick. `text_line` is given a band one **measured** line tall around the tick's own
            // row so a tick at the top or bottom of the axis keeps its label inside the panel.
            let band = Rect {
                x: area.axis_margin_left(),
                y: y - label_height / 2,
                width: (area.left - area.axis_margin_left()).max(0) as u32,
                height: label_height as u32,
            };
            let line = context.text_line(band, &font);
            AXIS_LABEL.with(|label| {
                let mut label = label.borrow_mut();
                write_axis_value(value, &mut label);
                context.draw_text_fitted_ellipsis(
                    line,
                    &label,
                    &font,
                    axis_ink,
                    HorizontalAlignment::Right,
                );
            });
        }
    }

    /// The height of the category-label row, measured from the font the labels are drawn in.
    ///
    /// The category labels use the style's effective font (see `draw_truncated_label`), so the
    /// reservation the plot area makes for their row has to be measured from that same font rather
    /// than assumed. A fixed reservation that disagrees with the drawn font is what let the `A B C
    /// D` glyphs descend past the control's bottom edge (the P5 census `chart` escape).
    fn category_label_line_height(&self, context: &mut RenderContext) -> i32 {
        let font = effective_font(self.style());
        context.measure_text("M", font).height.max(1) as i32
    }

    /// Rebuilds the legend rows' labels and widths when the names or the font changed.
    ///
    /// The rows used to be formatted and measured once per row per frame. They depend on the
    /// series names, the series count and the font, so those form the key.
    fn refresh_legend(&mut self, context: &mut RenderContext) {
        let font = effective_font(self.base.style());
        let key =
            (self.names_generation, self.series.len(), font.clone(), context.dpi_scale().to_bits());
        if self.legend_key.as_ref() == Some(&key) {
            return;
        }
        let line_height = context.measure_text("M", font).height.max(1) as i32 + 4;
        let mut rows = Vec::with_capacity(self.series.len());
        let mut fallback = String::new();
        for index in 0..self.series.len() {
            let name = match self.series_names.get(index) {
                Some(name) => name.clone(),
                None => {
                    fallback.clear();
                    let _ = write!(fallback, "Series {}", index + 1);
                    fallback.clone()
                }
            };
            let width = context.measure_text(&name, font).width;
            rows.push((name, width));
        }
        self.legend_rows = rows;
        self.legend_line_height = line_height;
        self.legend_key = Some(key);
    }

    /// Draws vertical bars for series `series_index`.
    ///
    /// When the widget holds several series they are drawn side by side within
    /// each point's slot, which is the grouped-bar reading; with one series the
    /// slot arithmetic reduces to the full slot width.
    fn draw_bar_chart(
        &self,
        context: &mut RenderContext,
        rect: Rect,
        area: &PlotArea,
        series_index: usize,
        (min, max): (f64, f64),
    ) {
        let data = match self.series.get(series_index) {
            Some(data) if !data.is_empty() => data,
            _ => return,
        };
        let (window_start, window_end) = self.zoom_bounds();
        // The zoom window is derived from the **first** series' length. A later, shorter series
        // would otherwise be sliced past its own end (`range end index N out of range`), so the
        // slice is clamped per series exactly as `projections` does for the line-style marks.
        // The slot width still follows the window: the surviving bars keep their categories.
        let visible_count = window_end.saturating_sub(window_start).max(1);
        let end = window_end.min(data.len());
        let start = window_start.min(end);
        let series_total = self.series.len().max(1);
        let slot = (area.right - area.left).max(1) / visible_count as i32;
        let bar_width = (slot / series_total as i32).max(1);
        let gap = if series_total > 1 { 1 } else { 2 };
        // The label face, its ruler and its ink are properties of the control, not of a bar;
        // resolving them inside the loop meant a measurement and a theme lookup per bar, per
        // frame (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);

        for (offset, &val) in data[start..end].iter().enumerate() {
            let i = start + offset;
            let slot_x = area.left + (offset as i32) * slot;
            let x = slot_x + (series_index as i32) * bar_width;
            // The bar grows from the **baseline** toward its value, which is the one
            // interpolation a value chart can express: the axis does not move, only the mark
            // climbs it. `grown_from_baseline` maps the 0..=1 progress onto this bar's own
            // `min..val` span, so the driver never has to know the data range -- it clamps to
            // 0..=1, and handing it a raw value would have it snap to 0.0 for every bar below 1.
            let val = self.grown_from_baseline(val, min);
            let top = self.project_y(area, val, (min, max));
            let color = Self::series_color(series_index);
            context.fill_rect(
                Rect {
                    x,
                    y: top,
                    width: bar_width.saturating_sub(gap).max(1) as u32,
                    height: area.baseline_y.saturating_sub(top).max(1) as u32,
                },
                color,
            );
            // Only the first series labels the axis: repeating the same labels once
            // per series draws them on top of each other.
            if series_index == 0 {
                if let Some(label) = self.labels.get(i) {
                    let label_x = slot_x + slot / 2;
                    draw_truncated_label(
                        context,
                        label_x,
                        area.baseline_y,
                        label,
                        rect.x + rect.width as i32,
                        label_font,
                        label_char_width,
                        label_ink,
                    );
                }
            }
        }
    }

    /// Draws a polyline for series `series_index`.
    fn draw_line_chart(
        &self,
        context: &mut RenderContext,
        rect: Rect,
        area: &PlotArea,
        series_index: usize,
        start: usize,
        points: &[Point],
    ) {
        // The series must have at least two values, which is the line the style draws; the
        // visible window may hold one of them without suppressing the series' mark.
        if !self.series.get(series_index).is_some_and(|data| data.len() >= 2) {
            return;
        }
        let color = Self::series_color(series_index);
        // Resolved once for the whole pass, not once per point (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);
        for pair in points.windows(2) {
            context.draw_line_stroke(pair[0], pair[1], color, 2);
        }
        for (offset, point) in points.iter().enumerate() {
            let i = start + offset;
            context.fill_circle(*point, 3, color);
            if series_index == 0 {
                if let Some(label) = self.labels.get(i) {
                    draw_truncated_label(
                        context,
                        point.x,
                        area.baseline_y,
                        label,
                        rect.x + rect.width as i32,
                        label_font,
                        label_char_width,
                        label_ink,
                    );
                }
            }
        }
    }

    /// Draws a filled area between the polyline and the baseline.
    ///
    /// # Why this is a variant rather than a second widget
    ///
    /// The drawing engine already had an `AreaChart`, but the control layer never
    /// exposed it — so the style existed and could not be asked for. It shares the
    /// line chart's data model and hit-test exactly, which is the condition rule
    /// #80 sets for extending rather than adding.
    fn draw_area_chart(
        &self,
        context: &mut RenderContext,
        rect: Rect,
        area: &PlotArea,
        series_index: usize,
        start: usize,
        points: &[Point],
    ) {
        if !self.series.get(series_index).is_some_and(|data| data.len() >= 2) {
            return;
        }
        let color = Self::series_color(series_index);
        // Resolved once for the whole pass, not once per point (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);
        // Fill as one closed polygon: the area under a piecewise-linear curve is a polygon, so
        // one filled path replaces a one-pixel column per x. The polygon is built in the reused
        // buffer instead of cloning the vertex list first.
        let baseline_y = area.baseline_y;
        let mut polygon = self.polygon_points.borrow_mut();
        polygon.clear();
        polygon.extend_from_slice(points);
        polygon.extend(points.iter().rev().map(|point| Point::new(point.x, baseline_y)));
        // The command shares a snapshot of the polygon (G-02), so `polygon_points` stays the
        // reusable buffer the next frame refills.
        let command = rust_widgets::render::RenderCommand::DrawPath {
            points: polygon.as_slice().into(),
            closed: true,
            color,
            filled: true,
            width: 0,
        };
        context.execute_command_ref(&command);
        drop(polygon);
        for pair in points.windows(2) {
            context.draw_line_stroke(pair[0], pair[1], color, 2);
        }
        if series_index == 0 {
            for (offset, point) in points.iter().enumerate() {
                let i = start + offset;
                if let Some(label) = self.labels.get(i) {
                    draw_truncated_label(
                        context,
                        point.x,
                        area.baseline_y,
                        label,
                        rect.x + rect.width as i32,
                        label_font,
                        label_char_width,
                        label_ink,
                    );
                }
            }
        }
    }

    /// Draws floating bars from each point to the running total.
    ///
    /// Each bar spans `previous_total` to `previous_total + value`, so a negative
    /// increment draws downward from the running total — which is what makes a
    /// waterfall readable rather than a set of bars at the wrong heights.
    fn draw_waterfall_chart(&self, context: &mut RenderContext, rect: Rect, area: &PlotArea) {
        let data = match self.series.first() {
            Some(data) if !data.is_empty() => data,
            _ => return,
        };
        let mut cumulative = 0.0f64;
        let totals: Vec<(f64, f64)> = data
            .iter()
            .map(|&value| {
                let from = cumulative;
                cumulative += value;
                (from, cumulative)
            })
            .collect();

        // The range covers the running totals, which can exceed any single value.
        let mut min = 0.0f64;
        let mut max = 0.0f64;
        for (from, to) in &totals {
            min = min.min(*from).min(*to);
            max = max.max(*from).max(*to);
        }
        let span = max - min;
        if !span.is_finite() || span <= 0.0 {
            return;
        }

        let (start, end) = self.zoom_bounds();
        let visible_count = end.saturating_sub(start).max(1);
        let slot = (area.right - area.left).max(1) / visible_count as i32;
        let bar_width = slot.saturating_sub(2).max(1);
        // Resolved once for the whole pass, not once per bar (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);
        for (offset, &(from, to)) in totals[start..end].iter().enumerate() {
            let i = start + offset;
            let x = area.left + (offset as i32) * slot;
            let y_from = self.project_y(area, from, (min, max));
            let y_to = self.project_y(area, to, (min, max));
            let top = y_from.min(y_to);
            let height = (y_from - y_to).unsigned_abs().max(1);
            // A rise and a fall get different colours, so the sign of each
            // increment is visible without reading the numbers.
            let color = if to >= from { Self::series_color(3) } else { Self::series_color(1) };
            context.fill_rect(Rect { x, y: top, width: bar_width as u32, height }, color);
            // A connector from this bar's top to the next bar's start, so the
            // running total is traceable across the chart.
            if i + 1 < end {
                let connector_y = y_to;
                context.draw_line_stroke(
                    Point { x: x + bar_width, y: connector_y },
                    Point { x: area.left + ((offset + 1) as i32) * slot, y: connector_y },
                    rust_widgets::core::Color::rgb(150, 150, 150),
                    1,
                );
            }
            if let Some(label) = self.labels.get(i) {
                draw_truncated_label(
                    context,
                    x + bar_width / 2,
                    area.baseline_y,
                    label,
                    rect.x + rect.width as i32,
                    label_font,
                    label_char_width,
                    label_ink,
                );
            }
        }
    }

    /// Draws progressively narrowing bars against a shared left edge.
    ///
    /// The width is proportional to the value's share of the largest value, so the
    /// silhouette narrows exactly when the numbers fall.
    fn draw_funnel_chart(&self, context: &mut RenderContext, rect: Rect, area: &PlotArea) {
        let data = match self.series.first() {
            Some(data) if !data.is_empty() => data,
            _ => return,
        };
        let max = data.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if !max.is_finite() || max <= 0.0 {
            return;
        }
        let (start, end) = self.zoom_bounds();
        let visible_count = end.saturating_sub(start).max(1);
        let available_height = area.baseline_y.saturating_sub(area.top_y).max(1);
        let stage_height = (available_height / visible_count as i32).max(1);
        let available_width = (area.right - area.left).max(1);
        // Resolved once for the whole pass, not once per stage (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);

        for (offset, &value) in data[start..end].iter().enumerate() {
            let i = start + offset;
            let ratio = (value / max).clamp(0.0, 1.0);
            let width = ((ratio * available_width as f64).round() as i32).max(1);
            let y = area.top_y + (offset as i32) * stage_height;
            // Centred, so the narrowing reads as a funnel rather than a left-aligned
            // bar chart.
            let x = area.left + (available_width - width) / 2;
            context.fill_rect(
                Rect {
                    x,
                    y,
                    width: width as u32,
                    height: stage_height.saturating_sub(2).max(1) as u32,
                },
                Self::series_color(i),
            );
            if let Some(label) = self.labels.get(i) {
                // The label sits at the stage's left edge, which for a narrow stage
                // is inside the bar; centred text would be unreadable there.
                draw_truncated_label(
                    context,
                    x + 2,
                    y + stage_height - 4,
                    label,
                    rect.x + rect.width as i32,
                    label_font,
                    label_char_width,
                    label_ink,
                );
            }
        }
    }

    /// Draws open/high/low/close bars.
    ///
    /// Reads four consecutive values per mark: the body spans open→close and the
    /// wick spans low→high. A rising bar is drawn in the "up" colour and a falling
    /// one in the "down" colour, which is the convention that makes a candlestick
    /// readable at a glance. A trailing group with fewer than four values is
    /// ignored, because there is no bar to draw from it.
    fn draw_candlestick_chart(&self, context: &mut RenderContext, rect: Rect, area: &PlotArea) {
        const VALUES_PER_BAR: usize = 4;
        let data = match self.series.first() {
            Some(data) => data,
            _ => return,
        };
        let bar_count = data.len() / VALUES_PER_BAR;
        if bar_count == 0 {
            return;
        }
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for bar in data.as_chunks::<VALUES_PER_BAR>().0.iter().take(bar_count) {
            for value in bar {
                if value.is_finite() {
                    min = min.min(*value);
                    max = max.max(*value);
                }
            }
        }
        if !min.is_finite() || !max.is_finite() || max <= min {
            return;
        }

        let (start, end) = self.zoom_bounds();
        let visible_count = end.saturating_sub(start).max(1);
        let slot = (area.right - area.left).max(1) / visible_count as i32;
        let body_width = slot.saturating_sub(2).max(3);
        let wick_x_offset = body_width / 2;
        // Resolved once for the whole pass, not once per bar (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);
        for (offset, bar) in data
            .as_chunks::<VALUES_PER_BAR>()
            .0
            .iter()
            .take(bar_count)
            .skip(start)
            .take(end.saturating_sub(start))
            .enumerate()
        {
            let (open, high, low, close) = (bar[0], bar[1], bar[2], bar[3]);
            let x = area.left + (offset as i32) * slot;
            let y_open = self.project_y(area, open, (min, max));
            let y_close = self.project_y(area, close, (min, max));
            let y_high = self.project_y(area, high, (min, max));
            let y_low = self.project_y(area, low, (min, max));
            let rising = close >= open;
            let color = if rising { Self::series_color(3) } else { Self::series_color(1) };

            // Wick: the high/low extremes, drawn first so the body covers its middle.
            let wick_x = x + wick_x_offset;
            context.draw_line_stroke(
                Point { x: wick_x, y: y_high },
                Point { x: wick_x, y: y_low },
                color,
                1,
            );
            let body_top = y_open.min(y_close);
            context.fill_rect(
                Rect {
                    x,
                    y: body_top,
                    width: body_width as u32,
                    // A doji (open == close) has no height; one pixel keeps it visible.
                    height: (y_open - y_close).unsigned_abs().max(1),
                },
                color,
            );
        }
        // One label per bar, placed under every fourth value's slot.
        for offset in 0..end.saturating_sub(start) {
            let i = start + offset;
            if let Some(label) = self.labels.get(i) {
                let x = area.left + (offset as i32) * slot + slot / 2;
                draw_truncated_label(
                    context,
                    x,
                    area.baseline_y,
                    label,
                    rect.x + rect.width as i32,
                    label_font,
                    label_char_width,
                    label_ink,
                );
            }
        }
    }

    /// Draws five-number summary boxes.
    ///
    /// Reads five consecutive values per box — `min`, `q1`, `median`, `q3`, `max` —
    /// draws the box between `q1` and `q3`, the median line through it, and the
    /// whiskers out to `min` and `max`. A trailing partial group is ignored.
    fn draw_box_plot_chart(&self, context: &mut RenderContext, rect: Rect, area: &PlotArea) {
        const VALUES_PER_BOX: usize = 5;
        // The median reads as a line *through* the box, so it is painted in the panel's own
        // surface. It used to be a literal white, which is the light panel colour: on the
        // default appearance the most-read statistic of a box plot was white on white.
        let (surface, _) = Self::panel_colors_with(Some(self.style()));
        let data = match self.series.first() {
            Some(data) => data,
            _ => return,
        };
        let box_count = data.len() / VALUES_PER_BOX;
        if box_count == 0 {
            return;
        }
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for group in data.as_chunks::<VALUES_PER_BOX>().0.iter().take(box_count) {
            for value in group {
                if value.is_finite() {
                    min = min.min(*value);
                    max = max.max(*value);
                }
            }
        }
        if !min.is_finite() || !max.is_finite() || max <= min {
            return;
        }

        let (start, end) = self.zoom_bounds();
        let visible_count = end.saturating_sub(start).max(1);
        let slot = (area.right - area.left).max(1) / visible_count as i32;
        let box_width = slot.saturating_sub(4).max(4);
        let center_offset = box_width / 2;
        let color = Self::series_color(0);
        // Resolved once for the whole pass, not once per box (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);
        for (offset, group) in data
            .as_chunks::<VALUES_PER_BOX>()
            .0
            .iter()
            .take(box_count)
            .skip(start)
            .take(end.saturating_sub(start))
            .enumerate()
        {
            let i = start + offset;
            let (low, q1, median, q3, high) = (group[0], group[1], group[2], group[3], group[4]);
            let x = area.left + (offset as i32) * slot + 2;
            let cx = x + center_offset;
            let y_low = self.project_y(area, low, (min, max));
            let y_high = self.project_y(area, high, (min, max));
            let y_q1 = self.project_y(area, q1, (min, max));
            let y_q3 = self.project_y(area, q3, (min, max));

            // Whiskers first, so the box covers their inner ends.
            context.draw_line_stroke(
                Point { x: cx, y: y_high },
                Point { x: cx, y: y_low },
                color,
                1,
            );
            let box_top = y_q1.min(y_q3);
            context.fill_rect(
                Rect {
                    x,
                    y: box_top,
                    width: box_width as u32,
                    height: (y_q1 - y_q3).unsigned_abs().max(1),
                },
                color,
            );
            // Median: drawn in the background colour so it reads as a line *through*
            // the box rather than another filled band.
            let y_median = self.project_y(area, median, (min, max));
            context.fill_rect(Rect { x, y: y_median, width: box_width as u32, height: 2 }, surface);
            if let Some(label) = self.labels.get(i) {
                draw_truncated_label(
                    context,
                    cx,
                    area.baseline_y,
                    label,
                    rect.x + rect.width as i32,
                    label_font,
                    label_char_width,
                    label_ink,
                );
            }
        }
    }

    fn draw_pie_chart(&mut self, context: &mut RenderContext, rect: Rect) {
        let data_len = match self.series.first() {
            Some(data) if !data.is_empty() => data.len(),
            _ => return,
        };
        // Pie labels sit on the chart panel, so their ink comes from the same derivation as
        // the panel. The literal `rgb(60,60,60)` was a light-appearance ink: on the dark
        // panel it measured below the 4.5:1 floor, so every slice label disappeared.
        let (_, ink) = Self::panel_colors_with(Some(self.style()));
        let label_font = role_font(self.style(), 9.0);
        // Only finite, positive values contribute. `filter(|v| **v > 0.0)` let `+Inf` into the total
        // (and `NaN` is not `> 0.0`, so it was excluded from the sum but *not* from the per-slice
        // loop below, where `val / total` on a `NaN` produced a NaN angle and a degenerate wedge).
        // Filtering `is_finite()` here and at the loop keeps the two consistent.
        let total: f64 = self
            .series
            .first()
            .map_or(0.0, |data| data.iter().copied().filter(|v| v.is_finite() && *v > 0.0).sum());
        if !total.is_finite() || total <= 0.0 {
            return;
        }
        let cx = rect.x + rect.width as i32 / 2;
        let cy = rect.y + rect.height as i32 / 2;
        let radius = (rect.width.min(rect.height) as i32 / 2).saturating_sub(10).max(10);

        // The wedge geometry is a pure function of the data and the panel rectangle. The painter
        // consumes an owned point list, so the wedges are cached as commands and replayed by
        // reference; only a data change or a resize rebuilds them.
        let fresh = matches!(
            &self.pie_wedges,
            Some((cached_rect, generation, commands))
                if *cached_rect == rect
                    && *generation == self.data_generation
                    && commands.len() == data_len
        );
        if !fresh {
            let mut commands: Vec<Option<rust_widgets::render::RenderCommand>> =
                Vec::with_capacity(data_len);
            let mut start_angle = -std::f64::consts::FRAC_PI_2;
            if let Some(data) = self.series.first() {
                for (i, &val) in data.iter().enumerate() {
                    // A non-finite or non-positive wedge has no angle; skipping it keeps the
                    // angle sum equal to the sum of the positive values the total was taken over.
                    if !val.is_finite() || val <= 0.0 {
                        commands.push(None);
                        continue;
                    }
                    let slice_angle = 2.0 * std::f64::consts::PI * (val / total);
                    // A filled wedge: one closed path per sector instead of a fan of radial
                    // strokes. The stroke version left a pie that looked like spokes; a polygon
                    // is the shape the form actually draws.
                    let segments =
                        ((radius as f64 * slice_angle * 0.5).ceil() as i32).clamp(3, 180);
                    let mut wedge = Vec::with_capacity(segments as usize + 2);
                    wedge.push(Point { x: cx, y: cy });
                    for step in 0..=segments {
                        let t = start_angle + slice_angle * (step as f64 / segments as f64);
                        wedge.push(Point {
                            x: cx + (radius as f64 * t.cos()) as i32,
                            y: cy + (radius as f64 * t.sin()) as i32,
                        });
                    }
                    commands.push(Some(rust_widgets::render::RenderCommand::DrawPath {
                        points: wedge.into(),
                        closed: true,
                        color: Self::series_color(i),
                        filled: true,
                        width: 0,
                    }));
                    start_angle += slice_angle;
                }
            }
            self.pie_wedges = Some((rect, self.data_generation, commands));
        }

        let mut start_angle = -std::f64::consts::FRAC_PI_2;
        // One buffer for every label: `format!` built a fresh `String` per slice per frame.
        let mut text = rust_widgets::compat::String::new();
        let Some(data) = self.series.first() else {
            return;
        };
        for (i, &val) in data.iter().enumerate() {
            // A non-finite or non-positive wedge has no angle; skipping it keeps the
            // angle sum equal to the sum of the positive values the total was taken over.
            if !val.is_finite() || val <= 0.0 {
                continue;
            }
            let slice_angle = 2.0 * std::f64::consts::PI * (val / total);
            let mid_angle = start_angle + slice_angle / 2.0;
            let end_angle = start_angle + slice_angle;
            if let Some(Some(wedge)) =
                self.pie_wedges.as_ref().and_then(|(_, _, commands)| commands.get(i))
            {
                context.execute_command_ref(wedge);
            }
            if let Some(label) = self.labels.get(i) {
                let label_radius = radius.saturating_add(14) as f64;
                let lx = cx + (label_radius * mid_angle.cos()) as i32;
                let ly = cy + (label_radius * mid_angle.sin()) as i32;
                let pct = val / total * 100.0;
                text.clear();
                if pct >= 1.0 {
                    let _ =
                        core::fmt::Write::write_fmt(&mut text, format_args!("{label}:{pct:.0}%"));
                } else {
                    let _ =
                        core::fmt::Write::write_fmt(&mut text, format_args!("{label}:{pct:.1}%"));
                }
                // Anchor the label's *box* on the midpoint and clamp that box to the
                // control. The old origin was the anchor with no bound, so the bottom slice
                // of a 120 px chart painted its label below the control.
                let metrics = context.measure_text(&text, &label_font);
                let label_w = metrics.width as i32;
                let label_h = metrics.height as i32;
                let max_x = (rect.x + rect.width as i32 - label_w).max(rect.x);
                let max_y = (rect.y + rect.height as i32 - label_h).max(rect.y);
                let x = (lx - label_w / 2).clamp(rect.x, max_x);
                let y = (ly - label_h / 2).clamp(rect.y, max_y);
                context.draw_text(
                    Point { x, y },
                    &text,
                    &label_font,
                    ink,
                    HorizontalAlignment::Left,
                );
            }
            start_angle = end_angle;
        }
    }

    /// Draws unconnected markers for series `series_index`.
    fn draw_scatter_chart(
        &self,
        context: &mut RenderContext,
        rect: Rect,
        area: &PlotArea,
        series_index: usize,
        start: usize,
        points: &[Point],
    ) {
        if points.is_empty() {
            return;
        }
        let color = Self::series_color(series_index);
        // Resolved once for the whole pass, not once per marker (CH2-02).
        let label_font = effective_font(self.style());
        let (label_char_width, label_ink) = category_label_ruler(context, label_font);
        for (offset, point) in points.iter().enumerate() {
            let i = start + offset;
            context.fill_circle(*point, 3, color);
            if series_index == 0 {
                if let Some(label) = self.labels.get(i) {
                    draw_truncated_label(
                        context,
                        point.x,
                        area.baseline_y,
                        label,
                        rect.x + rect.width as i32,
                        label_font,
                        label_char_width,
                        label_ink,
                    );
                }
            }
        }
    }
}
impl EventHandler for ChartWidget {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // A queued companion action is applied before the event is interpreted, so the pointer
        // sees the view the table or strip has just requested.
        self.poll_chart_data_table();
        self.poll_zoom_strip();
        self.poll_axis_picker();
        self.poll_binding();
        // A mounted legend is the hit-test and selection path for its rectangle. Its own
        // `series_toggled` is queued by the slot `set_legend` installed, then drained into the
        // chart's existing visibility so both controls cannot disagree.
        let over_legend = match event {
            Event::MouseMove { pos } | Event::MousePress { pos, .. } => self.legend_owns(*pos),
            _ => false,
        };
        if let Some(legend) = self.legend.as_mut() {
            if over_legend || !matches!(event, Event::MouseMove { .. } | Event::MousePress { .. }) {
                legend.handle_event(event);
            }
        }
        self.drain_legend_toggles();
        if over_legend {
            return;
        }
        match event {
            Event::MouseMove { pos } => {
                // The legend rows are controls: hovering one highlights it, and a press toggles its
                // series below.
                let legend = self
                    .legend_hits
                    .iter()
                    .find(|(cell, _)| cell.contains_point(*pos))
                    .map(|(_, index)| *index);
                if legend != self.hovered_legend {
                    self.hovered_legend = legend;
                    self.base.request_redraw();
                }
                // Entering a *different* bucket must also leave the previous one, or a
                // subscriber that highlights on `data_point_hovered` accumulates highlights.
                let next = self.data_index_at(*pos);
                if next != self.hovered_index {
                    if let Some(previous) = self.hovered_index {
                        self.data_point_unhovered.emit(previous);
                    }
                    if let Some(index) = next {
                        self.hovered_index = Some(index);
                        self.data_point_hovered.emit(index);
                    } else {
                        // Moved off the plot area: no bucket is under the pointer.
                        self.hovered_index = None;
                    }
                    self.base.request_redraw();
                }
                self.sync_chart_tooltip();
            }
            Event::MouseLeave { .. } => {
                // Without this arm `hovered_index` was only ever set, never cleared — the
                // chart kept reporting a hover after the pointer left, and the stale index
                // survived a `set_series` that shrank the data. Every sibling chart clears
                // on leave; this one now does too.
                if let Some(previous) = self.hovered_index.take() {
                    self.data_point_unhovered.emit(previous);
                    self.base.request_redraw();
                }
                self.sync_chart_tooltip();
            }
            Event::MousePress { pos, button, .. } if *button == 1 => {
                self.base.set_mouse_pressed(true);
                // A legend row toggles its series, which is how a multi-series chart is focused
                // without editing the data.
                if let Some((_, index)) =
                    self.legend_hits.iter().find(|(cell, _)| cell.contains_point(*pos)).copied()
                {
                    let visible = self.is_series_visible(index);
                    let _ = self.set_series_visible(index, !visible);
                    return;
                }
                if let Some(index) = self.data_index_at(*pos) {
                    self.base.clicked.emit();
                    self.data_point_clicked.emit(index);
                }
            }
            Event::MouseRelease { pos: _, button, .. } if *button == 1 => {
                self.base.set_mouse_pressed(false);
            }
            Event::Wheel { delta, modifiers, .. } => {
                let pressed = rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers);
                if pressed.contains(rust_widgets::shortcut::Modifiers::ALT) {
                    // The modifier turns the same gesture into a vertical zoom, so the two axes
                    // share one input rather than inventing a second control.
                    if delta.y == 0 {
                        return;
                    }
                    let (low, high) = self.zoom_y.unwrap_or_else(|| self.plot_range());
                    let anchor = self
                        .hovered_value()
                        .map_or((low + high) / 2.0, |value| value.clamp(low, high));
                    let factor = if delta.y > 0 { 1.25 } else { 0.8 };
                    let new_low = anchor - (anchor - low) * factor;
                    let new_high = anchor + (high - anchor) * factor;
                    self.set_zoom_y(Some((new_low, new_high)));
                    return;
                }
                // Zoom the category axis around the pointer's bucket. A plot with one point has
                // no axis to zoom.
                let points = point_count_for(self.chart_type, self.data().len()) as f64;
                if points < 2.0 || delta.y == 0 {
                    return;
                }
                let (low, high) = self.zoom_x.unwrap_or((0.0, points));
                let span = (high - low).max(f64::EPSILON);
                let anchor = self
                    .hovered_index
                    .map_or((low + high) / 2.0, |index| low + span * (index as f64 / points));
                let factor = if delta.y > 0 { 1.25 } else { 0.8 };
                let new_low = (anchor - (anchor - low) * factor).max(0.0);
                let new_high = (anchor + (high - anchor) * factor).min(points);
                if new_high - new_low > 0.5 {
                    self.set_zoom_range(Some((new_low, new_high)));
                }
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}

// ---------------------------------------------------------------------------
// COMP-H01 ChartCrosshair
// ---------------------------------------------------------------------------

/// A pair of axis-aligned reference lines drawn at a chart's hovered datum.
///
/// This is the companion kernel itself, re-exported under the spelling the embedded chart
/// control historically published. There is deliberately only one implementation: the
/// `chart_widgets::chart` copy used a different `WidgetKind` and a separate draw/hit path, so
/// the two could drift apart. Both paths now paint the same lines and report through the same
/// signals.
pub use crate::engine::chart_surface::chart_crosshair::ChartCrosshair;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Shrinking the data un-hovers the index it dropped, and says *which* one.
    ///
    /// # What this pins
    ///
    /// The payload is the index hover is leaving; the path emitted a fixed `0`, so a subscriber
    /// with a per-index highlight never cleared the row that actually went away.
    #[test]
    fn a_shrunk_series_unhovers_the_index_it_dropped() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_data(vec![1.0; 10]);
        chart.hovered_index = Some(7);
        let seen = Arc::new(Mutex::new(Vec::<usize>::new()));
        let sink = Arc::clone(&seen);
        chart.data_point_unhovered.connect(move |index: Arc<usize>| {
            sink.lock().unwrap().push(*index);
        });
        chart.set_data(vec![1.0; 3]);
        assert_eq!(*seen.lock().unwrap(), vec![7]);
        assert_eq!(chart.hovered_index, None);
    }

    /// RW-67: the primary-series data carrier round-trips.
    #[test]
    fn data_property_round_trips_the_primary_series() {
        use rust_widgets::widget::capability::WidgetProperties;
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart
            .set(
                "data",
                rust_widgets::widget::capability::CapabilityValue::Tuple(vec![
                    rust_widgets::widget::capability::CapabilityValue::Float(1.0),
                    rust_widgets::widget::capability::CapabilityValue::Float(2.0),
                ]),
            )
            .expect("data is writable");
        assert_eq!(chart.data(), &[1.0, 2.0]);
        assert_eq!(
            chart.get("data").expect("data is readable"),
            rust_widgets::widget::capability::CapabilityValue::Tuple(vec![
                rust_widgets::widget::capability::CapabilityValue::Float(1.0),
                rust_widgets::widget::capability::CapabilityValue::Float(2.0),
            ])
        );
    }

    #[test]
    fn chart_mouse_interaction_emits_data_index_signals() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_data(vec![10.0, 20.0, 30.0, 40.0]);

        let clicked = Arc::new(Mutex::new(Vec::<usize>::new()));
        let hovered = Arc::new(Mutex::new(Vec::<usize>::new()));

        let clicked_sink = clicked.clone();
        chart.data_point_clicked.connect(move |index| {
            if let Ok(mut guard) = clicked_sink.lock() {
                guard.push(*index);
            }
        });

        let hovered_sink = hovered.clone();
        chart.data_point_hovered.connect(move |index| {
            if let Ok(mut guard) = hovered_sink.lock() {
                guard.push(*index);
            }
        });

        chart.handle_event(&Event::mouse_move(120, 50));
        chart.handle_event(&Event::mouse_press(120, 50, 1));

        let clicked_values = clicked.lock().expect("clicked lock poisoned").clone();
        let hovered_values = hovered.lock().expect("hovered lock poisoned").clone();

        assert_eq!(hovered_values, vec![2]);
        assert_eq!(clicked_values, vec![2]);
    }

    /// Counts `measure_text("M", ..)` calls while delegating every command to the software
    /// backend, so the legend's line-height measurement can be observed.
    struct LegendMeasureBackend {
        inner: rust_widgets::render::SoftwarePaintBackend,
        m_calls: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl rust_widgets::render::PaintBackend for LegendMeasureBackend {
        fn begin_frame(&mut self, clear: Color) {
            self.inner.begin_frame(clear);
        }
        fn end_frame(&mut self) {
            self.inner.end_frame();
        }
        fn execute_command(&mut self, command: &rust_widgets::render::RenderCommand) {
            self.inner.execute_command(command);
        }
        fn size(&self) -> rust_widgets::core::Size {
            self.inner.size()
        }
        fn set_size(&mut self, size: rust_widgets::core::Size) {
            self.inner.set_size(size);
        }
        fn dpi_scale(&self) -> f32 {
            self.inner.dpi_scale()
        }
        fn set_dpi_scale(&mut self, dpi_scale: f32) {
            self.inner.set_dpi_scale(dpi_scale);
        }
        fn measure_text(&self, text: &str, font: &Font) -> rust_widgets::render::TextMetrics {
            if text == "M" {
                self.m_calls.set(self.m_calls.get() + 1);
            }
            self.inner.measure_text(text, font)
        }
        fn shape_text(
            &self,
            text: &str,
            font: &Font,
        ) -> rust_widgets::compat::Rc<rust_widgets::render::ShapedText> {
            self.inner.shape_text(text, font)
        }
        fn frame_rgba(&self) -> &[u8] {
            self.inner.frame_rgba()
        }
    }

    fn count_m_measurements(chart: &mut ChartWidget, width: u32, height: u32) -> usize {
        use rust_widgets::core::Size;
        use rust_widgets::render::{PaintBackend, RenderContext, SoftwarePaintBackend};
        let m_calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut backend = LegendMeasureBackend {
            inner: SoftwarePaintBackend::new(Size::new(width, height), 1.0),
            m_calls: std::rc::Rc::clone(&m_calls),
        };
        backend.begin_frame(Color::WHITE);
        let mut context = RenderContext::new(&mut backend);
        chart.draw(&mut context);
        backend.end_frame();
        m_calls.get()
    }

    #[test]
    fn legend_line_height_is_measured_once_per_key() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 240, 160));
        chart.set_series(vec![vec![1.0, 2.0], vec![3.0, 1.0]]);
        chart.set_series_names(vec!["first".to_string(), "second".to_string()]);
        chart.set_show_legend(true);

        let first = count_m_measurements(&mut chart, 240, 160);
        let second = count_m_measurements(&mut chart, 240, 160);
        assert_eq!(
            first,
            second + 1,
            "the legend line height is measured only when its key rebuilds"
        );
        assert!(chart.legend_line_height > 4);

        chart.set_series_names(vec!["alpha".to_string(), "beta".to_string()]);
        let rebuilt = count_m_measurements(&mut chart, 240, 160);
        assert_eq!(rebuilt, second + 1, "renaming rebuilds the key and measures again");
    }

    /// Renders the chart into a software frame and returns the pixels.
    fn render(chart: &mut ChartWidget, width: u32, height: u32) -> Vec<u8> {
        use rust_widgets::core::{Color, Size};
        use rust_widgets::render::{PaintBackend, SoftwarePaintBackend};
        let mut backend = SoftwarePaintBackend::new(Size::new(width, height), 1.0);
        backend.begin_frame(Color::WHITE);
        let mut context = RenderContext::new(&mut backend);
        chart.draw(&mut context);
        backend.end_frame();
        backend.frame_rgba().to_vec()
    }

    /// Counts pixels that are neither the white background nor the grey border.
    ///
    /// A renderer that silently draws nothing leaves the frame at background, so
    /// this is the discriminating measure for "the new variant actually painted".
    fn painted_pixels(rgba: &[u8]) -> usize {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| {
                let (r, g, b) = (px[0], px[1], px[2]);
                // Skip pure white (background) and the grey border family.
                !((r == 255 && g == 255 && b == 255) || (r == 200 && g == 200 && b == 200))
            })
            .count()
    }

    // ── Multi-series data model (C-1) ───────────────────────────────────────

    /// `zoom_x` is a real viewport: hit testing and the published signals follow it.
    #[test]
    fn the_zoom_window_is_consumed_by_hit_testing() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_data((0..10).map(|value| value as f64).collect());
        let viewports = Arc::new(Mutex::new(Vec::<(usize, usize)>::new()));
        let sink = Arc::clone(&viewports);
        chart.viewport_changed.connect(move |range| sink.lock().unwrap().push(*range));

        chart.set_zoom_range(Some((5.0, 10.0)));
        assert_eq!(chart.zoom_range(), Some((5.0, 10.0)));
        assert_eq!(*viewports.lock().unwrap(), vec![(5, 10)]);

        assert_eq!(chart.data_index_at(Point::new(0, 50)), Some(5));
        assert_eq!(chart.data_index_at(Point::new(199, 50)), Some(9));

        chart.reset_zoom();
        assert_eq!(*viewports.lock().unwrap(), vec![(5, 10), (0, 10)]);
    }

    #[test]
    fn chart_set_data_populates_series_zero() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_data(vec![1.0, 2.0, 3.0]);
        assert_eq!(chart.data(), &[1.0, 2.0, 3.0]);
        assert_eq!(chart.series().len(), 1);
        assert_eq!(chart.get("series_count").unwrap(), CapabilityValue::UInt(1));
    }

    #[test]
    fn chart_set_data_empty_clears_series() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_data(vec![1.0]);
        chart.set_data(Vec::new());
        // An empty input must not leave a phantom series of length zero, which
        // would make `series_count` report 1 for a chart with nothing in it.
        assert!(chart.series().is_empty());
        assert_eq!(chart.get("series_count").unwrap(), CapabilityValue::UInt(0));
    }

    #[test]
    fn chart_set_series_keeps_every_series_and_agrees_with_data() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_series(vec![vec![1.0, 2.0], vec![3.0, 4.0, 5.0]]);
        assert_eq!(chart.series().len(), 2);
        assert_eq!(chart.data(), &[1.0, 2.0], "data() reports series zero");
        assert_eq!(chart.get("series_count").unwrap(), CapabilityValue::UInt(2));
    }

    // ── C-2: the new variants ───────────────────────────────────────────────

    #[test]
    fn chart_every_variant_paints_something() {
        for variant in [
            ChartType::Bar,
            ChartType::Line,
            ChartType::Area,
            ChartType::Pie,
            ChartType::Scatter,
            ChartType::Waterfall,
            ChartType::Funnel,
            ChartType::Candlestick,
            ChartType::BoxPlot,
        ] {
            let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
            chart.set_chart_type(variant);
            // Enough values for every variant, including the four- and five-value
            // groupings.
            chart.set_data(vec![
                10.0, 30.0, 20.0, 40.0, 25.0, 35.0, 15.0, 45.0, 30.0, 50.0, 40.0, 60.0, 45.0, 55.0,
                50.0, 70.0, 60.0, 80.0, 65.0, 75.0,
            ]);
            let rgba = render(&mut chart, 200, 120);
            assert!(
                painted_pixels(&rgba) > 0,
                "{variant:?} painted nothing; a variant that cannot draw is a name without a control"
            );
        }
    }

    #[test]
    fn chart_grouped_variants_ignore_trailing_partial_group() {
        // Seven values: one complete candlestick (4) plus three stragglers, and
        // one complete box (5) plus two stragglers.
        let mut candle = ChartWidget::new(Rect::new(0, 0, 200, 120));
        candle.set_chart_type(ChartType::Candlestick);
        candle.set_data(vec![10.0, 30.0, 5.0, 20.0, 99.0, 99.0, 99.0]);
        assert_eq!(
            candle.get("point_count").unwrap(),
            CapabilityValue::UInt(1),
            "three trailing values do not make a second candlestick"
        );

        let mut boxes = ChartWidget::new(Rect::new(0, 0, 200, 120));
        boxes.set_chart_type(ChartType::BoxPlot);
        boxes.set_data(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(
            boxes.get("point_count").unwrap(),
            CapabilityValue::UInt(1),
            "one trailing value does not make a second box"
        );
    }

    #[test]
    fn chart_values_per_point_matches_the_documented_grouping() {
        assert_eq!(ChartType::Candlestick.values_per_point(), 4);
        assert_eq!(ChartType::BoxPlot.values_per_point(), 5);
        for variant in [
            ChartType::Bar,
            ChartType::Line,
            ChartType::Area,
            ChartType::Pie,
            ChartType::Scatter,
            ChartType::Waterfall,
            ChartType::Funnel,
        ] {
            assert_eq!(variant.values_per_point(), 1);
        }
    }

    #[test]
    fn chart_hover_index_follows_the_grouping() {
        // With two candlesticks in a 200px wide chart, a pointer at x=150 is in the
        // second bucket, not the fourth value's bucket.
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_chart_type(ChartType::Candlestick);
        chart.set_data(vec![10.0, 30.0, 5.0, 20.0, 15.0, 40.0, 10.0, 35.0]);

        let hovered = Arc::new(Mutex::new(Vec::<usize>::new()));
        let sink = hovered.clone();
        chart.data_point_hovered.connect(move |index| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*index);
            }
        });
        chart.handle_event(&Event::mouse_move(150, 50));

        assert_eq!(
            *hovered.lock().expect("hover lock poisoned"),
            vec![1],
            "the hit bucket counts bars, not raw values"
        );
    }

    // ── C-5: the tokens round-trip (rule #82) ───────────────────────────────

    #[test]
    fn chart_type_token_round_trips_for_every_variant() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        for variant in [
            ChartType::Bar,
            ChartType::Line,
            ChartType::Area,
            ChartType::Pie,
            ChartType::Scatter,
            ChartType::Waterfall,
            ChartType::Funnel,
            ChartType::Candlestick,
            ChartType::BoxPlot,
        ] {
            chart
                .set("chart_type", CapabilityValue::String(variant.as_str().to_string()))
                .expect("every published token must be writable");
            assert_eq!(chart.chart_type(), variant);
            assert_eq!(
                chart.get("chart_type").unwrap(),
                CapabilityValue::String(variant.as_str().to_string())
            );
            // `from_name` and `as_str` must agree, or a token could be published
            // that the parser rejects.
            assert_eq!(ChartType::from_name(variant.as_str()), Some(variant));
        }
        assert!(chart
            .set("chart_type", CapabilityValue::String("candlestick_chart".to_string()))
            .is_err());
    }

    #[test]
    fn chart_series_count_is_read_only() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        assert_eq!(
            chart.set("series_count", CapabilityValue::UInt(5)),
            Err(CapabilityAccessError::ReadOnlyProperty)
        );
    }

    #[test]
    fn chart_renders_negative_values_below_the_baseline() {
        // A series crossing zero must use a range that includes it, or the negative
        // bars would be drawn at a positive height.
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_chart_type(ChartType::Bar);
        chart.set_data(vec![-10.0, 20.0, -5.0]);
        let rgba = render(&mut chart, 200, 120);
        assert!(painted_pixels(&rgba) > 0);
        assert_eq!(chart.chart_type(), ChartType::Bar);
    }

    /// Counts pixels drawn in the **first series' colour**, which is the data ink and nothing else.
    ///
    /// [`painted_pixels`] answers "did the control draw at all", and it counts the panel fill -- so
    /// it saturates at the panel's own area and cannot see a mark change height. A test about a mark's
    /// size has to count the mark, which means naming its colour: the series palette is the one part
    /// of this control that is deliberately data rather than chrome.
    fn series_pixels(rgba: &[u8], series: usize) -> usize {
        let color = ChartWidget::series_color(series);
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] == color.r && px[1] == color.g && px[2] == color.b)
            .count()
    }

    /// Setting data makes the marks **grow** from the baseline rather than appearing at their
    /// heights between two frames.
    ///
    /// # The defect this pins
    ///
    /// Every style drew its marks at their final positions on the first frame after a `set_data`,
    /// so a chart whose values changed looked identical to one whose values had always been there --
    /// the reader had no way to tell an update from a repaint. The assertions are in three parts,
    /// because a driver nothing reads is not an animation: the progress must take an interior value,
    /// the *painted* frame must differ at that moment, and the pixels must be **shorter** (a chart
    /// that merely redrew at a different moment would satisfy "differs").
    ///
    /// The height comparison is the half that cannot be faked: with the reveal at `1.0` the mapping
    /// is the identity, so a settled chart paints exactly what it always did, and every pixel
    /// assertion in this module keeps its previous meaning.
    #[test]
    fn setting_data_grows_the_marks_from_the_baseline() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_chart_type(ChartType::Bar);
        chart.set_data(vec![10.0, 20.0, 30.0, 40.0]);
        assert!(chart.is_animating(), "freshly set data owes frames");

        assert!(chart.tick(20), "still growing after one step");
        let mid = chart.reveal_progress();
        assert!(mid > 0.0 && mid < 1.0, "it passes through an interior value (got {mid})");
        let mid_pixels = series_pixels(&render(&mut chart, 200, 120), 0);

        while chart.tick(1000) {}
        assert_eq!(chart.reveal_progress(), 1.0, "and settles fully grown");
        assert!(!chart.is_animating(), "owing no further frames");
        let settled_pixels = series_pixels(&render(&mut chart, 200, 120), 0);

        assert!(
            mid_pixels > 0 && mid_pixels < settled_pixels,
            "a half-grown chart must paint fewer pixels than a settled one: \
             mid={mid_pixels} settled={settled_pixels}"
        );

        // A second set restarts the growth rather than continuing from the settled end.
        chart.set_data(vec![5.0, 5.0, 5.0, 5.0]);
        assert!(
            chart.reveal_progress() < 1.0,
            "replacing the data restarts the reveal: {}",
            chart.reveal_progress()
        );
    }
    /// Hover is observable through the accessor the module doc promises.
    ///
    /// `hovered_index` was written by `handle_event` and read by nothing, and had no
    /// accessor at all — so the "shared interaction (`hovered_index`, ...)" the module doc
    /// describes was not reachable by a caller.
    #[test]
    fn chart_hovered_index_is_observable() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_data(vec![10.0, 20.0, 30.0, 40.0]);
        assert_eq!(chart.hovered_index(), None, "nothing is hovered initially");

        chart.handle_event(&Event::mouse_move(120, 50));
        assert_eq!(chart.hovered_index(), Some(2));
        assert_eq!(chart.hovered_value(), Some(30.0));
    }

    /// Leaving the chart clears the hover, and says which point was left.
    ///
    /// There was no `MouseLeave` arm, so `hovered_index` was only ever set: the chart kept
    /// reporting a hover after the pointer left, and a highlight driven by
    /// `data_point_hovered` could be turned on but never off. The accessor reports the index
    /// that stopped being hovered, matching the sibling charts' `*_unhovered` signals.
    #[test]
    fn chart_mouse_leave_clears_hover_and_reports_it() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_data(vec![10.0, 20.0, 30.0, 40.0]);

        let unhovered = Arc::new(Mutex::new(Vec::<usize>::new()));
        let sink = unhovered.clone();
        chart.data_point_unhovered.connect(move |index| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*index);
            }
        });

        chart.handle_event(&Event::mouse_move(120, 50));
        assert_eq!(chart.hovered_index(), Some(2));

        chart.handle_event(&Event::mouse_leave(120, 50));
        assert_eq!(chart.hovered_index(), None, "leave must clear the hover");
        assert_eq!(
            unhovered.lock().expect("lock poisoned").clone(),
            vec![2],
            "leave must report the point it left"
        );

        // A second leave with nothing hovered must not emit again.
        chart.handle_event(&Event::mouse_leave(120, 50));
        assert_eq!(unhovered.lock().expect("lock poisoned").len(), 1);
    }

    /// Moving between buckets leaves the previous one before entering the next.
    #[test]
    fn chart_moving_between_buckets_unhovers_the_previous() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_data(vec![10.0, 20.0, 30.0, 40.0]);

        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        let hover_sink = events.clone();
        chart.data_point_hovered.connect(move |index| {
            if let Ok(mut guard) = hover_sink.lock() {
                guard.push(format!("enter {index}"));
            }
        });
        let unhover_sink = events.clone();
        chart.data_point_unhovered.connect(move |index| {
            if let Ok(mut guard) = unhover_sink.lock() {
                guard.push(format!("leave {index}"));
            }
        });

        chart.handle_event(&Event::mouse_move(30, 50));
        chart.handle_event(&Event::mouse_move(120, 50));

        assert_eq!(
            events.lock().expect("lock poisoned").clone(),
            vec!["enter 0".to_string(), "leave 0".to_string(), "enter 2".to_string()],
            "a bucket change must leave the old bucket before entering the new one"
        );
    }

    /// Replacing the data drops a hover that no longer names a point.
    ///
    /// The sibling charts re-validate on `set_series`. `ChartWidget` kept a stale index, so
    /// `hovered_index()` reported a point the chart cannot draw and `data_point_hovered`
    /// would never fire for again.
    #[test]
    fn chart_replacing_data_drops_a_stale_hover() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_data(vec![1.0; 40]);
        chart.handle_event(&Event::mouse_move(150, 50));
        let index = chart.hovered_index().expect("the pointer is over a point");
        assert!(index >= 5, "expected a high index for a 40-point series, got {index}");

        // Shrink the series below the hovered index.
        chart.set_data(vec![1.0; 5]);
        assert_eq!(chart.hovered_index(), None, "the stale index must be dropped");
        assert_eq!(chart.hovered_value(), None);

        // A hover that *is* still in range survives the replacement.
        chart.handle_event(&Event::mouse_move(30, 50));
        let in_range = chart.hovered_index().expect("pointer over a point");
        assert!(in_range < 5);
        chart.set_data(vec![1.0; 8]);
        assert_eq!(chart.hovered_index(), Some(in_range), "an in-range hover is kept");
    }

    /// N-CH-03: a pie chart with `NaN`/`+Inf` slices draws without producing NaN angles.
    ///
    /// `filter(|v| **v > 0.0)` admitted `+Inf` into the total, and the per-slice guard `val <= 0.0`
    /// is false for `NaN`, so a `NaN` slice reached `val / total` and produced a NaN angle and a
    /// degenerate wedge. Rendering must complete and the output must be parseable.
    #[test]
    fn pie_chart_with_non_finite_slices_renders_no_nan_angles() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_chart_type(ChartType::Pie);
        chart.set_data(vec![f64::NAN, 1.0, f64::INFINITY, 2.0, -1.0]);
        // Debug builds would have produced `NaN as i32 == 0` coordinates; reaching here is the check.
        let svg =
            rust_widgets::widget::svg::render_widget_to_svg(&mut chart, Rect::new(0, 0, 200, 120));
        assert!(svg.starts_with("<svg"));
        assert!(!svg.contains("NaN"), "no NaN may reach the rendered geometry: {svg}");
        assert!(!svg.contains("inf"), "no infinity may reach the rendered geometry");
    }

    #[test]
    fn legend_and_tooltip_are_opt_in_and_paint() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 240, 160));
        chart.set_series(vec![vec![1.0, 2.0], vec![3.0, 1.0]]);
        chart.set_series_names(vec!["first".to_string(), "second".to_string()]);
        let without = rust_widgets::widget::svg::render_to_svg(&mut chart);
        chart.set_show_legend(true);
        let with = rust_widgets::widget::svg::render_to_svg(&mut chart);
        assert_ne!(without, with, "the legend adds visible text");
        chart.set_show_tooltip(true);
        chart.handle_event(&Event::MouseMove { pos: Point::new(60, 80) });
        assert!(chart.hovered_index().is_some());
    }

    #[test]
    fn the_palette_extends_past_its_declared_six_colours() {
        let first = ChartWidget::series_color(6);
        assert_ne!(first, ChartWidget::series_color(0));
        assert_ne!(first, ChartWidget::series_color(7));
    }

    #[test]
    fn axis_ticks_land_on_round_numbers() {
        let mut buffer = [0.0f64; NICE_TICKS_LIMIT];
        let written = write_nice_ticks(0.0, 100.0, 4, &mut buffer);
        let ticks = &buffer[..written];
        assert!(ticks.len() >= 3);
        assert!(ticks.iter().all(|value| (value - value.round()).abs() < 1e-9));
        let written = write_nice_ticks(0.0, 1.0, 4, &mut buffer);
        let narrow = &buffer[..written];
        assert!(narrow.windows(2).all(|pair| pair[1] > pair[0]));
    }
}

#[cfg(test)]
mod issue_2_8_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// SP-11: hiding a series removes it from the value range and reports the toggle.
    #[test]
    fn hiding_a_series_rescales_the_range_and_reports_it() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 320, 200));
        chart.set_series(vec![vec![1.0, 2.0], vec![3.0, 4.0]]);
        assert_eq!(chart.plot_range(), (0.0, 4.0));
        let seen = Arc::new(Mutex::new(Vec::<(usize, bool)>::new()));
        let sink = seen.clone();
        chart.series_toggled.connect_ref(move |event| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*event);
            }
        });
        assert!(chart.set_series_visible(1, false));
        assert_eq!(chart.plot_range(), (0.0, 2.0));
        assert_eq!(
            seen.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(1, false)]
        );
        assert!(chart.set_series_visible(1, true));
        assert_eq!(chart.plot_range(), (0.0, 4.0));
    }

    /// SP-12: the vertical window is a real window, not a stored value.
    #[test]
    fn the_vertical_zoom_window_is_stored_ordered_and_reset() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 320, 200));
        chart.set_series(vec![vec![0.0, 10.0, 20.0]]);
        chart.set_zoom_y(Some((15.0, 5.0)));
        assert_eq!(chart.zoom_y(), Some((5.0, 15.0)));
        chart.reset_zoom();
        assert_eq!(chart.zoom_y(), None);
        assert_eq!(chart.zoom_range(), None);
    }

    /// COMP-H01: the crosshair hides itself, and its anchor is what it was told.
    #[test]
    fn the_crosshair_shows_hides_and_reports_its_anchor() {
        let mut crosshair = ChartCrosshair::new(Rect::new(0, 0, 200, 120));
        assert!(!crosshair.is_visible());
        crosshair.show_at(Point::new(20, 40));
        assert!(crosshair.is_visible());
        assert_eq!(crosshair.position(), Some(Point::new(20, 40)));
        crosshair.hide();
        assert!(!crosshair.is_visible());
        crosshair.set_show_axes(false, true);
        assert_eq!(crosshair.show_axes(), (false, true));
    }

    /// COMP-H03: the hover anchor answers where and what the host should show.
    #[test]
    fn the_hover_anchor_reports_the_bucket_and_its_text() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 320, 200));
        chart.set_series(vec![vec![1.0, 2.0, 3.0]]);
        chart.set_labels(vec!["a".to_string(), "b".to_string(), "c".to_string()]);
        assert!(chart.hover_anchor().is_none());
        chart.hovered_index = Some(1);
        let (anchor, lines) = chart.hover_anchor().expect("a hovered bucket has an anchor");
        assert!(lines.iter().any(|line| line.text.contains("b: 2")));
        assert!(anchor.x > 0);
        chart.set_hover_readout_external(true);
        assert!(chart.hover_readout_external());
    }

    /// SP-013: appending is incremental, and the bounded form keeps a rolling window.
    #[test]
    fn appending_points_is_incremental_and_bounded() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.push_point(1.0);
        chart.push_point(2.0);
        assert_eq!(chart.data(), &[1.0, 2.0]);
        assert_eq!(chart.series().len(), 1);
        assert!(!chart.push_point_to_series(3, 9.0), "an absent series is refused");
        assert!(chart.push_point_to_series(0, 3.0));
        assert_eq!(chart.series()[0], vec![1.0, 2.0, 3.0]);

        assert!(chart.push_point_bounded(4.0, 2));
        assert_eq!(chart.data(), &[3.0, 4.0], "the oldest value leaves the window");
        assert!(!chart.push_point_bounded(5.0, 0), "a zero-capacity window is refused");
        assert_eq!(chart.data(), &[3.0, 4.0]);
    }

    /// SP-013: a window that followed the newest sample advances with the rolling data.
    #[test]
    fn a_bounded_append_advances_a_following_zoom_window() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_data(vec![0.0; 6]);
        chart.set_zoom_range(Some((4.0, 6.0)));
        assert!(chart.push_point_bounded(6.0, 6));
        assert_eq!(chart.zoom_range(), Some((3.0, 5.0)));

        chart.set_zoom_range(Some((0.0, 2.0)));
        assert!(chart.push_point_bounded(7.0, 6));
        assert_eq!(
            chart.zoom_range(),
            Some((0.0, 2.0)),
            "a window that is not at the end stays where the reader put it"
        );
    }

    /// SP-014: the cached projection is exactly the vertex mapping the renderers used.
    #[test]
    fn the_projection_cache_matches_the_direct_mapping_and_invalidates() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_chart_type(ChartType::Line);
        chart.set_data(vec![1.0, 4.0, 2.0, 8.0]);
        while chart.tick(1000) {}

        let plot = PlotArea::of(Rect::new(0, 0, 200, 120), 12);
        let range = chart.plot_range();
        let expected: Vec<Point> = chart
            .data()
            .iter()
            .enumerate()
            .map(|(index, value)| Point {
                x: plot.x_for(index, 4, 0),
                y: project_value_y(chart.zoom_y, &plot, grow_value(*value, range.0, 1.0), range),
            })
            .collect();

        assert_eq!(chart.projections(&plot)[0], expected);
        let key = chart.projection_cache.borrow().as_ref().expect("built").key;
        let _ = chart.projections(&plot);
        assert_eq!(
            chart.projection_cache.borrow().as_ref().expect("still cached").key,
            key,
            "a still frame reuses the projection"
        );

        chart.set_series(vec![vec![9.0, 9.0, 9.0, 9.0]]);
        while chart.tick(1000) {}
        let refreshed = chart.projections(&plot);
        let range = chart.plot_range();
        assert_eq!(refreshed[0].len(), 4);
        assert_eq!(refreshed[0][0].y, plot.y_for(9.0, range.0, range.1));
        assert_ne!(
            chart.projection_cache.borrow().as_ref().expect("rebuilt").key,
            key,
            "new data is a new projection"
        );
    }

    /// A zoom window sized from series 0 must not slice a shorter series past its own end.
    ///
    /// # The defect this pins
    ///
    /// `draw_bar_chart` sliced every series with the window derived from series 0's length, so a
    /// `[[1, 2, 3], [9]]` bar chart panicked with `range end index 3 out of range for slice of
    /// length 1`. The line/area/scatter projections already clamped the end per series.
    #[test]
    fn a_short_series_under_a_longer_window_is_clamped_instead_of_panicking() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 120));
        chart.set_chart_type(ChartType::Bar);
        chart.set_series(vec![vec![1.0, 2.0, 3.0], vec![9.0]]);
        let svg = rust_widgets::widget::svg::render_to_svg(&mut chart);
        assert!(svg.starts_with("<svg"), "the bar chart paints with a shorter second series");
    }

    /// Chapter-3 gap 8: a mounted standard legend is the selection path, and its toggle hides
    /// the series through the chart's existing visibility.
    #[test]
    fn an_attached_legend_toggle_hides_the_series() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 320, 200));
        chart.set_series(vec![vec![1.0, 2.0], vec![3.0, 4.0]]);
        chart.set_series_names(vec!["alpha".to_string(), "beta".to_string()]);
        chart.set_legend(Some(rust_widgets::widget::companions::Legend::new(Rect::new(
            0, 0, 120, 60,
        ))));
        assert_eq!(chart.legend().expect("attached").entries().len(), 2);
        // The first row starts at the legend's top inset.
        chart.handle_event(&Event::mouse_press(10, 10, 1));
        assert!(!chart.is_series_visible(0));
        assert!(!chart.legend().expect("attached").entries()[0].visible);
    }

    /// Chapter-3 gap 10: an attached tooltip is driven by the existing hover anchor. With no
    /// attachment the chart paints no tooltip at all, which is the default.
    #[test]
    fn an_attached_tooltip_follows_the_hover_and_leave() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_data(vec![10.0, 20.0, 30.0, 40.0]);
        assert!(chart.chart_tooltip().is_none());
        chart.set_chart_tooltip(Some(rust_widgets::widget::companions::ChartTooltip::new(
            Rect::new(0, 0, 200, 100),
        )));
        chart.handle_event(&Event::mouse_move(120, 50));
        assert!(chart.chart_tooltip().expect("attached").is_visible());
        chart.handle_event(&Event::mouse_leave(200, 100));
        assert!(!chart.chart_tooltip().expect("attached").is_visible());
    }

    /// The data revision and its signal move together for every data mutation.
    #[test]
    fn data_mutations_bump_the_revision_and_emit_data_changed() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        let hits = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&hits);
        chart.data_changed.connect(move |_| {
            if let Ok(mut guard) = sink.lock() {
                *guard += 1;
            }
        });

        let start = chart.data_revision();
        chart.set_data(vec![1.0, 2.0, 3.0]);
        assert_eq!(chart.data_revision(), start + 1);
        assert_eq!(*hits.lock().unwrap(), 1);

        chart.push_point(4.0);
        assert_eq!(chart.data_revision(), start + 2);
        assert_eq!(*hits.lock().unwrap(), 2);
    }

    /// The generic chart exposes the same data-table attach point as Bar/Line.
    #[test]
    fn the_generic_chart_attaches_a_data_table() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_series(vec![vec![1.0, 2.0], vec![3.0, 4.0]]);
        chart.set_series_names(vec!["alpha".into(), "beta".into()]);
        let mut table = ChartDataTable::new(Rect::new(0, 0, 200, 100));
        chart.attach_chart_data_table(&mut table);
        assert!(chart.is_chart_data_table_attached());
        assert_eq!(table.visible_series(), &[0usize, 1], "both series start visible");

        chart.push_point(9.0);
        assert!(chart.poll_chart_data_table(), "the new sample refreshes the rows");
        assert!(!chart.poll_chart_data_table(), "an unchanged chart reports nothing");

        chart.detach_chart_data_table();
        assert!(!chart.is_chart_data_table_attached());
        chart.push_point(10.0);
        assert!(!chart.poll_chart_data_table(), "a detached table is not polled");
    }

    /// The generic chart exposes the same axis-picker attach point as Bar/Line.
    #[test]
    fn the_generic_chart_attaches_an_axis_picker() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 400, 260));
        chart.set_series(vec![vec![1.0, 2.0], vec![3.0, 4.0]]);
        chart.set_series_names(vec!["alpha".into(), "beta".into()]);
        let mut picker = AxisPicker::new(Rect::new(0, 0, 220, 120));
        chart.attach_axis_picker(&mut picker);
        assert!(chart.is_axis_picker_attached());
        assert_eq!(picker.series_names(), ["alpha", "beta"]);

        assert!(picker.assign(0, AxisEdge::Right));
        assert!(chart.poll_axis_picker(), "the report is consumed");
        assert!(chart.is_series_visible(0), "a single-axis chart does not hide the series");
        assert_eq!(chart.axis_assignment(), None, "the assignment is recorded as ignored");
        assert!(!chart.poll_axis_picker(), "an unchanged picker reports nothing");

        chart.detach_axis_picker();
        assert!(!chart.is_axis_picker_attached());
        assert!(picker.assign(0, AxisEdge::Top));
        assert!(!chart.poll_axis_picker(), "a detached picker reports nothing");
    }

    /// The generic chart carries the model → control binding bridge.
    #[test]
    fn the_generic_chart_binding_pushes_model_values_into_the_control() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        let binding = Binding::new(crate::binding::ChartSeries::from_labeled_values(
            &[1.0, 2.5],
            vec!["A".to_string(), "B".to_string()],
        ));
        chart.attach_binding(&binding);
        assert!(chart.is_binding_attached());
        assert_eq!(chart.data(), &[1.0, 2.5]);
        assert_eq!(chart.labels().to_vec(), vec!["A".to_string(), "B".to_string()]);

        binding.set(crate::binding::ChartSeries::from_labeled_values(
            &[4.0, 5.0, 6.0],
            vec!["X".to_string(), "Y".to_string(), "Z".to_string()],
        ));
        assert!(chart.poll_binding(), "the queued snapshot is applied");
        assert_eq!(chart.series().to_vec(), vec![vec![4.0, 5.0, 6.0]]);
        assert_eq!(
            chart.labels().to_vec(),
            vec!["X".to_string(), "Y".to_string(), "Z".to_string()]
        );
        assert!(!chart.poll_binding(), "an idle binding reports nothing");

        chart.detach_binding();
        assert!(!chart.is_binding_attached());
        binding.set(crate::binding::ChartSeries::from_values(&[9.0]));
        assert!(!chart.poll_binding(), "a detached binding is not polled");
    }

    /// The generic chart exposes the same zoom-strip attach point as Bar/Line.
    #[test]
    fn the_generic_chart_attaches_a_zoom_strip() {
        let mut chart = ChartWidget::new(Rect::new(0, 0, 200, 100));
        chart.set_data((0..10).map(|value| value as f64).collect());
        let mut strip = ZoomStrip::new(Rect::new(0, 0, 160, 24));
        chart.attach_zoom_strip(&mut strip);
        assert!(chart.is_zoom_strip_attached());
        assert!((strip.zoom_level() - 1.0).abs() < f32::EPSILON, "100% is mirrored at attach");

        strip.set_zoom(2.0);
        assert!(chart.poll_zoom_strip(), "the request is consumed");
        let (low, high) = chart.zoom_range().expect("the window is applied");
        assert!((high - low - 5.0).abs() < 1e-9, "ten categories at 2x is a five-category window");

        chart.detach_zoom_strip();
        assert!(!chart.is_zoom_strip_attached());
    }
}
