// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! BarChart widget — a vertical bar chart for visualizing categorical data.
//!
//! The BarChart widget draws axes, optional grid lines, vertical bars with
//! optional value labels on top. Each bar can have its own color, or all bars
//! share a default color.
//!
//! # Which layer this is (principle #49)
//!
//! A **control**: capability properties/events, driven by `data_binding/chart.rs`. The data-model
//! engine is `charts.rs` (built by the factory's generic `chart` kind). Both exist because they
//! serve different consumers; see `docs/issues/issue-20261111.md` R-26.
//!
//! # Rendering path
//!
//! With the `chart` feature enabled, the plot area, axes, grid and tick labels
//! are produced by the shared chart engine in [`crate::engine`], so this widget
//! and the SVG chart renderer share one implementation (see `plot_rect` below).
//!
//! Without that feature — `tablet` and `mobile` do not enable it — the widget
//! falls back to its own compact plot-area and grid loop. That path is kept
//! deliberately small so the two never diverge in the parts that matter: both
//! use the same bar geometry, labels and colors.

//!
//! # `enabled` and the chrome signals
//!
//! The `redraw` / `request_redraw` emits in the `attach_*` methods are **deliberately not gated**
//! by `enabled`: a disabled chart is still painted (greyed), so a companion that changed the model
//! still needs the surface repainted, and a repaint announces no user action. The model signals —
//! `series_toggled` and the zoom set — *are* gated in the mutators that emit them, so a host that
//! disabled the control hears nothing it cannot reach.

#[cfg(feature = "charts")]
use crate::engine::adapter::ChartContextAdapter;
use core::cell::RefCell;
use rust_widgets::compat::{lock, Arc, Mutex};
use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{ConnectionScope, Signal1};
use rust_widgets::style::{MotionSlot, PropertyDriver};
use rust_widgets::widget::capability::coercion::expect_f32;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
// `AxisConfig` / `AxisScale` are the chart's own axis model, not engine-only types: a
// `not(feature = "charts")` build still stores one (the backdrop path runs
// `AxisConfig::default()`), so they must not sit behind the engine gate. They were imported with
// the engine helpers, which is why a `tablet` build (device profile without the `chart` feature)
// could not name them.
#[cfg(feature = "charts")]
use crate::engine::charts::{
    compute_cartesian_layout_measured, draw_legend_entries_iter, draw_y_ticks,
    draw_y_ticks_configured, CartesianLayout,
};
use crate::engine::charts::{AxisConfig, AxisScale};
use rust_widgets::widget::metrics::role_font;
// The chrome derivation is shared with the engine-backed path deliberately: the
// `not(feature = "charts")` backdrop used to write its own light-chart literals, so a
// tablet/mobile build in the dark appearance drew a near-invisible chart. One
// derivation, both paths.
use crate::engine::charts::{axis_chrome, axis_chrome_color};
#[cfg(feature = "charts")]
use crate::engine::types::ChartContext;

thread_local! {
    /// Reused bar value-label buffer for the paint pass.
    static LABEL_SCRATCH: RefCell<String> = const { RefCell::new(String::new()) };
}
use crate::companions::{AxisEdge, AxisPicker};
use rust_widgets::widget::companions::{
    ChartDataTable, ChartSeriesSnapshot, ChartTooltip, Legend, LegendEntry, TooltipLine, ZoomStrip,
};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// Converts the shared engine's float plot area into the integer [`Rect`] this
/// widget positions bars in.
///
/// `CartesianLayout` stores `f32` geometry because it is shared with the SVG
/// backend; bar placement is pixel-exact, so the conversion happens once here
/// rather than at every use site.
#[cfg(feature = "charts")]
fn plot_rect(layout: &CartesianLayout) -> Rect {
    Rect::new(
        layout.plot_x().round() as i32,
        layout.plot_y().round() as i32,
        layout.plot_w().round().max(1.0) as u32,
        layout.plot_h().round().max(1.0) as u32,
    )
}

/// A single bar entry in the bar chart.
#[derive(Clone, Debug)]
pub struct BarEntry {
    /// Label displayed below the bar (X-axis category).
    pub label: String,
    /// Numeric value determining the bar height.
    pub value: f64,
    /// Optional per-bar color. Falls back to the chart's bar_color if None.
    pub color: Option<Color>,
}

impl BarEntry {
    /// Creates a new bar entry with the given label and value.
    pub fn new(label: impl Into<String>, value: f64) -> Self {
        Self { label: label.into(), value, color: None }
    }

    /// Sets a custom color for this bar entry.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
}

/// Which way the bars grow from the axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarOrientation {
    /// Bars grow upward from the horizontal axis; the default.
    #[default]
    Vertical,
    /// Bars grow rightward from the vertical axis, one category per row.
    Horizontal,
}

/// How several [`BarSeries`] share one category slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarGrouping {
    /// One bar per series, side by side inside the category slot; the default.
    #[default]
    Grouped,
    /// One bar per category, split by the series' contributions.
    Stacked,
}

/// One named series of category values in a [`BarChart`].
///
/// `values` is indexed by category: entry `n` is the bar for the chart's category label
/// `n`. A `color` overrides the palette entry for the whole series.
#[derive(Clone, Debug)]
pub struct BarSeries {
    /// The label shown in the legend. Empty hides the entry.
    pub name: String,
    /// One value per category.
    pub values: Vec<f64>,
    /// The caller's fill colour, or `None` to follow the chart's palette.
    pub color: Option<Color>,
    /// Whether the series is drawn and contributes to the value range.
    ///
    /// A legend click flips this flag; the default is `true`, so a series list that
    /// never touches it renders exactly as before.
    pub visible: bool,
}

impl BarSeries {
    /// Creates a named series from its per-category values.
    pub fn new(name: impl Into<String>, values: Vec<f64>) -> Self {
        Self { name: name.into(), values, color: None, visible: true }
    }

    /// Creates a series whose initial visibility is stated explicitly.
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Sets the series colour, replacing the palette entry.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
}

/// Ties an attached [`ChartDataTable`] to this chart (COMP-A8).
struct ChartDataTableBinding {
    /// Writer end of the table's snapshot queue; the table drains it in its own paint/event path.
    snapshots: Arc<Mutex<Option<ChartSeriesSnapshot>>>,
    /// Series indices the table toggled since the last poll.
    toggles: Arc<Mutex<Vec<usize>>>,
    /// The snapshot last pushed, so an unchanged chart does not rebuild the table.
    last_snapshot: ChartSeriesSnapshot,
    /// The `data_revision` the last snapshot was built from (CH2-01).
    last_revision: u64,
    /// The subscription, dropped with the binding so a detached chart leaves no slot behind.
    _scope: ConnectionScope,
}

/// Ties an attached [`ZoomStrip`] to this chart (COMP-A8).
struct ZoomStripBinding {
    /// Levels the strip requested since the last poll.
    requests: Arc<Mutex<Option<f32>>>,
    /// Whether the strip's Fit segment was activated since the last poll.
    fit_requests: Arc<Mutex<bool>>,
    /// Writer end of the strip's mirror queue; the strip drains it to follow a chart gesture.
    mirror: Arc<Mutex<Option<f32>>>,
    /// The factor last written to `mirror`, so a wheel zoom is forwarded once.
    last_pushed: f32,
    /// The subscription, dropped with the binding so a detached chart leaves no slot behind.
    _scope: ConnectionScope,
}

/// Ties an attached [`AxisPicker`] to this chart (COMP-A8).
struct AxisPickerBinding {
    /// Assignments reported since the last poll.
    assignments: Arc<Mutex<Vec<(usize, AxisEdge)>>>,
    /// The assignment the chart actually honoured, if any.
    applied: Option<(usize, AxisEdge)>,
    /// The subscription, dropped with the binding so a detached chart leaves no slot behind.
    _scope: ConnectionScope,
}

/// The cached hover overlay: `(category index, data revision, font size bits)` followed by the
/// formatted lines (text and ink) and their widest measured width.
type HoverReadout = (usize, u64, rust_widgets::core::Font, u32, Vec<(String, Color)>, i32);

/// A vertical bar chart widget for categorical data.
pub struct BarChart {
    base: BaseWidget,
    bars: Vec<BarEntry>,
    bar_color: Color,
    bar_spacing: f32,
    show_values: bool,
    show_grid: bool,
    min_value: Option<f64>,
    max_value: Option<f64>,
    /// Multi-series data. When empty, `bars` is the single series.
    series: Vec<BarSeries>,
    /// Category labels for multi-series mode.
    category_labels: Vec<String>,
    orientation: BarOrientation,
    grouping: BarGrouping,
    show_legend: bool,
    show_tooltip: bool,
    hovered: Option<usize>,
    /// The bar growth fraction, used only while `animate_bars` is set.
    reveal: PropertyDriver,
    animate_bars: bool,
    /// Whether data updates ease from the values currently on screen.
    animate_value_changes: bool,
    /// Progress of the running value-change transition, in `0.0..=1.0`.
    ///
    /// Only consulted while `animate_value_changes` is set; the start values live in
    /// `value_from_bars` / `value_from_series`.
    value_transition: PropertyDriver,
    /// The starting value of each bar for the running transition (single-series model).
    value_from_bars: Vec<f64>,
    /// The starting values of each series for the running transition (multi-series model).
    value_from_series: Vec<Vec<f64>>,
    /// The plot area from the last paint, reused for hit testing.
    last_plot_area: Option<Rect>,
    /// How the value axis maps values and chooses ticks.
    value_axis: AxisConfig,
    /// Whether the category slots run from right/last to left/first.
    category_reversed: bool,
    /// Whether wheel zoom and drag panning are enabled (CH-001).
    zoom_enabled: bool,
    /// The category-index window the zoom shows, or `None` for the whole axis.
    view_categories: Option<(f64, f64)>,
    /// The pointer position and window origin of a pan in progress.
    pan_origin: Option<(i32, f64)>,
    /// The last pointer position, so a wheel turn zooms around what it points at.
    last_pointer: Option<Point>,
    /// The legend column's clickable rows from the last paint.
    last_legend_area: Option<LegendArea>,
    /// Bumped whenever the bars, series, category labels or a series' visibility change, so the
    /// hover read-out cache cannot describe stale data.
    data_revision: u64,
    /// Cached `(data_revision, min, max)` from [`Self::value_extent`] (T3-18).
    ///
    /// `resolve_y_range` runs on every draw, and `value_extent` walks every series and point.
    /// The sibling `chart.rs` and `line_chart.rs` already key their extents on the revision; this
    /// was the one pane that re-scanned each frame.
    value_extent_cache: core::cell::Cell<Option<(u64, f64, f64)>>,
    /// The hover tooltip's formatted lines and their widest measured width, keyed by
    /// `(category index, data revision, font size bits)`.
    hover_readout: RefCell<Option<HoverReadout>>,
    /// Cached y-axis label width; `None` until the first measured paint.
    #[cfg(feature = "charts")]
    y_label_cache: Option<YAxisLabelCache>,
    /// Emitted with the category index under the pointer when hover enters a bar.
    ///
    /// Backward-compatible projection of [`Self::bar_hovered_with_series`]: it carries the
    /// category component of the same transition. New code should subscribe to the pair,
    /// which also names the series.
    pub bar_hovered: Signal1<usize>,
    /// Emitted with the category index when the pointer leaves a bar.
    ///
    /// The projection spelling of [`Self::bar_unhovered_with_series`].
    pub bar_unhovered: Signal1<usize>,
    /// Emitted with the category index of a clicked bar.
    ///
    /// The projection spelling of [`Self::bar_clicked_with_series`].
    pub bar_clicked: Signal1<usize>,
    /// Emitted with `(series, category)` when hover enters a bar (CH-04).
    ///
    /// This is the authoritative spelling: the three `_with_series` signals are emitted by
    /// the control's single hover/click path, and the single-index signals above are their
    /// category projection so existing subscribers keep working.
    pub bar_hovered_with_series: Signal1<(usize, usize)>,
    /// Emitted with `(series, category)` when the pointer leaves a bar (CH-04).
    pub bar_unhovered_with_series: Signal1<(usize, usize)>,
    /// Emitted with `(series, category)` of a clicked bar (CH-04).
    pub bar_clicked_with_series: Signal1<(usize, usize)>,
    /// Emitted with `(series, visible)` after a legend click or [`Self::set_series_visible`].
    pub series_toggled: Signal1<(usize, bool)>,
    /// Emitted after every mutation that bumps [`Self::data_revision`].
    ///
    /// The crate has no zero-argument signal type; a payload-free notification is
    /// `Signal1<()>`, the same spelling `DockArea::layout_changed` uses for the
    /// `Signal0` the issue asks for.
    pub data_changed: Signal1<()>,
    /// The chart title, painted centred at the top (CH-07).
    title: Option<String>,
    /// The x-axis title, painted under the plot (CH-07).
    x_axis_label: Option<String>,
    /// The y-axis title, painted above the plot's leading edge (CH-07).
    y_axis_label: Option<String>,
    /// An attached reference-line companion (COMP-F01).
    crosshair: Option<crate::engine::chart_surface::chart_crosshair::ChartCrosshair>,
    /// An attached standard tooltip painting the hover read-out.
    chart_tooltip: Option<ChartTooltip>,
    /// An attached standard legend; when set it replaces the self-drawn column.
    legend: Option<Legend>,
    /// The rows the attached legend should show, and the `data_revision` they were built from.
    ///
    /// `data_revision` is bumped by every mutator that changes the series, their names or their
    /// visibility, so it keys every input [`Self::legend_entries`] reads. While it is unchanged a
    /// draw reuses the rows instead of rebuilding a `Vec` plus one `String` per series every frame
    /// (W5-06, the same shape as `chart.rs` CH2-04). The cached rows are still compared against
    /// the attached legend's own, so an edit made through [`Self::legend_mut`] is corrected.
    legend_entries_cache: Option<(u64, rust_widgets::compat::Vec<LegendEntry>)>,
    /// Toggles queued by the attached legend's `series_toggled` signal.
    legend_events: rust_widgets::compat::Arc<
        rust_widgets::compat::Mutex<rust_widgets::compat::Vec<(usize, bool)>>,
    >,
    /// The attached chart data table binding (COMP-A8).
    chart_data_table: Option<ChartDataTableBinding>,
    /// The attached zoom strip binding (COMP-A8).
    zoom_strip: Option<ZoomStripBinding>,
    /// The attached axis picker binding (COMP-A8).
    axis_picker: Option<AxisPickerBinding>,
}

/// Cached width of the widest y-axis tick label.
///
/// The measurement depends only on the tick values (which the y range fixes), the
/// control width, the font, and the backend's DPI scale, so those form the key.
#[cfg(feature = "charts")]
struct YAxisLabelCache {
    y_min_bits: u64,
    y_max_bits: u64,
    width: u32,
    dpi_bits: u32,
    font: Font,
    widest: u32,
}

#[cfg(feature = "charts")]
impl YAxisLabelCache {
    /// Whether this cache still describes the requested measurement.
    fn matches(&self, y_min: f64, y_max: f64, width: u32, dpi_scale: f32, font: &Font) -> bool {
        self.y_min_bits == y_min.to_bits()
            && self.y_max_bits == y_max.to_bits()
            && self.width == width
            && self.dpi_bits == dpi_scale.to_bits()
            && &self.font == font
    }
}

/// The legend column's geometry and clickable row count.
#[derive(Clone, Copy)]
struct LegendArea {
    x: i32,
    y: i32,
    row_height: i32,
    rows: usize,
}

/// Font size of the value label drawn above each bar, in points.
const LABEL_FONT_SIZE: f32 = 10.0;

/// Font size of the category label drawn below the axis, in points.
const CATEGORY_FONT_SIZE: f32 = 9.0;

/// Distance between a bar's top edge and the bottom edge of its value label.
const LABEL_GAP: i32 = 4;

/// Distance from the plot baseline down to the top of the category label row.
const LABEL_ROW_TOP: i32 = 12;

impl BarChart {
    /// Width of the widest y-axis tick label.
    ///
    /// Measures only when the y range, the control width, the font or the DPI scale
    /// changes; every other paint reuses the width the previous one measured.
    #[cfg(feature = "charts")]
    fn widest_y_label(
        &mut self,
        context: &RenderContext,
        y_min: f64,
        y_max: f64,
        width: u32,
        font: Font,
    ) -> f32 {
        let dpi_scale = context.dpi_scale();
        if let Some(cache) = self.y_label_cache.as_ref() {
            if cache.matches(y_min, y_max, width, dpi_scale, &font) {
                return cache.widest as f32;
            }
        }
        let mut widest = 0u32;
        for step in 0..=4 {
            let value = y_min + (y_max - y_min) * f64::from(step) / 4.0;
            let label = format!("{value:.1}");
            widest = widest.max(context.measure_text(&label, &font).width);
        }
        self.y_label_cache = Some(YAxisLabelCache {
            y_min_bits: y_min.to_bits(),
            y_max_bits: y_max.to_bits(),
            width,
            dpi_bits: dpi_scale.to_bits(),
            font,
            widest,
        });
        widest as f32
    }

    /// Creates a new BarChart widget with the given geometry.
    ///
    /// Defaults: blue bars, spacing 0.2 (20% of bar slot), values shown, grid enabled.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::BarChart, geometry, "BarChart"),
            bars: Vec::new(),
            bar_color: Color::PRIMARY,
            bar_spacing: 0.2,
            show_values: true,
            show_grid: true,
            min_value: None,
            max_value: None,
            series: Vec::new(),
            category_labels: Vec::new(),
            orientation: BarOrientation::Vertical,
            grouping: BarGrouping::Grouped,
            show_legend: false,
            show_tooltip: false,
            hovered: None,
            reveal: PropertyDriver::at(1.0, MotionSlot::Normal),
            animate_bars: false,
            animate_value_changes: false,
            value_transition: PropertyDriver::at(1.0, MotionSlot::Normal),
            value_from_bars: Vec::new(),
            value_from_series: Vec::new(),
            last_plot_area: None,
            value_axis: AxisConfig::default(),
            category_reversed: false,
            zoom_enabled: false,
            view_categories: None,
            pan_origin: None,
            last_pointer: None,
            last_legend_area: None,
            data_revision: 0,
            value_extent_cache: core::cell::Cell::new(None),
            hover_readout: RefCell::new(None),
            #[cfg(feature = "charts")]
            y_label_cache: None,
            bar_hovered: Signal1::new(),
            bar_unhovered: Signal1::new(),
            bar_clicked: Signal1::new(),
            bar_hovered_with_series: Signal1::new(),
            bar_unhovered_with_series: Signal1::new(),
            bar_clicked_with_series: Signal1::new(),
            series_toggled: Signal1::new(),
            data_changed: Signal1::new(),
            title: None,
            x_axis_label: None,
            y_axis_label: None,
            crosshair: None,
            chart_tooltip: None,
            legend: None,
            legend_entries_cache: None,
            legend_events: rust_widgets::compat::Arc::new(rust_widgets::compat::Mutex::new(
                rust_widgets::compat::Vec::new(),
            )),
            chart_data_table: None,
            zoom_strip: None,
            axis_picker: None,
        }
    }

    /// Replaces the multi-series data and its category labels at once.
    ///
    /// Values are stored by category index, so every slot keeps its label: a non-finite value is
    /// kept in place and simply draws no bar (the painter skips it), rather than being removed and
    /// shifting every later value into the previous category's slot. When `series` is non-empty the
    /// chart draws in multi-series mode and ignores [`Self::bars`]; setting an empty list returns it
    /// to the single-series model.
    pub fn set_series(&mut self, series: Vec<BarSeries>, category_labels: Vec<String>) {
        let next = series;
        if self.animate_value_changes && self.series_shape_matches(&next, &category_labels) {
            let from: Vec<Vec<f64>> = (0..self.series.len())
                .map(|series_index| {
                    (0..self.series[series_index].values.len())
                        // A slot with no drawn value maps to `0.0` rather than being filtered
                        // out: the start list is indexed by category, so dropping an entry
                        // would ease every later category from the wrong starting value.
                        .map(|category| {
                            self.rendered_series_value(series_index, category).unwrap_or(0.0)
                        })
                        .collect()
                })
                .collect();
            self.series = next;
            self.category_labels = category_labels;
            let unchanged = from.iter().zip(&self.series).all(|(start, series)| {
                start.iter().zip(&series.values).all(|(old, new)| *old == *new)
            });
            if unchanged {
                self.clear_value_transition();
            } else {
                self.value_from_series = from;
                self.value_from_bars.clear();
                self.start_value_transition();
            }
        } else {
            self.clear_value_transition();
            self.series = next;
            self.category_labels = category_labels;
            self.restart_growth();
        }
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.revalidate_hover();
        self.sync_legend();
        self.base.request_redraw();
    }

    /// The revision of the current data.
    ///
    /// Bumped by every mutator that changes the bars, series, category labels or a series'
    /// visibility. A host can key a cached snapshot on it instead of comparing whole lists.
    pub fn data_revision(&self) -> u64 {
        self.data_revision
    }

    /// Returns the multi-series data.
    pub fn series(&self) -> &[BarSeries] {
        &self.series
    }

    /// Returns the category labels used in multi-series mode.
    pub fn category_labels(&self) -> &[String] {
        &self.category_labels
    }

    /// Sets the bar direction.
    pub fn set_orientation(&mut self, orientation: BarOrientation) {
        if self.orientation == orientation {
            return;
        }
        self.orientation = orientation;
        self.base.request_redraw();
    }

    /// Returns the bar direction.
    pub fn orientation(&self) -> BarOrientation {
        self.orientation
    }

    /// Sets how several series share a category slot.
    pub fn set_grouping(&mut self, grouping: BarGrouping) {
        if self.grouping == grouping {
            return;
        }
        self.grouping = grouping;
        self.base.request_redraw();
    }

    /// Returns the grouping mode.
    pub fn grouping(&self) -> BarGrouping {
        self.grouping
    }

    /// Shows or hides the multi-series legend.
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

    /// The value axis presentation (scale, direction, tick step).
    pub fn value_axis_config(&self) -> AxisConfig {
        self.value_axis
    }

    /// Replaces the value axis presentation.
    pub fn set_value_axis_config(&mut self, config: AxisConfig) {
        if self.value_axis == config {
            return;
        }
        self.value_axis = config;
        self.base.request_redraw();
    }

    /// Sets the value axis scale. [`AxisScale::Linear`] is the default.
    pub fn set_value_scale(&mut self, scale: AxisScale) {
        let mut config = self.value_axis;
        config.scale = scale;
        self.set_value_axis_config(config);
    }

    /// Reverses the value axis when `reversed` is set.
    pub fn set_value_reversed(&mut self, reversed: bool) {
        let mut config = self.value_axis;
        config.reversed = reversed;
        self.set_value_axis_config(config);
    }

    /// Enables 1-2-5 automatic tick steps when no manual value step is set.
    pub fn set_auto_tick_step(&mut self, auto: bool) {
        let mut config = self.value_axis;
        config.auto_step = auto;
        self.set_value_axis_config(config);
    }

    /// Fixes the value-axis tick step, or restores the derived step with `None`.
    pub fn set_value_tick_step(&mut self, step: Option<f64>) {
        let mut config = self.value_axis;
        config.step = step.filter(|value| value.is_finite() && *value > 0.0);
        self.set_value_axis_config(config);
    }

    /// Reverses the category order (right-to-left / bottom-to-top) when set.
    pub fn set_category_reversed(&mut self, reversed: bool) {
        if self.category_reversed == reversed {
            return;
        }
        self.category_reversed = reversed;
        self.base.request_redraw();
    }

    /// Enables wheel zoom and drag panning over the category axis (CH-001).
    pub fn set_zoom_enabled(&mut self, enabled: bool) {
        if self.zoom_enabled == enabled {
            return;
        }
        self.zoom_enabled = enabled;
        if !enabled {
            self.view_categories = None;
            self.pan_origin = None;
        }
        self.base.request_redraw();
    }

    /// Returns whether category zoom and pan are enabled.
    pub fn is_zoom_enabled(&self) -> bool {
        self.zoom_enabled
    }

    /// The visible category-index window, or `None` while the whole axis is shown.
    pub fn view_window(&self) -> Option<(f64, f64)> {
        self.view_categories
    }

    /// Sets an explicit category window; the range is normalised and clamped to the axis.
    pub fn set_view_window(&mut self, window: Option<(f64, f64)>) {
        let categories = self.category_count();
        self.view_categories = window.map(|(low, high)| {
            let (low, high) = if low <= high { (low, high) } else { (high, low) };
            let low = low.clamp(0.0, categories as f64);
            let high = high.clamp(0.0, categories as f64);
            (low, high)
        });
        if self.view_categories.is_some_and(|(low, high)| high - low < 1.0) {
            self.view_categories = None;
        }
        self.base.request_redraw();
    }

    /// Restores the full category axis.
    pub fn reset_view(&mut self) {
        if self.view_categories.is_none() && self.pan_origin.is_none() {
            return;
        }
        self.view_categories = None;
        self.pan_origin = None;
        self.base.request_redraw();
    }

    /// The half-open category range the window shows.
    fn category_window(&self, categories: usize) -> (usize, usize) {
        let Some((low, high)) = self.view_categories else {
            return (0, categories);
        };
        let first = low.floor().clamp(0.0, categories as f64) as usize;
        let last = high.ceil().clamp(0.0, categories as f64) as usize;
        if last <= first {
            (0, categories)
        } else {
            (first, last)
        }
    }

    /// Whether series `index` is drawn and contributes to the value range.
    pub fn is_series_visible(&self, index: usize) -> bool {
        self.series.get(index).is_some_and(|series| series.visible)
    }

    /// Shows or hides series `index`, reporting the change through [`Self::series_toggled`].
    ///
    /// Returns `false` when `index` is out of bounds.
    pub fn set_series_visible(&mut self, index: usize, visible: bool) -> bool {
        let Some(series) = self.series.get_mut(index) else {
            return false;
        };
        if series.visible == visible {
            return true;
        }
        series.visible = visible;
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.revalidate_hover();
        self.sync_legend();
        // A disabled chart still applies the toggle and repaints; it must not announce a series
        // the user cannot reach (the `StackedWidget` shape this gate exists for).
        if self.base.is_enabled() {
            self.series_toggled.emit((index, visible));
        }
        self.base.request_redraw();
        true
    }

    /// Mounts `legend` as this chart's legend, or restores the self-drawn column with `None`.
    ///
    /// The attached legend is checkable, and its `series_toggled` signal drives
    /// [`Self::set_series_visible`]. While one is attached the chart paints it and skips its own
    /// column; the self-drawn path is unchanged when no legend is attached.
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

    /// The entries the attached legend should show for the current series.
    fn legend_entries(&self) -> rust_widgets::compat::Vec<LegendEntry> {
        (0..self.series.len())
            .map(|index| {
                let series = &self.series[index];
                let label = if series.name.is_empty() {
                    format!("Series {}", index + 1)
                } else {
                    series.name.clone()
                };
                LegendEntry::new(label, self.series_color(index))
                    .with_visible(self.is_series_visible(index))
            })
            .collect()
    }

    /// Brings the attached legend's rows in line with the chart's series and visibility.
    fn sync_legend(&mut self) {
        // A toggle made on the companion programmatically (not through the chart's event path)
        // is queued by the same slot; apply it before overwriting the companion's rows. A toggle
        // bumps `data_revision`, so the rows are rebuilt below when one arrived.
        self.drain_legend_toggles();
        // No attached legend means there is nothing to keep in line, and no reason to build the
        // rows at all (the self-drawn column reads the series directly). This early return is why
        // an unattached chart no longer formats `Series N` labels for a legend it does not have.
        if self.legend.is_none() {
            return;
        }
        let revision = self.data_revision;
        let fresh =
            self.legend_entries_cache.as_ref().is_some_and(|(cached, _)| *cached == revision);
        if !fresh {
            let desired = self.legend_entries();
            self.legend_entries_cache = Some((revision, desired));
        }
        let Some((_, desired)) = self.legend_entries_cache.as_ref() else {
            return;
        };
        if let Some(legend) = self.legend.as_mut() {
            if legend.entries() != desired.as_slice() {
                legend.set_entries(desired.clone());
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

    /// The series index of the legend row under `pos`, when the legend is shown.
    fn legend_entry_at(&self, pos: Point) -> Option<usize> {
        if !self.show_legend || self.legend.is_some() {
            return None;
        }
        let area = self.last_legend_area?;
        if pos.x < area.x || pos.y < area.y {
            return None;
        }
        let row = ((pos.y - area.y) / area.row_height.max(1)) as usize;
        if row >= area.rows {
            return None;
        }
        self.series
            .iter()
            .enumerate()
            .filter(|(_, series)| !series.name.is_empty())
            .nth(row)
            .map(|(index, _)| index)
    }

    // ── COMP-A8 companion wiring ──

    /// Follows `table` as this chart's data table (COMP-A8).
    ///
    /// Data flows chart → table: the current series are written into
    /// [`ChartDataTable::set_from_series`] immediately, and [`Self::poll_chart_data_table`]
    /// re-pushes the snapshot whenever the series change. Each point uses the category index as
    /// its X and the series value as its Y. Toggles flow table → chart: a row click emits
    /// `series_toggled`, which the poll applies through [`Self::set_series_visible`].
    ///
    /// The snapshot carries the chart's visibility too, so a hidden series does not reappear in
    /// the table on the next data change. Only the multi-series model is exposed: the
    /// single-series [`BarEntry`] list has no names and no per-bar visibility, so there is no
    /// honest series identity to hand the table. Attaching replaces any previous table; after
    /// [`Self::detach_chart_data_table`] the table keeps its last snapshot.
    pub fn attach_chart_data_table(&mut self, table: &mut ChartDataTable) {
        let snapshots = Arc::new(Mutex::new(None));
        table.accept_series_updates(Arc::clone(&snapshots));

        let toggles = Arc::new(Mutex::new(Vec::new()));
        let scope = ConnectionScope::new();
        let sink = Arc::clone(&toggles);
        let redraw = self.base.redraw_requested_signal().clone();
        table.series_toggled.connect_scoped(&scope, move |index| {
            lock(&sink).push(*index);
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
            last_revision: self.data_revision,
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
            Some(binding) => core::mem::take(&mut *lock(&binding.toggles)),
            None => return false,
        };
        let mut changed = false;
        for index in toggles {
            let next = !self.is_series_visible(index);
            changed |= self.set_series_visible(index, next);
        }
        // CH2-01: `data_revision` is bumped by every mutator whose result the snapshot reads,
        // including `set_series_visible`, so an unchanged chart skips the O(points) rebuild.
        if self.chart_data_table.as_ref().is_some_and(|b| b.last_revision == self.data_revision) {
            return changed;
        }
        let current = self.chart_data_snapshot();
        let differs =
            self.chart_data_table.as_ref().is_some_and(|binding| current != binding.last_snapshot);
        if let Some(binding) = self.chart_data_table.as_mut() {
            binding.last_revision = self.data_revision;
            if differs {
                *lock(&binding.snapshots) = Some(current.clone());
                binding.last_snapshot = current;
            }
        }
        changed |= differs;
        changed
    }

    /// Follows `strip` as this chart's zoom control (COMP-A8).
    ///
    /// Intent flows strip → chart: `zoom_requested` and `fit_requested` are queued and applied by
    /// [`Self::poll_zoom_strip`]. A requested level is absolute over the full category axis — the
    /// window becomes `category_count / level`, centred on the current view, and a level beyond
    /// the category count is capped there because the chart cannot show less than one category —
    /// while Fit restores the whole axis. The readout flows chart → strip: a wheel zoom or pan
    /// changes the view factor, and the poll mirrors that factor back so the percentage follows
    /// the chart. The mirror write is queued for the strip's own drain path.
    pub fn attach_zoom_strip(&mut self, strip: &mut ZoomStrip) {
        let requests = Arc::new(Mutex::new(None));
        let fit_requests = Arc::new(Mutex::new(false));
        let mirror = Arc::new(Mutex::new(None));
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();

        // Mirror the chart's current view before subscribing: a level pushed now must not come
        // back as a fresh request.
        let factor = self.zoom_factor();
        strip.set_zoom(factor);
        strip.accept_zoom_updates(Arc::clone(&mirror));

        let request_sink = Arc::clone(&requests);
        let request_redraw = redraw.clone();
        strip.zoom_requested.connect_scoped(&scope, move |level| {
            *lock(&request_sink) = Some(*level);
            // A strip click redraws the chart, so the poll that applies it happens next frame.
            request_redraw.emit();
        });
        let fit_sink = Arc::clone(&fit_requests);
        strip.fit_requested.connect_scoped(&scope, move |_mode| {
            *lock(&fit_sink) = true;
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
                lock(&binding.requests).take(),
                core::mem::replace(&mut *lock(&binding.fit_requests), false),
            )
        };
        let mut changed = fit || request.is_some();
        if fit {
            self.reset_view();
        }
        if let Some(level) = request {
            let _ = self.apply_zoom_level(level);
        }
        let factor = self.zoom_factor();
        if let Some(binding) = self.zoom_strip.as_mut() {
            if (factor - binding.last_pushed).abs() > f32::EPSILON {
                *lock(&binding.mirror) = Some(factor);
                binding.last_pushed = factor;
                changed = true;
            }
        }
        changed
    }

    /// Follows `picker` as this chart's series-to-edge list (COMP-A8).
    ///
    /// On attach the picker receives this chart's series names. Assignments flow picker → chart
    /// and are applied by [`Self::poll_axis_picker`]; because a [`BarChart`] has one category axis
    /// and one value axis it cannot honour a per-series edge, so the assignment is recorded as
    /// `None` rather than mapped onto a model the chart does not have (see
    /// [`Self::axis_assignment`]).
    pub fn attach_axis_picker(&mut self, picker: &mut AxisPicker) {
        picker.set_series(self.chart_series_names());

        let assignments = Arc::new(Mutex::new(Vec::new()));
        let scope = ConnectionScope::new();
        let sink = Arc::clone(&assignments);
        let redraw = self.base.redraw_requested_signal().clone();
        picker.axis_assigned.connect_scoped(&scope, move |value| {
            lock(&sink).push(*value);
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
            core::mem::take(&mut *lock(&binding.assignments))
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
    /// Always `None` here: a [`BarChart`] has one category axis and one value axis, so it has no
    /// per-series edge to move a series to. The report is drained and recorded honestly instead
    /// of being mapped onto an axis model the chart does not have.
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

    /// The label one series is known by: its name, or the legend's `Series N` fallback.
    fn series_name(&self, index: usize) -> String {
        match self.series.get(index) {
            Some(series) if !series.name.is_empty() => series.name.clone(),
            _ => format!("Series {}", index + 1),
        }
    }

    /// The chart's series and visibility as the data table's snapshot.
    fn chart_data_snapshot(&self) -> ChartSeriesSnapshot {
        let series = (0..self.series.len())
            .map(|index| {
                let points = self.series[index]
                    .values
                    .iter()
                    .enumerate()
                    .map(|(category, value)| (category as f64, *value))
                    .collect();
                (self.series_name(index), points)
            })
            .collect();
        let visible =
            (0..self.series.len()).filter(|&index| self.is_series_visible(index)).collect();
        (series, visible)
    }

    /// The series labels the axis picker lists.
    fn chart_series_names(&self) -> Vec<String> {
        (0..self.series.len()).map(|index| self.series_name(index)).collect()
    }

    /// The chart's current category zoom as a factor over the full axis.
    fn zoom_factor(&self) -> f32 {
        let base_span = self.category_count() as f64;
        let (low, high) = self.view_categories.unwrap_or((0.0, base_span));
        let span = high - low;
        if !base_span.is_finite() || base_span <= 0.0 || !span.is_finite() || span <= 0.0 {
            return 1.0;
        }
        let factor = (base_span / span) as f32;
        if factor.is_finite() {
            factor
        } else {
            1.0
        }
    }

    /// Sets the category window to `category_count / level`, centred on the current view.
    ///
    /// Returns whether the view moved. A non-positive or non-finite level, or a chart with no
    /// categories, is refused. The level is capped at the category count because
    /// [`Self::set_view_window`] refuses a window narrower than one category.
    fn apply_zoom_level(&mut self, level: f32) -> bool {
        let base_span = self.category_count() as f64;
        if !base_span.is_finite() || base_span <= 0.0 {
            return false;
        }
        let level = f64::from(level);
        if !level.is_finite() || level <= 0.0 {
            return false;
        }
        let level = level.min(base_span);
        let (low, high) = self.view_categories.unwrap_or((0.0, base_span));
        let centre = low + (high - low) * 0.5;
        let half = base_span / level * 0.5;
        let next = (centre - half, centre + half);
        let tolerance = base_span * 1e-9;
        if self.view_categories.is_some_and(|(old_low, old_high)| {
            (old_low - next.0).abs() <= tolerance && (old_high - next.1).abs() <= tolerance
        }) {
            return false;
        }
        self.set_view_window(Some(next));
        true
    }

    /// Enables the hover tooltip.
    pub fn set_show_tooltip(&mut self, show: bool) {
        if self.show_tooltip == show {
            return;
        }
        self.show_tooltip = show;
        self.base.request_redraw();
    }

    /// Returns whether the hover tooltip is enabled.
    pub fn show_tooltip(&self) -> bool {
        self.show_tooltip
    }

    /// Enables the bar growth animation.
    ///
    /// The animation is opt-in: a chart that never asks for it paints at its values on the
    /// first frame, exactly as before.
    pub fn set_animate_bars(&mut self, animate: bool) {
        if self.animate_bars == animate {
            return;
        }
        self.animate_bars = animate;
        if !animate {
            self.reveal.jump_to(1.0);
        }
        self.base.request_redraw();
    }

    /// Returns whether the bar growth animation is enabled.
    pub fn animate_bars(&self) -> bool {
        self.animate_bars
    }

    /// Enables easing of value changes made through [`Self::set_bars`] and [`Self::set_series`].
    ///
    /// # What eases and what jumps
    ///
    /// With this on, an update whose **shape** is unchanged keeps the values currently on screen
    /// as the start and eases to the new ones through the crate's motion system. For the
    /// single-series model the shape is the bar count; for the multi-series model it is the
    /// series count, each series' value count, and the drawn category count.
    ///
    /// A shape change — a category added or removed, a series added or removed, or switching
    /// between the single-series and multi-series models — has no compatible previous frame to
    /// interpolate from, so it jumps to the new data instead. A pure value change eases.
    ///
    /// The default is off: a data update paints the new values on the next frame, exactly as
    /// before. Turning it off during a transition lands the bars on their targets immediately.
    ///
    /// This flag is independent of [`Self::set_animate_bars`], which is the one-shot
    /// grow-from-zero reveal. A value change that eases does not restart that reveal.
    pub fn set_animate_value_changes(&mut self, animate: bool) {
        if self.animate_value_changes == animate {
            return;
        }
        self.animate_value_changes = animate;
        if !animate {
            self.clear_value_transition();
        }
        self.base.request_redraw();
    }

    /// Returns whether data updates ease from the previously drawn values.
    pub fn animate_value_changes(&self) -> bool {
        self.animate_value_changes
    }

    /// How far the bars have grown, in `0.0..=1.0`.
    pub fn growth_progress(&self) -> f32 {
        self.reveal.value()
    }

    /// Sets the bar growth fraction, clamped to `0.0..=1.0`.
    ///
    /// This is the scrubbing counterpart of [`Self::growth_progress`]: a designer timeline can
    /// place the reveal at an exact frame instead of waiting for [`Widget::tick`]. The value is
    /// painted even while [`Self::set_animate_bars`] is off, because the draw path reads the same
    /// progress either way; a non-finite value is ignored.
    pub fn set_bar_growth_progress(&mut self, progress: f32) {
        if !progress.is_finite() {
            return;
        }
        self.reveal.jump_to(progress.clamp(0.0, 1.0));
        self.base.request_redraw();
    }

    /// The hovered category index, if any.
    pub fn hovered_bar(&self) -> Option<usize> {
        self.hovered
    }

    /// Restarts the growth animation when it is enabled.
    fn restart_growth(&mut self) {
        if self.animate_bars {
            self.reveal.jump_to(0.0);
            self.reveal.set_target(1.0);
        }
    }

    /// Lands the running value transition on its targets and drops its start values.
    fn clear_value_transition(&mut self) {
        self.value_transition.jump_to(1.0);
        self.value_from_bars.clear();
        self.value_from_series.clear();
    }

    /// Starts the progress driver; the caller has already installed the start values.
    fn start_value_transition(&mut self) {
        self.value_transition.jump_to(0.0);
        self.value_transition.set_target(1.0);
    }

    /// The value the painter draws for `category` in the single-series model.
    ///
    /// This is the one place values are interpolated: the draw loop, the value labels and the
    /// axis range all read through it, so a bar and the label above it can never disagree.
    fn rendered_bar_value(&self, category: usize) -> Option<f64> {
        let target = self.bars.get(category)?.value;
        Some(self.eased_value(self.value_from_bars.get(category).copied(), target))
    }

    /// The value the painter draws for `category` in `series[series_index]`.
    ///
    /// `None` means "no bar here": either the slot is absent, or it holds a non-finite value.
    /// The slot itself stays in `values` so a category-indexed series keeps its alignment.
    fn rendered_series_value(&self, series_index: usize, category: usize) -> Option<f64> {
        let target = *self.series.get(series_index)?.values.get(category)?;
        let value = self.eased_value(
            self.value_from_series
                .get(series_index)
                .and_then(|values| values.get(category))
                .copied(),
            target,
        );
        value.is_finite().then_some(value)
    }

    /// Interpolates a value between the point a transition started at and its target.
    ///
    /// `from` is `None` when no transition covers this value, in which case the target is drawn
    /// as-is. That is also the answer whenever the easing flag is off, so a stale start value can
    /// never move a bar the caller expects to be static.
    fn eased_value(&self, from: Option<f64>, target: f64) -> f64 {
        match from {
            Some(from) if self.animate_value_changes => {
                let progress = f64::from(self.value_transition.value().clamp(0.0, 1.0));
                from + (target - from) * progress
            }
            _ => target,
        }
    }

    /// Whether `next` has the same drawn shape as the current single-series model.
    fn bar_shape_matches(&self, next: &[BarEntry]) -> bool {
        self.series.is_empty() && self.bars.len() == next.len()
    }

    /// Whether `next` has the same drawn shape as the current multi-series model.
    ///
    /// Labels are compared by their contribution to the drawn category count rather than by
    /// text: renaming a label keeps the slot layout and may ease, while adding or removing a
    /// category slot may not.
    fn series_shape_matches(&self, next: &[BarSeries], labels: &[String]) -> bool {
        if self.series.is_empty() || self.series.len() != next.len() {
            return false;
        }
        if !self.series.iter().zip(next).all(|(old, new)| old.values.len() == new.values.len()) {
            return false;
        }
        let next_categories =
            next.iter().map(|series| series.values.len()).max().unwrap_or(0).max(labels.len());
        self.category_count() == next_categories
    }

    /// Drops a hover index the new data no longer has a bar for.
    fn revalidate_hover(&mut self) {
        let categories = self.category_count();
        if self.hovered.is_some_and(|index| index >= categories) {
            if let Some(index) = self.hovered.take() {
                let series = self.series_at(Point::new(0, 0), Rect::new(0, 0, 1, 1), index);
                self.emit_bar_unhovered(series, index);
            }
        }
    }

    /// The number of categories the chart draws.
    pub fn category_count(&self) -> usize {
        if self.series.is_empty() {
            self.bars.len()
        } else {
            self.series
                .iter()
                .map(|series| series.values.len())
                .max()
                .unwrap_or(0)
                .max(self.category_labels.len())
        }
    }

    /// The chart title, when one is set (CH-07).
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Attaches a crosshair companion (COMP-F01).
    pub fn set_crosshair(
        &mut self,
        crosshair: Option<crate::engine::chart_surface::chart_crosshair::ChartCrosshair>,
    ) {
        self.crosshair = crosshair;
        self.base.request_redraw();
    }

    /// The attached crosshair, when one is set.
    pub fn crosshair(
        &self,
    ) -> Option<&crate::engine::chart_surface::chart_crosshair::ChartCrosshair> {
        self.crosshair.as_ref()
    }

    /// The attached crosshair mutably, when one is set.
    pub fn crosshair_mut(
        &mut self,
    ) -> Option<&mut crate::engine::chart_surface::chart_crosshair::ChartCrosshair> {
        self.crosshair.as_mut()
    }

    /// Attaches a standard tooltip painting the hover read-out.
    pub fn attach_tooltip(&mut self, tooltip: ChartTooltip) {
        self.chart_tooltip = Some(tooltip);
        self.sync_chart_tooltip();
        self.base.request_redraw();
    }

    /// Detaches the standard tooltip.
    pub fn detach_tooltip(&mut self) -> Option<ChartTooltip> {
        let removed = self.chart_tooltip.take();
        if removed.is_some() {
            self.base.request_redraw();
        }
        removed
    }

    /// Whether a standard tooltip is attached.
    pub fn is_tooltip_attached(&self) -> bool {
        self.chart_tooltip.is_some()
    }

    /// The attached standard tooltip, when one is mounted.
    pub fn tooltip(&self) -> Option<&ChartTooltip> {
        self.chart_tooltip.as_ref()
    }

    /// The attached standard tooltip mutably, when one is mounted.
    pub fn tooltip_mut(&mut self) -> Option<&mut ChartTooltip> {
        self.chart_tooltip.as_mut()
    }

    /// The hovered bar's anchor and suggested tooltip content.
    pub fn hover_anchor(&self) -> Option<(Point, rust_widgets::compat::Vec<TooltipLine>)> {
        let index = self.hovered?;
        let plot = self.last_plot_area?;
        let band = self.hover_band(index, plot)?;
        let point = Point::new(band.x + band.width as i32 + 8, band.y + 6);
        let category_label = self
            .category_labels
            .get(index)
            .cloned()
            .or_else(|| self.bars.get(index).map(|bar| bar.label.clone()))
            .unwrap_or_else(|| index.to_string());
        let mut lines = rust_widgets::compat::Vec::new();
        lines.push(TooltipLine::new(category_label));
        if self.series.is_empty() {
            if let Some(bar) = self.bars.get(index) {
                lines.push(TooltipLine::new(std::format!("{}", bar.value)));
            }
        } else {
            for (series_index, series) in self.series.iter().enumerate() {
                if !series.visible {
                    continue;
                }
                let Some(value) = series.values.get(index).copied() else {
                    continue;
                };
                let name = if series.name.is_empty() {
                    std::format!("Series {}", series_index + 1)
                } else {
                    series.name.clone()
                };
                lines.push(TooltipLine::colored(
                    std::format!("{name}: {value}"),
                    self.series_color(series_index),
                ));
            }
        }
        Some((point, lines))
    }

    fn sync_chart_tooltip(&mut self) {
        let anchor = self.hover_anchor();
        if let Some(tooltip) = self.chart_tooltip.as_mut() {
            match anchor {
                Some((point, lines)) => tooltip.show_at(point, lines),
                None => tooltip.hide(),
            }
        }
    }

    /// Sets the chart title, painted centred at the top.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
        self.base.request_redraw();
    }

    /// Removes the chart title.
    pub fn clear_title(&mut self) {
        self.title = None;
        self.base.request_redraw();
    }

    /// The x-axis title, when one is set.
    pub fn x_axis_label(&self) -> Option<&str> {
        self.x_axis_label.as_deref()
    }

    /// Sets the x-axis title.
    pub fn set_x_axis_label(&mut self, label: impl Into<String>) {
        self.x_axis_label = Some(label.into());
        self.base.request_redraw();
    }

    /// The y-axis title, when one is set.
    pub fn y_axis_label(&self) -> Option<&str> {
        self.y_axis_label.as_deref()
    }

    /// Sets the y-axis title.
    pub fn set_y_axis_label(&mut self, label: impl Into<String>) {
        self.y_axis_label = Some(label.into());
        self.base.request_redraw();
    }

    /// The series a pointer position names inside `category` (CH-04).
    ///
    /// Grouped mode divides the category slot into one strip per series. Stacked mode
    /// walks the stack with the same cumulative arithmetic the painter uses, so the
    /// hover names the segment the pointer is actually over instead of always series 0
    /// (CH-007).
    fn series_at(&self, pos: Point, plot_area: Rect, category: usize) -> usize {
        let series_count = self.series.len();
        if series_count <= 1 {
            return 0;
        }
        let categories = self.category_count().max(1);
        if self.grouping == BarGrouping::Stacked {
            let (y_min, y_max) = self.resolve_y_range();
            let growth = f64::from(self.growth_progress());
            let (mut positive, mut negative) = (0.0f64, 0.0f64);
            for series_index in 0..self.series.len() {
                if !self.series[series_index].visible {
                    continue;
                }
                let Some(value) = self.rendered_series_value(series_index, category) else {
                    continue;
                };
                let start = if value >= 0.0 { positive } else { negative };
                let end = start + value * growth;
                let hit = match self.orientation {
                    BarOrientation::Vertical => {
                        let top = self.value_pixel(end.max(start), y_min, y_max, plot_area);
                        let bottom = self.value_pixel(end.min(start), y_min, y_max, plot_area);
                        pos.y >= top && pos.y <= bottom
                    }
                    BarOrientation::Horizontal => {
                        let x0 = self.horizontal_value_pixel(start, y_min, y_max, plot_area);
                        let x1 = self.horizontal_value_pixel(end, y_min, y_max, plot_area);
                        pos.x >= x0.min(x1) && pos.x <= x0.max(x1)
                    }
                };
                if hit {
                    return series_index;
                }
                if value >= 0.0 {
                    positive = end;
                } else {
                    negative = end;
                }
            }
            return 0;
        }
        let fraction = match self.orientation {
            BarOrientation::Vertical => {
                let slot = (plot_area.width as f32 / categories as f32).max(1.0);
                let slot_index =
                    if self.category_reversed { categories - 1 - category } else { category };
                let start = plot_area.x as f32 + slot * slot_index as f32;
                ((pos.x as f32 - start) / slot).clamp(0.0, 0.999)
            }
            BarOrientation::Horizontal => {
                let slot = (plot_area.height as f32 / categories as f32).max(1.0);
                let slot_index =
                    if self.category_reversed { categories - 1 - category } else { category };
                let start = plot_area.y as f32 + slot * slot_index as f32;
                ((pos.y as f32 - start) / slot).clamp(0.0, 0.999)
            }
        };
        ((fraction * series_count as f32) as usize).min(series_count - 1)
    }

    /// The colour of series `index`.
    fn series_color(&self, index: usize) -> Color {
        match self.series.get(index).and_then(|series| series.color) {
            Some(color) => color,
            None if index == 0 => self.bar_color,
            None => {
                const PALETTE: [Color; 5] = [
                    Color::rgb(219, 68, 55),
                    Color::rgb(244, 180, 0),
                    Color::rgb(15, 157, 88),
                    Color::rgb(171, 71, 188),
                    Color::rgb(0, 172, 193),
                ];
                PALETTE[(index - 1) % PALETTE.len()]
            }
        }
    }

    /// Sets the bars to display. Clears any previous bars.
    ///
    /// A bar whose value is non-finite cannot be mapped to a height, so it is dropped rather than
    /// drawn at a fabricated position (see `is_finite_sample`).
    pub fn set_bars(&mut self, entries: Vec<BarEntry>) {
        let next: Vec<BarEntry> = entries.into_iter().filter(|bar| bar.value.is_finite()).collect();
        if self.animate_value_changes && self.bar_shape_matches(&next) {
            let from: Vec<f64> =
                (0..self.bars.len()).filter_map(|index| self.rendered_bar_value(index)).collect();
            self.bars = next;
            let unchanged = from.iter().zip(&self.bars).all(|(start, bar)| *start == bar.value);
            if unchanged {
                self.clear_value_transition();
            } else {
                self.value_from_bars = from;
                self.value_from_series.clear();
                self.start_value_transition();
            }
        } else {
            self.clear_value_transition();
            self.bars = next;
            self.restart_growth();
        }
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.revalidate_hover();
        self.base.request_redraw();
    }

    /// Adds a single bar entry to the chart.
    ///
    /// A non-finite value is refused; see [`Self::set_bars`].
    pub fn add_bar(&mut self, entry: BarEntry) {
        if !entry.value.is_finite() {
            log::warn!(
                "[bar_chart] ignoring the bar '{}' with non-finite value {}",
                entry.label,
                entry.value
            );
            return;
        }
        self.clear_value_transition();
        self.bars.push(entry);
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.base.request_redraw();
    }

    /// Removes the bar at the given index.
    /// Returns `true` if the bar was removed, `false` if the index was out of bounds.
    pub fn remove_bar(&mut self, index: usize) -> bool {
        if index < self.bars.len() {
            self.clear_value_transition();
            self.bars.remove(index);
            // The hover names a category; a shorter chart may not have it any more. The paint
            // maps the index through `categories - 1 - index`, which underflows in reverse mode.
            self.revalidate_hover();
            self.data_revision = self.data_revision.wrapping_add(1);
            self.data_changed.emit(());
            self.base.request_redraw();
            true
        } else {
            false
        }
    }

    /// Removes all bars from the chart.
    pub fn clear_bars(&mut self) {
        self.clear_value_transition();
        self.bars.clear();
        // A cleared chart has no category under the pointer; leaving the hover armed made the
        // overlay read a slot that no longer exists.
        self.revalidate_hover();
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.base.request_redraw();
    }

    /// Appends one named series, returning its index.
    ///
    /// The incremental counterpart of [`Self::set_series`]: it keeps the existing category
    /// labels and every other series, so a live feed can add a feed without rebuilding the
    /// whole multi-series snapshot. A non-finite value keeps its category slot and draws no bar,
    /// exactly as [`Self::set_series`] stores it, so appending cannot shift a category.
    pub fn add_series(&mut self, series: BarSeries) -> usize {
        self.clear_value_transition();
        self.series.push(series);
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.revalidate_hover();
        self.sync_legend();
        self.base.request_redraw();
        self.series.len() - 1
    }

    /// Removes the series at `index`.
    ///
    /// Returns `true` if it existed. The category labels are left untouched: they describe the
    /// shared category axis, not any one series.
    pub fn remove_series(&mut self, index: usize) -> bool {
        if index >= self.series.len() {
            return false;
        }
        self.clear_value_transition();
        self.series.remove(index);
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.revalidate_hover();
        self.sync_legend();
        self.base.request_redraw();
        true
    }

    /// Replaces one category value in series `series_index`.
    ///
    /// The multi-series counterpart of [`Self::set_bar_data`]. Returns `false` when either
    /// index is out of bounds or `value` is non-finite.
    pub fn update_bar(&mut self, series_index: usize, category: usize, value: f64) -> bool {
        if !value.is_finite() {
            log::warn!(
                "[bar_chart] ignoring the non-finite value {value} for series {series_index} "
            );
            return false;
        }
        let Some(series) = self.series.get_mut(series_index) else {
            return false;
        };
        let Some(slot) = series.values.get_mut(category) else {
            return false;
        };
        *slot = value;
        self.clear_value_transition();
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.revalidate_hover();
        self.base.request_redraw();
        true
    }

    /// Replaces the value of the single-series bar at `index`.
    ///
    /// The in-place counterpart of [`Self::add_bar`] / [`Self::remove_bar`]. Returns `false`
    /// when the index is out of bounds or `value` is non-finite.
    pub fn set_bar_data(&mut self, index: usize, value: f64) -> bool {
        if !value.is_finite() {
            log::warn!("[bar_chart] ignoring the non-finite value {value} for bar {index}");
            return false;
        }
        let Some(bar) = self.bars.get_mut(index) else {
            return false;
        };
        bar.value = value;
        self.clear_value_transition();
        self.data_revision = self.data_revision.wrapping_add(1);
        self.data_changed.emit(());
        self.revalidate_hover();
        self.base.request_redraw();
        true
    }

    /// Returns the number of bars.
    pub fn bar_count(&self) -> usize {
        self.bars.len()
    }

    /// Returns a reference to the current bar entries.
    pub fn bars(&self) -> &[BarEntry] {
        &self.bars
    }

    /// Writes the chart as a standalone SVG file at `path`.
    ///
    /// # Why this exists
    ///
    /// The chart family has two layers: this control, which paints through a
    /// [`RenderContext`], and the engine renderers in `chart_widgets::charts`, which paint through
    /// a [`ChartContext`]] and therefore need no
    /// window at all. The engine layer's export entry point
    /// ([`render_chart_to_svg_file`](crate::engine::svg::render_chart_to_svg_file))
    /// is what turns it into a file, and this method is the control-side door to it: a host that has
    /// a live chart can write the same picture to disk without rendering the window (CH2-06).
    ///
    /// The control's own mapping is used rather than the values cast to a line: the engine renders
    /// bars, and each series' colour and per-bar label are carried over so the file matches the
    /// control. A chart with no data still writes a valid document with empty axes.
    #[cfg(widgets_unstripped)]
    pub fn export_svg(&self, path: &str) -> Result<(), std::io::Error> {
        use crate::engine::svg::render_chart_to_svg_file;
        use crate::engine::types::ChartType as EngineChartType;

        let mut engine = EngineChartType::Bar.create_chart();
        for series in self.export_series() {
            engine.add_series(series);
        }

        let geometry = self.base.geometry();
        let rect = Rect::new(0, 0, geometry.width.max(1), geometry.height.max(1));
        render_chart_to_svg_file(engine.as_ref(), rect, path)
    }

    /// The engine series this control exports, carrying each bar's category label.
    ///
    /// The label of a bar is its category label: in multi-series mode there is no per-bar
    /// [`BarEntry`] list to read it from (`self.bars` is empty there), so the shared
    /// `category_labels` is the only source that can satisfy `export_svg`'s promise that the
    /// per-bar labels are carried over. A non-finite slot is skipped because it draws no bar.
    #[cfg(widgets_unstripped)]
    fn export_series(&self) -> Vec<crate::engine::types::ChartSeries> {
        use crate::engine::types::{ChartSeries, DataPoint};

        if self.series.is_empty() {
            return vec![ChartSeries {
                name: String::new(),
                data: self
                    .bars
                    .iter()
                    .enumerate()
                    .map(|(index, bar)| DataPoint {
                        x: index as f64,
                        y: bar.value,
                        label: Some(bar.label.clone()),
                    })
                    .collect(),
                color: self.bar_color,
                visible: true,
            }];
        }
        self.series
            .iter()
            .enumerate()
            .map(|(index, entry)| ChartSeries {
                name: entry.name.clone(),
                data: entry
                    .values
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.is_finite())
                    .map(|(position, value)| DataPoint {
                        x: position as f64,
                        y: *value,
                        label: self.category_labels.get(position).cloned(),
                    })
                    .collect(),
                color: self.series_color(index),
                visible: entry.visible,
            })
            .collect()
    }

    /// Sets the default bar color for all bars (used when BarEntry.color is None).
    pub fn set_bar_color(&mut self, color: Color) {
        if self.bar_color == color {
            return;
        }
        self.bar_color = color;
        self.sync_legend();
        self.base.request_redraw();
    }

    /// Returns the current default bar color.
    pub fn bar_color(&self) -> Color {
        self.bar_color
    }

    /// Sets the spacing between bars as a fraction of the bar slot width.
    pub fn set_bar_spacing(&mut self, spacing: f32) {
        let spacing = spacing.clamp(0.0, 0.8);
        if self.bar_spacing == spacing {
            return;
        }
        self.bar_spacing = spacing;
        self.base.request_redraw();
    }

    /// Returns the current bar spacing fraction.
    pub fn bar_spacing(&self) -> f32 {
        self.bar_spacing
    }

    /// Enables or disables showing value labels on top of bars.
    pub fn set_show_values(&mut self, show: bool) {
        if self.show_values == show {
            return;
        }
        self.show_values = show;
        self.base.request_redraw();
    }

    /// Returns whether value labels are shown on top of bars.
    pub fn show_values(&self) -> bool {
        self.show_values
    }

    /// Enables or disables grid lines.
    pub fn set_show_grid(&mut self, show: bool) {
        if self.show_grid == show {
            return;
        }
        self.show_grid = show;
        self.base.request_redraw();
    }

    /// Returns whether grid lines are shown.
    pub fn show_grid(&self) -> bool {
        self.show_grid
    }

    /// Sets manual min/max value range. Pass `None` for auto-compute.
    pub fn set_value_range(&mut self, min: Option<f64>, max: Option<f64>) {
        if self.min_value == min && self.max_value == max {
            return;
        }
        self.min_value = min;
        self.max_value = max;
        self.base.request_redraw();
    }

    /// Returns the configured value minimum (if manually set).
    pub fn min_value(&self) -> Option<f64> {
        self.min_value
    }

    /// Returns the configured value maximum (if manually set).
    pub fn max_value(&self) -> Option<f64> {
        self.max_value
    }

    /// The plot rectangle the last paint drew into, or `None` before the first paint.
    ///
    /// A companion that maps a value to a pixel must invert the same rectangle the chart
    /// used; recomputing the margins elsewhere would drift from the engine's layout.
    pub fn last_plot_area(&self) -> Option<Rect> {
        self.last_plot_area
    }

    /// The value-axis range the current paint maps bars into, or `None` when the chart has
    /// no categories to derive one from.
    pub fn value_range(&self) -> Option<(f64, f64)> {
        if self.min_value.is_some() && self.max_value.is_some() {
            return Some(self.resolve_y_range());
        }
        if self.category_count() == 0 {
            return None;
        }
        Some(self.resolve_y_range())
    }

    /// The category-index interval the current paint lays slots out over.
    ///
    /// The bounds carry half-slot margins, so an integer index maps to the centre of its
    /// slot: index `i` has the fraction `(i + 0.5 - first) / (last - first)`. A reversed
    /// category axis yields the pair in descending axis order, which keeps the same
    /// fraction formula and reverses the pixels.
    pub fn category_index_range(&self) -> Option<(f64, f64)> {
        let categories = self.category_count();
        if categories == 0 {
            return None;
        }
        let (first, last) = self.category_window(categories);
        if last <= first {
            return None;
        }
        let low = first as f64 - 0.5;
        let high = last as f64 - 0.5;
        if self.category_reversed {
            Some((high, low))
        } else {
            Some((low, high))
        }
    }

    /// Resolves the Y range for the chart.
    fn resolve_y_range(&self) -> (f64, f64) {
        let (mut min, mut max) = match (self.min_value, self.max_value) {
            (Some(min), Some(max)) => (min, max),
            _ => {
                if self.category_count() == 0 {
                    return (0.0, 10.0);
                }
                let (low, high) = self.value_extent();
                (low.min(0.0), high)
            }
        };
        if !min.is_finite() || !max.is_finite() {
            return (0.0, 10.0);
        }
        if (max - min).abs() < f64::EPSILON {
            min = 0.0;
            max = max.max(1.0) + 1.0;
        }
        if self.min_value.is_none() || self.max_value.is_none() {
            let padding = (max - min) * 0.1;
            min -= padding;
            max += padding;
        }
        (min, max)
    }

    /// The lowest and highest drawn value, across the active data model.
    fn value_extent(&self) -> (f64, f64) {
        let revision = self.data_revision;
        if let Some((cached_revision, min, max)) = self.value_extent_cache.get() {
            if cached_revision == revision {
                return (min, max);
            }
        }
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        if self.series.is_empty() {
            for category in 0..self.bars.len() {
                if let Some(value) = self.rendered_bar_value(category) {
                    min = min.min(value);
                    max = max.max(value);
                }
            }
        } else if self.grouping == BarGrouping::Stacked {
            let categories = self.category_count();
            for category in 0..categories {
                let (mut positive, mut negative) = (0.0f64, 0.0f64);
                for series_index in 0..self.series.len() {
                    if !self.series[series_index].visible {
                        continue;
                    }
                    if let Some(value) = self.rendered_series_value(series_index, category) {
                        if value >= 0.0 {
                            positive += value;
                        } else {
                            negative += value;
                        }
                    }
                }
                min = min.min(negative);
                max = max.max(positive);
            }
        } else {
            for series_index in 0..self.series.len() {
                if !self.series[series_index].visible {
                    continue;
                }
                for category in 0..self.series[series_index].values.len() {
                    if let Some(value) = self.rendered_series_value(series_index, category) {
                        min = min.min(value);
                        max = max.max(value);
                    }
                }
            }
        }
        if !min.is_finite() || !max.is_finite() {
            (0.0, 10.0)
        } else {
            self.value_extent_cache.set(Some((revision, min, max)));
            (min, max)
        }
    }

    /// Plot area used when the `chart` feature is unavailable.
    ///
    /// `tablet` and `mobile` do not enable the shared chart engine, so they keep
    /// this compact margin calculation. It mirrors the engine's left margin (for
    /// Y labels) and bottom margin (for X categories) so a chart looks the same
    /// across profiles.
    #[cfg(not(feature = "charts"))]
    fn plot_area(&self) -> Rect {
        let rect = self.base.geometry();
        let margin_left = 50;
        let margin_right = 10;
        let margin_top = if self.show_values { 30 } else { 10 };
        let margin_bottom = if !self.bars.is_empty() { 30 } else { 10 };
        let x = rect.x + margin_left;
        let y = rect.y + margin_top;
        let w = (rect.width as i32 - margin_left - margin_right).max(10) as u32;
        let h = (rect.height as i32 - margin_top - margin_bottom).max(10) as u32;
        Rect::new(x, y, w, h)
    }
}

impl Widget for BarChart {
    fn capability_name(&self) -> Option<&'static str> {
        Some("bar_chart")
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

    fn size_hint(&self) -> Size {
        rust_widgets::core::Size::new(400, 300)
    }

    /// Advances the bar growth reveal and the value transition by `delta_ms`.
    fn tick(&mut self, delta_ms: u32) -> bool {
        let mut moving = false;
        if self.animate_bars {
            moving |= self.reveal.tick(delta_ms);
        }
        if self.animate_value_changes {
            moving |= self.value_transition.tick(delta_ms);
            if !self.value_transition.is_moving() {
                self.value_from_bars.clear();
                self.value_from_series.clear();
            }
        }
        moving
    }

    /// Whether either animation still owes frames.
    fn is_animating(&self) -> bool {
        (self.animate_bars && self.reveal.is_moving())
            || (self.animate_value_changes && self.value_transition.is_moving())
    }

    /// Resolves a published event name to the signal this chart actually emits.
    ///
    /// The capability publishes all three names with a `UInt` payload, and the
    /// control carries the category index as a `usize`, so the conversion is the
    /// widening that keeps the subscriber's number identical to the emitted one.
    /// Without these arms the names would validate in `connect_event` and then
    /// never reach a signal.
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "bar_clicked" => Some(EventSignalRef::mapped("bar_clicked", &self.bar_clicked, |v| {
                CapabilityValue::UInt(*v as u64)
            })),
            "bar_hovered" => Some(EventSignalRef::mapped("bar_hovered", &self.bar_hovered, |v| {
                CapabilityValue::UInt(*v as u64)
            })),
            "bar_unhovered" => {
                Some(EventSignalRef::mapped("bar_unhovered", &self.bar_unhovered, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "bar_clicked_with_series" => Some(EventSignalRef::mapped(
                "bar_clicked_with_series",
                &self.bar_clicked_with_series,
                |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ]))
                },
            )),
            "bar_hovered_with_series" => Some(EventSignalRef::mapped(
                "bar_hovered_with_series",
                &self.bar_hovered_with_series,
                |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ]))
                },
            )),
            "bar_unhovered_with_series" => Some(EventSignalRef::mapped(
                "bar_unhovered_with_series",
                &self.bar_unhovered_with_series,
                |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ]))
                },
            )),
            "series_toggled" => {
                Some(EventSignalRef::mapped("series_toggled", &self.series_toggled, |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::Bool(v.1),
                    ]))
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

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

/// `BarChart`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, including
/// the `f32` → `f64` widening on read.
impl WidgetProperties for BarChart {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "bar_spacing" => Ok(CapabilityValue::Float(self.bar_spacing() as f64)),
            "title" => Ok(CapabilityValue::String(self.title().unwrap_or("").to_string())),
            "x_axis_label" => {
                Ok(CapabilityValue::String(self.x_axis_label().unwrap_or("").to_string()))
            }
            "y_axis_label" => {
                Ok(CapabilityValue::String(self.y_axis_label().unwrap_or("").to_string()))
            }
            "show_grid" => Ok(CapabilityValue::Bool(self.show_grid())),
            "show_values" => Ok(CapabilityValue::Bool(self.show_values())),
            "show_legend" => Ok(CapabilityValue::Bool(self.show_legend())),
            "show_tooltip" => Ok(CapabilityValue::Bool(self.show_tooltip())),
            "zoom_enabled" => Ok(CapabilityValue::Bool(self.is_zoom_enabled())),
            "bar_color" => Ok(CapabilityValue::Color(self.bar_color())),
            "series_count" => Ok(CapabilityValue::UInt(self.series.len() as u64)),
            "data_table_attached" => Ok(CapabilityValue::Bool(self.is_chart_data_table_attached())),
            "zoom_strip_attached" => Ok(CapabilityValue::Bool(self.is_zoom_strip_attached())),
            "axis_picker_attached" => Ok(CapabilityValue::Bool(self.is_axis_picker_attached())),
            "tooltip_attached" => Ok(CapabilityValue::Bool(self.is_tooltip_attached())),
            // RW-67: the single-series bar values. Multi-series data has per-series labels and
            // cannot be reconstructed from one flat list, so it is not carried here.
            "data" => Ok(CapabilityValue::Tuple(
                self.bars().iter().map(|bar| CapabilityValue::Float(bar.value)).collect(),
            )),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "bar_spacing" => {
                self.set_bar_spacing(expect_f32(value)?);
                Ok(())
            }
            "title" => {
                let CapabilityValue::String(title) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_title(title);
                Ok(())
            }
            "x_axis_label" => {
                let CapabilityValue::String(label) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_x_axis_label(label);
                Ok(())
            }
            "y_axis_label" => {
                let CapabilityValue::String(label) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_y_axis_label(label);
                Ok(())
            }
            "show_grid" => {
                let CapabilityValue::Bool(show) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_show_grid(show);
                Ok(())
            }
            "show_values" => {
                let CapabilityValue::Bool(show) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_show_values(show);
                Ok(())
            }
            "show_legend" => {
                let CapabilityValue::Bool(show) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_show_legend(show);
                Ok(())
            }
            "show_tooltip" => {
                let CapabilityValue::Bool(show) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_show_tooltip(show);
                Ok(())
            }
            "zoom_enabled" => {
                let CapabilityValue::Bool(enabled) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_zoom_enabled(enabled);
                Ok(())
            }
            "bar_color" => {
                let CapabilityValue::Color(color) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_bar_color(color);
                Ok(())
            }
            "series_count"
            | "data_table_attached"
            | "zoom_strip_attached"
            | "axis_picker_attached"
            | "tooltip_attached" => Err(CapabilityAccessError::ReadOnlyProperty),
            "data" => {
                let values = rust_widgets::widget::capability::coercion::expect_number_list(value)?;
                // Preserve the labels already at each position: this carrier owns the values, not
                // the category names, and dropping them would make a value-only write relabel the
                // whole chart.
                let existing = self.bars();
                let entries = values
                    .into_iter()
                    .enumerate()
                    .map(|(index, value)| BarEntry {
                        label: existing.get(index).map(|bar| bar.label.clone()).unwrap_or_default(),
                        value,
                        color: None,
                    })
                    .collect();
                self.set_bars(entries);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "data",
            "bar_spacing",
            "title",
            "x_axis_label",
            "y_axis_label",
            "show_grid",
            "show_values",
            "show_legend",
            "show_tooltip",
            "zoom_enabled",
            "bar_color",
            "series_count",
            "data_table_attached",
            "zoom_strip_attached",
            "axis_picker_attached",
            "tooltip_attached",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl Draw for BarChart {
    fn draw(&mut self, context: &mut RenderContext) {
        // Drain shared writes the attached companions reported, so this frame paints them.
        self.poll_chart_data_table();
        self.poll_zoom_strip();
        self.poll_axis_picker();
        self.sync_legend();
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }

        let (y_min, y_max) = self.resolve_y_range();
        let is_enabled = self.base.is_enabled();
        // R-21: the disabled ink is derived from the active surface rather than pinned to
        // `#999999`, so a dark appearance does not get a light-grey chart on a dark ground.
        // `disabled_ink_on` is the crate's one disabled-ink rule; the surface is the palette
        // the chart chrome already derives from.
        let chart_surface = rust_widgets::style::palette_shared()
            .map(|colors| colors.background)
            .unwrap_or(Color::WHITE);
        let disabled_color = self.base.disabled_ink_on(axis_chrome().0, chart_surface);

        // ── Backdrop: axes, grid and tick labels ──
        //
        // With the `chart` feature this is the shared engine, so the widget and
        // the SVG chart renderer cannot drift apart. Without it (tablet/mobile)
        // a compact local preamble runs instead — see `draw_backdrop_without_engine`.
        #[cfg(feature = "charts")]
        let plot_area = {
            let widest_y_label = {
                let font = role_font(self.base.style(), 10.0);
                self.widest_y_label(context, y_min, y_max, rect.width, font)
            };
            let legend_items =
                if self.show_legend && self.legend.is_none() { self.series.len() } else { 0 };
            let layout =
                compute_cartesian_layout_measured(rect, true, true, legend_items, widest_y_label);
            let plot_area = plot_rect(&layout);
            let mut adapter = ChartContextAdapter::new(context);

            let axis_color = if is_enabled { axis_chrome().0 } else { disabled_color };
            let bottom = layout.plot_y() + layout.plot_h();
            adapter.draw_line(
                Point::new(layout.plot_x() as i32, layout.plot_y() as i32),
                Point::new(layout.plot_x() as i32, bottom as i32),
                1.0,
                axis_color,
            );
            adapter.draw_line(
                Point::new(layout.plot_x() as i32, bottom as i32),
                Point::new((layout.plot_x() + layout.plot_w()) as i32, bottom as i32),
                1.0,
                axis_color,
            );

            // `draw_y_ticks` emits the grid lines *and* their value labels, so the
            // tick density is no longer hard-coded in this widget.
            if self.value_axis.is_default() {
                draw_y_ticks(&mut adapter, &layout, y_min, y_max, 4, self.show_grid);
            } else {
                draw_y_ticks_configured(
                    &mut adapter,
                    &layout,
                    y_min,
                    y_max,
                    4,
                    self.value_axis,
                    self.show_grid,
                );
            }
            if self.show_legend && self.legend.is_none() {
                draw_legend_entries_iter(
                    &mut adapter,
                    &layout,
                    self.series
                        .iter()
                        .enumerate()
                        .filter(|(_, series)| !series.name.is_empty())
                        .map(|(index, series)| {
                            let color = self.series_color(index);
                            let color = if series.visible { color } else { color.with_alpha(70) };
                            (series.name.as_str(), color)
                        }),
                );
                let row_height = 18i32;
                let max_rows = ((layout.plot_h() / row_height as f32).floor() as usize).max(1);
                let max_items = max_rows.saturating_sub(1).max(1);
                let named = self.series.iter().filter(|series| !series.name.is_empty()).count();
                self.last_legend_area = Some(LegendArea {
                    x: layout.legend_x() as i32,
                    y: layout.legend_y() as i32,
                    row_height,
                    rows: max_items.min(named),
                });
            } else {
                self.last_legend_area = None;
            }
            plot_area
        };

        #[cfg(not(feature = "charts"))]
        let plot_area = self.draw_backdrop_without_engine(context, is_enabled, disabled_color);
        self.last_plot_area = Some(plot_area);

        // ── Title and axis titles (CH-07) ──
        if self.title.is_some() || self.x_axis_label.is_some() || self.y_axis_label.is_some() {
            let chrome = axis_chrome_color(0.85);
            let centred = rust_widgets::core::HorizontalAlignment::Center;
            if let Some(title) = self.title.as_deref() {
                let font = role_font(self.base.style(), 12.0).with_bold(true);
                context.draw_text_fitted_ellipsis(
                    Rect::new(rect.x, rect.y, rect.width, 16),
                    title,
                    &font,
                    chrome,
                    centred,
                );
            }
            if let Some(label) = self.x_axis_label.as_deref() {
                let font = role_font(self.base.style(), 10.0);
                context.draw_text_fitted_ellipsis(
                    Rect::new(
                        plot_area.x,
                        plot_area.y + plot_area.height as i32 + 14,
                        plot_area.width,
                        12,
                    ),
                    label,
                    &font,
                    chrome,
                    centred,
                );
            }
            if let Some(label) = self.y_axis_label.as_deref() {
                let font = role_font(self.base.style(), 10.0);
                context.draw_text_fitted_ellipsis(
                    Rect::new(rect.x + 2, rect.y + 16, rect.width.min(120), 12),
                    label,
                    &font,
                    chrome,
                    rust_widgets::core::HorizontalAlignment::Left,
                );
            }
        }

        // ── Attached standard legend ──
        //
        // Painted before either data path can return, so hiding every series (the state the
        // legend is used to recover from) cannot take the legend with it.
        if let Some(legend) = self.legend.as_mut() {
            if legend.is_visible() {
                legend.draw(context);
            }
        }

        // ── Bars ──
        if !self.series.is_empty() {
            self.draw_series_bars(context, plot_area, y_min, y_max, is_enabled);
            self.draw_hover_overlay(context, plot_area);
            if let Some(crosshair) = self.crosshair.as_mut() {
                crosshair.base_mut().set_geometry(plot_area);
                crosshair.draw(context);
            }
            let chart_rect = self.base.geometry();
            if let Some(tooltip) = self.chart_tooltip.as_mut() {
                tooltip.base_mut().set_geometry(chart_rect);
                if tooltip.is_visible() {
                    tooltip.draw(context);
                }
            }
            return;
        }
        if self.bars.is_empty() {
            return;
        }

        let plot_width = plot_area.width as f32;
        let n = self.bars.len();
        let (first_visible, last_visible) = self.category_window(n);
        let slots = (last_visible - first_visible).max(1);
        let total_slots = slots as f32;
        let spacing_pixels = (plot_width * self.bar_spacing) / total_slots;
        let bar_slot_width = (plot_width - spacing_pixels * (total_slots + 1.0)) / total_slots;
        let bar_width = bar_slot_width.max(1.0);

        let baseline_y = plot_area.y + plot_area.height as i32;
        let growth = f64::from(self.growth_progress());

        // # Why the label's face and its line height are resolved once
        //
        // Both are properties of the control, not of a bar, yet they sat inside the per-bar loop: a
        // 40-bar chart resolved the theme font 40 times and measured `"M"` 40 times, per frame. The
        // label text itself still has to be formatted per bar (each bar shows its own value), but
        // the appearance it is drawn with does not.
        let label_font = role_font(self.base.style(), LABEL_FONT_SIZE);
        let label_line_height = context.measure_text("M", &label_font).height.max(1) as i32;
        // The category label's face is also a property of the control, not of a bar. It used
        // to be resolved (and `"M"` measured) inside the per-bar loop, which the value-label
        // path above had already been fixed to avoid.
        let category_font = role_font(self.base.style(), CATEGORY_FONT_SIZE);
        let category_line_height = context.measure_text("M", &category_font).height.max(1) as i32;
        // Reused across bars so a value label costs no heap allocation per frame.
        LABEL_SCRATCH.with(|cell| {
            let mut label = cell.borrow_mut();

            for (i, bar) in self.bars.iter().enumerate().take(last_visible).skip(first_visible) {
                let Some(value) = self.rendered_bar_value(i) else {
                    continue;
                };
                let slot_index = i - first_visible;
                let draw_index =
                    if self.category_reversed { slots - 1 - slot_index } else { slot_index };
                let bar_color = bar.color.unwrap_or(self.bar_color);
                let effective_color = if is_enabled { bar_color } else { disabled_color };

                let bar_x = plot_area.x
                    + (spacing_pixels * (draw_index as f32 + 1.0)
                        + bar_slot_width * draw_index as f32) as i32;
                let start = y_min;
                let end = start + (value - start) * growth;
                let bar_y = self.value_pixel(end.max(start), y_min, y_max, plot_area);
                let bottom = self.value_pixel(end.min(start), y_min, y_max, plot_area);
                let bar_height = (bottom - bar_y).max(0);

                if bar_height > 0 {
                    context.fill_rect(
                        Rect::new(bar_x, bar_y, bar_width as u32, bar_height as u32),
                        effective_color,
                    );
                }

                // ── Value label on top of the bar ──
                //
                // Placed as a **line box sitting above the bar**, not at `bar_y - 4`. The literal
                // gap had no relation to the label's own height, so a 10 px line began 4 px above
                // the bar's top with its glyph box still overlapping the bar, which the vertical
                // audit reads as PUSHED-DOWN. Building the box from the measured line height and
                // anchoring its bottom edge to the bar's top is what makes the gap actually four
                // pixels, and it scales with the label font.
                if self.show_values && is_enabled {
                    label.clear();
                    let _ = core::fmt::Write::write_fmt(&mut *label, format_args!("{:.1}", value));
                    let label_x = bar_x.max(plot_area.x) + (bar_width as i32 / 2).min(12);
                    let label_band = Rect {
                        x: label_x,
                        y: (bar_y - LABEL_GAP - label_line_height).max(plot_area.y),
                        width: bar_width as u32,
                        height: label_line_height as u32,
                    };
                    draw_label(context, &label, label_band, &label_font);
                }

                // ── Category label below the axis ──
                if is_enabled {
                    let label_x = bar_x.max(plot_area.x) + (bar_width as i32 / 2).min(12);
                    // Same treatment, anchored below the baseline: the line box starts where the
                    // axis label row starts, so the gap under the axis is `LABEL_ROW_TOP`, not a
                    // second hand-tuned offset that happened to equal it.
                    let label_band = Rect {
                        x: label_x,
                        y: baseline_y + LABEL_ROW_TOP,
                        width: (plot_area.width as i32 - (label_x - plot_area.x)).max(0) as u32,
                        height: category_line_height as u32,
                    };
                    draw_label(context, &bar.label, label_band, &category_font);
                }
            }
        });
        self.draw_hover_overlay(context, plot_area);
        if let Some(crosshair) = self.crosshair.as_mut() {
            crosshair.base_mut().set_geometry(plot_area);
            crosshair.draw(context);
        }
        let chart_rect = self.base.geometry();
        if let Some(tooltip) = self.chart_tooltip.as_mut() {
            tooltip.base_mut().set_geometry(chart_rect);
            if tooltip.is_visible() {
                tooltip.draw(context);
            }
        }
    }
}

impl BarChart {
    /// Draws the multi-series bars in the configured orientation and grouping.
    fn draw_series_bars(
        &self,
        context: &mut RenderContext,
        plot_area: Rect,
        y_min: f64,
        y_max: f64,
        is_enabled: bool,
    ) {
        let categories = self.category_count();
        if categories == 0 || self.series.is_empty() {
            return;
        }
        let chart_surface = rust_widgets::style::palette_shared()
            .map(|colors| colors.background)
            .unwrap_or(Color::WHITE);
        let disabled = self.base.disabled_ink_on(axis_chrome().0, chart_surface);
        let growth = f64::from(self.growth_progress());
        let font = role_font(self.base.style(), CATEGORY_FONT_SIZE);
        let line_height = context.measure_text("M", &font).height.max(1) as i32;
        let series_count = self.series.iter().filter(|series| series.visible).count().max(1);

        match self.orientation {
            BarOrientation::Vertical => {
                let (first, last) = self.category_window(categories);
                let visible = (last - first).max(1);
                let slot = (plot_area.width as f32 / visible as f32).max(1.0);
                let baseline = plot_area.y + plot_area.height as i32;
                for category in first..last {
                    let ordinal = category - first;
                    let slot_index =
                        if self.category_reversed { visible - 1 - ordinal } else { ordinal };
                    let slot_x = plot_area.x + (slot * slot_index as f32) as i32;
                    let (mut positive, mut negative) = (0.0f64, 0.0f64);
                    let mut visible_index = 0usize;
                    for series_index in 0..self.series.len() {
                        if !self.series[series_index].visible {
                            continue;
                        }
                        let Some(value) = self.rendered_series_value(series_index, category) else {
                            continue;
                        };
                        let color =
                            if is_enabled { self.series_color(series_index) } else { disabled };
                        let (x, bar_width) = match self.grouping {
                            BarGrouping::Grouped => {
                                let width = (slot / series_count as f32).max(1.0);
                                (slot_x as f32 + width * visible_index as f32, width - 1.0)
                            }
                            BarGrouping::Stacked => (slot_x as f32, (slot - 2.0).max(1.0)),
                        };
                        let start = match self.grouping {
                            BarGrouping::Grouped => y_min,
                            BarGrouping::Stacked if value >= 0.0 => positive,
                            BarGrouping::Stacked => negative,
                        };
                        let end = start + value * growth;
                        let top = self.value_pixel(end.max(start), y_min, y_max, plot_area);
                        let bottom = self.value_pixel(end.min(start), y_min, y_max, plot_area);
                        let height = (bottom - top).max(1) as u32;
                        if is_enabled {
                            context.fill_rect(
                                Rect::new(x as i32, top, bar_width.max(1.0) as u32, height),
                                color,
                            );
                        }
                        if value >= 0.0 {
                            positive = end;
                        } else {
                            negative = end;
                        }
                        visible_index += 1;
                    }
                    if let Some(label) = self.category_labels.get(category) {
                        let band = Rect::new(
                            slot_x,
                            baseline + LABEL_ROW_TOP,
                            slot.max(1.0) as u32,
                            line_height as u32,
                        );
                        draw_label(context, label, band, &font);
                    }
                }
            }
            BarOrientation::Horizontal => {
                let (first, last) = self.category_window(categories);
                let visible = (last - first).max(1);
                let slot = (plot_area.height as f32 / visible as f32).max(1.0);
                for category in first..last {
                    let ordinal = category - first;
                    let slot_index =
                        if self.category_reversed { visible - 1 - ordinal } else { ordinal };
                    let slot_y = plot_area.y + (slot * slot_index as f32) as i32;
                    let (mut positive, mut negative) = (0.0f64, 0.0f64);
                    let mut visible_index = 0usize;
                    for series_index in 0..self.series.len() {
                        if !self.series[series_index].visible {
                            continue;
                        }
                        let Some(value) = self.rendered_series_value(series_index, category) else {
                            continue;
                        };
                        let color =
                            if is_enabled { self.series_color(series_index) } else { disabled };
                        let (y, bar_height) = match self.grouping {
                            BarGrouping::Grouped => {
                                let height = (slot / series_count as f32).max(1.0);
                                (slot_y as f32 + height * visible_index as f32, height - 1.0)
                            }
                            BarGrouping::Stacked => (slot_y as f32, (slot - 2.0).max(1.0)),
                        };
                        let start = match self.grouping {
                            BarGrouping::Grouped => 0.0,
                            BarGrouping::Stacked if value >= 0.0 => positive,
                            BarGrouping::Stacked => negative,
                        };
                        let end = start + value * growth;
                        let x0 = self.horizontal_value_pixel(start, y_min, y_max, plot_area);
                        let x1 = self.horizontal_value_pixel(end, y_min, y_max, plot_area);
                        let left = x0.min(x1);
                        let width = (x0 - x1).unsigned_abs().max(1);
                        if is_enabled {
                            context.fill_rect(
                                Rect::new(left, y as i32, width, bar_height.max(1.0) as u32),
                                color,
                            );
                        }
                        if value >= 0.0 {
                            positive = end;
                        } else {
                            negative = end;
                        }
                        visible_index += 1;
                    }
                    if let Some(label) = self.category_labels.get(category) {
                        let band = Rect::new(
                            plot_area.x.saturating_sub(60),
                            slot_y,
                            58,
                            line_height as u32,
                        );
                        draw_label(context, label, band, &font);
                    }
                }
            }
        }
    }

    /// The y pixel for a value in a vertical plot.
    fn value_pixel(&self, value: f64, y_min: f64, y_max: f64, plot_area: Rect) -> i32 {
        let fraction = self.value_axis.fraction(value, y_min, y_max);
        plot_area.y + (plot_area.height as f64 * (1.0 - fraction)) as i32
    }

    /// The x pixel for a value in a horizontal plot.
    fn horizontal_value_pixel(&self, value: f64, y_min: f64, y_max: f64, plot_area: Rect) -> i32 {
        // The same mapping the vertical plot uses: it subtracts the axis minimum and honours
        // `AxisScale`/`reversed`. Dividing by the span alone pinned every bar toward the left
        // edge and drew the value axis origin away from the tick labels.
        let fraction = self.value_axis.fraction(value, y_min, y_max);
        plot_area.x + (plot_area.width as f64 * fraction) as i32
    }

    /// The category slot the hover highlight covers, in plot coordinates.
    ///
    /// The band must use the same window arithmetic as the bar painter (`category_window`,
    /// `index - first`, the reversed slot flip), otherwise a zoomed chart highlights a slot
    /// beside the bar it names.
    fn hover_band(&self, index: usize, plot_area: Rect) -> Option<Rect> {
        let categories = self.category_count();
        if categories == 0 || index >= categories {
            return None;
        }
        let (first, last) = self.category_window(categories);
        let visible = (last - first).max(1);
        if index < first || index >= last {
            // The window no longer paints this category, so there is nothing to highlight.
            return None;
        }
        let slot = match self.orientation {
            BarOrientation::Vertical => plot_area.width as f32 / visible as f32,
            BarOrientation::Horizontal => plot_area.height as f32 / visible as f32,
        };
        let ordinal = index - first;
        let slot_index = if self.category_reversed { visible - 1 - ordinal } else { ordinal };
        Some(match self.orientation {
            BarOrientation::Vertical => Rect::new(
                plot_area.x + (slot * slot_index as f32) as i32,
                plot_area.y,
                slot.max(1.0) as u32,
                plot_area.height,
            ),
            BarOrientation::Horizontal => Rect::new(
                plot_area.x,
                plot_area.y + (slot * slot_index as f32) as i32,
                plot_area.width,
                slot.max(1.0) as u32,
            ),
        })
    }

    /// Paints the hover highlight and, when enabled, its tooltip.
    fn draw_hover_overlay(&self, context: &mut RenderContext, plot_area: Rect) {
        let Some(index) = self.hovered else {
            return;
        };
        let Some(band) = self.hover_band(index, plot_area) else {
            return;
        };
        let highlight = axis_chrome_color(0.10);
        context.fill_rect(band, highlight);
        if !self.show_tooltip || self.chart_tooltip.is_some() {
            return;
        }
        let font = role_font(self.base.style(), 10.0);
        let surface = self.base.style().background_color.unwrap_or_else(|| axis_chrome_color(0.96));
        let ink = surface.contrast_color();
        let revision = self.data_revision;
        let dpi_bits = context.dpi_scale().to_bits();
        let mut cache = self.hover_readout.borrow_mut();
        // The whole face and the device scale enter the key: `measure_text` scales by DPI, and a
        // family change moves the advance at the same size (W7-10).
        let fresh = matches!(
            cache.as_ref(),
            Some((cached_index, cached_revision, cached_font, cached_dpi, _, _))
                if *cached_index == index
                    && *cached_revision == revision
                    && *cached_font == font
                    && *cached_dpi == dpi_bits
        );
        if !fresh {
            let category_label = self
                .category_labels
                .get(index)
                .cloned()
                .or_else(|| self.bars.get(index).map(|bar| bar.label.clone()))
                .unwrap_or_else(|| index.to_string());
            // Multi-series charts show one line per series, each in its series colour (CH-03); a
            // single-series chart keeps the historical one-line label.
            let mut lines: Vec<(String, Color)> = Vec::new();
            if self.series.is_empty() {
                lines.push((category_label, ink));
            } else {
                lines.push((category_label, ink));
                for (series_index, series) in self.series.iter().enumerate() {
                    if !series.visible {
                        continue;
                    }
                    // A non-finite slot draws no bar, so it must not claim a reading in the
                    // read-out either.
                    let Some(value) = series.values.get(index).copied().filter(|v| v.is_finite())
                    else {
                        continue;
                    };
                    let name = if series.name.is_empty() {
                        std::format!("Series {}", series_index + 1)
                    } else {
                        series.name.clone()
                    };
                    lines.push((std::format!("{name}: {value}"), self.series_color(series_index)));
                }
            }
            // The widest line is part of the layout, so it is measured once with the text it
            // describes instead of on every repaint of an unchanged hover.
            let widest = lines
                .iter()
                .map(|(line, _)| context.measure_text(line, &font).width as i32)
                .max()
                .unwrap_or(0);
            *cache = Some((index, revision, font.clone(), dpi_bits, lines, widest));
        }
        let Some((_, _, _, _, lines, widest)) = cache.as_ref() else {
            return;
        };
        let line_height = context.measure_text("0", &font).height.max(1) as i32 + 2;
        let width = *widest + 8;
        let height = line_height * lines.len() as i32 + 8;
        let mut x = band.x + 6;
        let mut y = band.y + 6;
        if x + width > plot_area.x + plot_area.width as i32 {
            x = (plot_area.x + plot_area.width as i32 - width).max(plot_area.x);
        }
        if y + height > plot_area.y + plot_area.height as i32 {
            y = (plot_area.y + plot_area.height as i32 - height).max(plot_area.y);
        }
        let box_rect = Rect::new(x, y, width.max(1) as u32, height.max(1) as u32);
        context.fill_rect(box_rect, surface);
        context.draw_rect(box_rect, ink.with_alpha_f32(0.35));
        for (line_index, (line, color)) in lines.iter().enumerate() {
            let line_rect = Rect::new(
                box_rect.x + 4,
                box_rect.y + 4 + line_index as i32 * line_height,
                box_rect.width.saturating_sub(8),
                line_height.max(1) as u32,
            );
            context.draw_text_fitted_ellipsis(
                line_rect,
                line,
                &font,
                *color,
                HorizontalAlignment::Left,
            );
        }
    }

    /// Maps a pointer position to the category slot under it.
    fn category_at(&self, pos: Point, plot_area: Rect) -> Option<usize> {
        let categories = self.category_count();
        if categories == 0 || !plot_area.contains_point(pos) {
            return None;
        }
        let (first, last) = self.category_window(categories);
        let visible = (last - first).max(1);
        let offset = match self.orientation {
            BarOrientation::Vertical => {
                let slot = (plot_area.width as f32 / visible as f32).max(1.0);
                ((pos.x - plot_area.x) as f32 / slot) as usize
            }
            BarOrientation::Horizontal => {
                let slot = (plot_area.height as f32 / visible as f32).max(1.0);
                ((pos.y - plot_area.y) as f32 / slot) as usize
            }
        };
        if offset >= visible {
            return None;
        }
        let relative = if self.category_reversed { visible - 1 - offset } else { offset };
        Some(first + relative)
    }
}

/// Draws a single-line label with the chart's shared styling.
///
/// The colour is derived from the active surface rather than written as `DARK_GRAY`:
/// that literal is a *light* chart's ink, so on the dark appearance the value labels
/// above the bars and the category labels below the axis rendered at **1.8:1** against
/// their own background — present in the pixel census, unreadable to a person. The
/// series colours are unchanged; only the framing text moves (rule #108 ③).
fn draw_label(context: &mut RenderContext, text: &str, band: Rect, font: &Font) {
    // Fitted to the band, so a long category name cannot run into the bar beside it — the
    // caller already knows each label's column, which is why the band is passed rather than a
    // point.
    context.draw_text_fitted_ellipsis(
        band,
        text,
        font,
        axis_chrome_color(0.70),
        HorizontalAlignment::Center,
    );
}

/// Fallback backdrop for builds without the `chart` feature (tablet/mobile).
///
/// Kept intentionally minimal and structurally identical to what the shared
/// engine produces: same axes, same grid spacing, so a chart is recognisable
/// across profiles rather than looking like a different widget.
#[cfg(not(feature = "charts"))]
impl BarChart {
    fn draw_backdrop_without_engine(
        &self,
        context: &mut RenderContext,
        is_enabled: bool,
        disabled_color: Color,
    ) -> Rect {
        let plot_area = self.plot_area();
        let (axis_color, _, grid_color) = axis_chrome();
        let axis_color = if is_enabled { axis_color } else { disabled_color };
        let bottom = plot_area.y + plot_area.height as i32;

        context.draw_line_stroke(
            Point::new(plot_area.x, plot_area.y),
            Point::new(plot_area.x, bottom),
            axis_color,
            1,
        );
        context.draw_line_stroke(
            Point::new(plot_area.x, bottom),
            Point::new(plot_area.x + plot_area.width as i32, bottom),
            axis_color,
            1,
        );

        if self.show_grid {
            let grid_color = if is_enabled { grid_color } else { disabled_color };
            for tick in 0..=4 {
                let t = tick as f64 / 4.0;
                let gy = plot_area.y + (plot_area.height as f64 * (1.0 - t)) as i32;
                context.draw_line_aa(
                    Point::new(plot_area.x + 1, gy),
                    Point::new(plot_area.x + plot_area.width as i32 - 1, gy),
                    grid_color,
                );
            }
        }

        plot_area
    }
}

impl BarChart {
    /// Reports a hover entering a bar.
    ///
    /// The pair signal is the source: it carries both dimensions of the fact. The
    /// single-index spelling is the backward-compatible projection of the same transition,
    /// emitting the pair's category component, so there is one emission path rather than two
    /// that can drift (principle #101).
    fn emit_bar_hovered(&mut self, series: usize, category: usize) {
        self.bar_hovered_with_series.emit((series, category));
        self.bar_hovered.emit(category);
    }

    /// Reports the pointer leaving a bar, through the same single path as `emit_bar_hovered`.
    fn emit_bar_unhovered(&mut self, series: usize, category: usize) {
        self.bar_unhovered_with_series.emit((series, category));
        self.bar_unhovered.emit(category);
    }

    /// Reports a click, through the same single path as the hover pair.
    fn emit_bar_clicked(&mut self, series: usize, category: usize) {
        self.bar_clicked_with_series.emit((series, category));
        self.bar_clicked.emit(category);
    }
}

impl EventHandler for BarChart {
    fn handle_event(&mut self, event: &Event) {
        // Companion reports are shared writes, drained before routing so the frame that follows
        // the click already reflects them.
        self.poll_chart_data_table();
        self.poll_zoom_strip();
        self.poll_axis_picker();
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // A mounted legend owns its rectangle: forward the pointer there, apply the toggles its
        // `series_toggled` queued, and keep the chart's own hit path out of the same press.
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
        let plot_area = match self.last_plot_area {
            Some(area) => area,
            None => return,
        };
        match event {
            Event::MouseMove { pos } => {
                self.last_pointer = Some(*pos);
                // Drag panning: the window follows the pointer while the primary button is down
                // (CH-001). The span is preserved and the origin is clamped to the axis.
                if let Some((origin_x, origin_low)) = self.pan_origin {
                    let categories = self.category_count();
                    if categories > 0 {
                        let span = self
                            .view_categories
                            .map_or(categories as f64, |(low, high)| high - low);
                        let per_pixel = span / f64::from(plot_area.width.max(1));
                        let max_low = (categories as f64 - span).max(0.0);
                        let low = (origin_low - (pos.x - origin_x) as f64 * per_pixel)
                            .clamp(0.0, max_low);
                        self.view_categories = Some((low, low + span));
                        self.base.request_redraw();
                    }
                }
                let next = self.category_at(*pos, plot_area);
                if next != self.hovered {
                    if let Some(index) = self.hovered {
                        let series = self.series_at(*pos, plot_area, index);
                        self.emit_bar_unhovered(series, index);
                    }
                    self.hovered = next;
                    if let Some(index) = next {
                        let series = self.series_at(*pos, plot_area, index);
                        self.emit_bar_hovered(series, index);
                    }
                    self.base.request_redraw();
                }
                // Drive the attached crosshair from the hovered category (COMP-F01).
                let crosshair_point = self.hovered.map(|index| {
                    let value = if self.series.is_empty() {
                        self.bars.get(index).map(|bar| bar.value).unwrap_or(0.0)
                    } else {
                        self.series
                            .iter()
                            .filter_map(|series| series.values.get(index).copied())
                            .filter(|value| value.is_finite())
                            .fold(f64::NEG_INFINITY, f64::max)
                    };
                    let categories = self.category_count().max(1);
                    let (first, last) = self.category_window(categories);
                    let visible = (last - first).max(1);
                    let slot = plot_area.width as f32 / visible as f32;
                    let ordinal = index.saturating_sub(first);
                    (
                        Point::new(
                            plot_area.x + (slot * (ordinal as f32 + 0.5)) as i32,
                            plot_area.y + plot_area.height as i32 / 2,
                        ),
                        (index as f64, value),
                    )
                });
                if let Some(crosshair) = self.crosshair.as_mut() {
                    match crosshair_point {
                        Some((pixel, data)) => crosshair.show_at_data(pixel, data),
                        None => crosshair.hide(),
                    }
                }
                self.sync_chart_tooltip();
            }
            Event::MouseLeave { .. } => {
                if let Some(crosshair) = self.crosshair.as_mut() {
                    crosshair.hide();
                }
                if let Some(index) = self.hovered.take() {
                    let series = self.series_at(Point::new(0, 0), plot_area, index);
                    self.emit_bar_unhovered(series, index);
                    self.base.request_redraw();
                }
                self.sync_chart_tooltip();
            }
            Event::MousePress { pos, button, .. } if *button == 1 => {
                // A legend row is a visibility toggle; consume it before the bar hit path.
                if let Some(index) = self.legend_entry_at(*pos) {
                    let visible = self.is_series_visible(index);
                    self.set_series_visible(index, !visible);
                    return;
                }
                self.base.set_mouse_pressed(true);
                if self.zoom_enabled && plot_area.contains_point(*pos) {
                    let low = self.view_categories.map_or(0.0, |(low, _)| low);
                    self.pan_origin = Some((pos.x, low));
                }
                if let Some(index) = self.category_at(*pos, plot_area) {
                    let series = self.series_at(*pos, plot_area, index);
                    self.emit_bar_clicked(series, index);
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                self.base.set_mouse_pressed(false);
                self.pan_origin = None;
            }
            Event::Wheel { delta, .. } if self.zoom_enabled && delta.y != 0 => {
                let categories = self.category_count();
                if categories == 0 {
                    return;
                }
                let (low, high) = self.view_categories.unwrap_or((0.0, categories as f64));
                let span = (high - low).max(1.0);
                // Anchor the zoom at the pointer's fraction across the plot, so a wheel turn
                // zooms around what it points at rather than the centre (CH-001).
                let anchor_x = self
                    .last_pointer
                    .map_or(plot_area.x + plot_area.width as i32 / 2, |point| point.x);
                let fraction = (f64::from(anchor_x - plot_area.x)
                    / f64::from(plot_area.width.max(1)))
                .clamp(0.0, 1.0);
                let factor = if delta.y > 0 { 1.25 } else { 0.8 };
                let anchor = low + span * fraction;
                let new_low = anchor - (anchor - low) * factor;
                let new_high = anchor + (high - anchor) * factor;
                let width = (new_high - new_low).clamp(1.0, categories as f64);
                let low = new_low.clamp(0.0, (categories as f64 - width).max(0.0));
                self.view_categories = Some((low, low + width));
                self.base.request_redraw();
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::widget::svg::render_to_svg;

    /// A horizontal bar starts at the value axis' minimum.
    ///
    /// # What this pins
    ///
    /// The horizontal mapping divided the value by the span alone: it ignored `y_min` (so a
    /// 50-to-100 chart drew every bar as if the axis began at zero) and bypassed the axis scale.
    #[test]
    fn a_horizontal_bar_starts_at_the_axis_minimum() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_orientation(BarOrientation::Horizontal);
        let plot = Rect::new(10, 10, 200, 100);
        assert_eq!(
            chart.horizontal_value_pixel(50.0, 50.0, 100.0, plot),
            plot.x,
            "the axis minimum sits on the plot's leading edge"
        );
        assert_eq!(
            chart.horizontal_value_pixel(100.0, 50.0, 100.0, plot),
            plot.x + plot.width as i32,
            "the axis maximum sits on the trailing edge"
        );
    }

    /// RW-67: the primary-series carrier round-trips and preserves bar labels by position.
    #[test]
    fn data_property_round_trips_bar_values() {
        use rust_widgets::widget::capability::WidgetProperties;
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![
            BarEntry { label: "a".into(), value: 1.0, color: None },
            BarEntry { label: "b".into(), value: 2.0, color: None },
        ]);
        chart
            .set(
                "data",
                CapabilityValue::Tuple(vec![
                    CapabilityValue::Float(3.0),
                    CapabilityValue::Float(4.0),
                ]),
            )
            .expect("the data property is writable");
        assert_eq!(chart.bars()[0].value, 3.0);
        assert_eq!(chart.bars()[1].label, "b", "existing labels are preserved");
        assert_eq!(
            chart.get("data").expect("readable"),
            CapabilityValue::Tuple(vec![CapabilityValue::Float(3.0), CapabilityValue::Float(4.0)])
        );
    }

    /// Every name the capability publishes must resolve, and a name it does not
    /// publish must stay unresolved — a dead arm reads as support it does not have.
    #[test]
    fn published_bar_events_resolve_to_signals() {
        let chart = BarChart::new(Rect::new(0, 0, 300, 200));
        for name in ["bar_clicked", "bar_hovered", "bar_unhovered"] {
            assert!(chart.event_signal_dyn(name).is_some(), "{name} must resolve");
        }
        assert!(chart.event_signal_dyn("no_such_event").is_none());
    }

    #[test]
    fn bar_chart_default_creation() {
        let bc = BarChart::new(Rect::new(0, 0, 300, 200));
        assert_eq!(bc.kind(), WidgetKind::BarChart);
        assert_eq!(bc.bar_count(), 0);
        assert_eq!(bc.bar_color(), Color::PRIMARY);
        assert!((bc.bar_spacing() - 0.2).abs() < f32::EPSILON);
        assert!(bc.show_values());
        assert!(bc.show_grid());
    }

    #[test]
    fn bar_chart_set_bars() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        let entries =
            vec![BarEntry::new("A", 10.0), BarEntry::new("B", 20.0), BarEntry::new("C", 15.0)];
        bc.set_bars(entries);
        assert_eq!(bc.bar_count(), 3);
        assert_eq!(bc.bars()[0].label, "A");
        assert!((bc.bars()[1].value - 20.0).abs() < f64::EPSILON);
    }

    #[test]
    fn bar_chart_add_and_remove() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.add_bar(BarEntry::new("X", 5.0));
        bc.add_bar(BarEntry::new("Y", 10.0));
        bc.add_bar(BarEntry::new("Z", 15.0));
        assert_eq!(bc.bar_count(), 3);

        assert!(bc.remove_bar(1)); // Remove "Y"
        assert_eq!(bc.bar_count(), 2);
        assert_eq!(bc.bars()[1].label, "Z");

        assert!(!bc.remove_bar(5)); // Out of bounds
        assert_eq!(bc.bar_count(), 2);
    }

    #[test]
    fn bar_chart_clear_bars() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.add_bar(BarEntry::new("A", 1.0));
        bc.add_bar(BarEntry::new("B", 2.0));
        bc.clear_bars();
        assert_eq!(bc.bar_count(), 0);
    }

    #[test]
    fn bar_chart_bar_color_and_spacing() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.set_bar_color(Color::WARNING);
        assert_eq!(bc.bar_color(), Color::WARNING);
        bc.set_bar_spacing(0.5);
        assert!((bc.bar_spacing() - 0.5).abs() < f32::EPSILON);
        bc.set_bar_spacing(1.5); // clamp
        assert!((bc.bar_spacing() - 0.8).abs() < f32::EPSILON);
    }

    #[test]
    fn bar_chart_show_values_and_grid() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        assert!(bc.show_values());
        bc.set_show_values(false);
        assert!(!bc.show_values());
        assert!(bc.show_grid());
        bc.set_show_grid(false);
        assert!(!bc.show_grid());
    }

    #[test]
    fn bar_chart_with_custom_colors() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.add_bar(BarEntry::new("A", 10.0).with_color(Color::ERROR));
        bc.add_bar(BarEntry::new("B", 20.0)); // Uses default bar_color
        assert_eq!(bc.bar_count(), 2);
        assert_eq!(bc.bars()[0].color, Some(Color::ERROR));
        assert!(bc.bars()[1].color.is_none());
    }

    #[test]
    fn bar_chart_svg_output() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.add_bar(BarEntry::new("A", 10.0));
        bc.add_bar(BarEntry::new("B", 20.0));
        bc.add_bar(BarEntry::new("C", 15.0));
        let svg = render_to_svg(&mut bc);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    #[test]
    fn bar_chart_empty_bars_no_crash() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        let svg = render_to_svg(&mut bc);
        assert!(svg.starts_with("<svg"));
    }

    #[test]
    fn bar_chart_event_forwarding() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.handle_event(&Event::MouseMove { pos: Point::new(10, 10) });
        bc.handle_event(&Event::MousePress { pos: Point::new(10, 10), button: 1, modifiers: 0 });
    }

    /// One ink box per text `<path>`, in document order.
    ///
    /// # Why the geometry and not the string
    ///
    /// Text leaves the backend as the `font8x8` rectangles the software rasteriser fills — one
    /// axis-aligned `<path>` subpath per set bitmap bit — so the rendered string is **not in the
    /// document in any form** and `svg.contains("100.0")` can never be true. A run can only be
    /// located by *where it is*: the union of one `<path>`'s subpaths is its ink box.
    ///
    /// # Why subpaths are not de-duplicated
    ///
    /// When a glyph box is wider than 8 pixels two bitmap columns map onto the same pixel via
    /// integer division, so the same rectangle is emitted twice. That is the rasteriser's own
    /// geometry — it fills that pixel twice — so collapsing it here would make this disagree with
    /// the drawing.
    ///
    /// # Why this delegates instead of parsing `d` itself
    ///
    /// The first form read the `font8x8` rectangle spelling directly: split `d` on `M` and take the
    /// four integers of `M{x} {y}h{w}v{h}`. That is the *bitmap* path's grammar and only its grammar.
    /// An outline face writes `M21.45 30.24L...Z` with fractional vertices, where the same split
    /// reads `21` as `x`, `45` as `y`, `30` as `w` — geometry that is not ink and not where the glyph
    /// is. The crate already has the correct reader, which knows both grammars (and the `data-text`
    /// provenance tag that distinguishes a run from a drawn shape); duplicating it here was the
    /// actual bug. One reader, so the two cannot disagree.
    #[cfg(feature = "charts")]
    fn ink_paths(svg: &str) -> Vec<(i32, i32, i32, i32)> {
        rust_widgets::widget::svg::text_ink_boxes(svg)
    }

    /// The bitmap face fills its whole glyph box (`font8x8` rectangles span the box), so a run's
    /// ink left *is* the box left, exactly. An **outline** face draws a real glyph whose ink is
    /// inset — a digit's stroke does not occupy the box's first column — so the ink's left edge sits
    /// one or two pixels right of the box edge at these sizes. A lookup that required
    /// `ink.left == box.left`, or an assertion that pinned the two equal, encoded a property of the
    /// bitmap face rather than of the layout, and is false the moment an outline is drawn.
    ///
    /// The bound is deliberately tight: it has to absorb the outline inset (≤ 2 px) and nothing
    /// more, so a run anchored a whole entry away still fails.
    ///
    /// Gated with its only consumers: the two assertions below are `#[cfg(feature = "charts")]`,
    /// because they exercise the shared tick engine, which does not exist without that feature. An
    /// ungated constant therefore became dead code in `tablet`/`mobile`/`mini` — where `chart` is
    /// off — and `clippy -D warnings` reported it there while `desktop` stayed green.
    #[cfg(feature = "charts")]
    const INK_INSET_TOLERANCE: i32 = 3;

    /// The widget must render through the shared chart engine rather than its
    /// own copy of the axis/tick math — that duplication is what this refactor
    /// removed.
    ///
    /// Observable proof: `draw_y_ticks` emits a numeric value label for every
    /// tick, which the widget's previous hand-rolled grid loop did not draw. The labels are not
    /// searchable as strings — they are `font8x8` rectangles now — so the check is on where the
    /// ink landed. `draw_y_ticks` right-anchors every y-tick label at `plot_x - 4`, so the ink's
    /// *right* edge ends there whatever the label's width. A widget drawing only bars produces no
    /// run on that anchor at all.
    ///
    /// Gated on the feature, like `ink_paths` and the module's other `chart`-dependent items:
    /// a build without `chart` compiles this test module and the engine it exercises is absent.
    #[cfg(feature = "charts")]
    #[test]
    fn bar_chart_renders_axis_value_labels_from_the_shared_engine() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.set_bars(vec![BarEntry::new("A", 0.0), BarEntry::new("B", 100.0)]);
        bc.set_value_range(Some(0.0), Some(100.0));

        let svg = render_to_svg(&mut bc);
        let runs = ink_paths(&svg);
        let anchor = bc.last_plot_area().expect("the chart painted a plot").x - 4;

        // `draw_y_ticks` walks `tick_count = 4` plus the inclusive upper bound, so five labels
        // are painted. The bars' own `{:.1}` value labels are here too, which is why the
        // assertion picks the runs out by geometry rather than by count.
        assert!(
            runs.len() >= 8,
            "the shared tick engine must label every tick (bars included), got {} runs",
            runs.len()
        );
        let (_, _, right, _) = runs[0];
        // The engine anchors the glyph box's **right** edge at `plot_x - 4`; an outline glyph is
        // inset a pixel or two from its box, so the ink ends within `INK_INSET_TOLERANCE` of it.
        // Pinning either edge to the bitmap face's geometry encoded a property of that face, not
        // of the layout.
        assert!(
            (right - anchor).abs() <= INK_INSET_TOLERANCE,
            "the first y-tick label ends at the engine's `plot_x - 4` anchor ({right} vs {anchor})"
        );
        // An outline's ink is the glyph's **real** width, which is narrower than the advance, so the
        // band is an upper bound rather than an equality: `100.0` is five characters and cannot
        // exceed the five advances they occupy.
        assert!(
            right - runs[0].0 <= 17,
            "...and `100.0` is at most five characters of ink, not the bar label"
        );
        let (short_left, _, short_right, _) = runs[4];
        // The bottom y-tick label is right-anchored on the same column edge.
        assert!(
            (short_right - anchor).abs() <= INK_INSET_TOLERANCE,
            "the fourth y-tick label ends on the same anchor ({short_right} vs {anchor})"
        );
        assert!(
            short_right - short_left <= 29,
            "the bottom y-tick label is `0.0`, which the 29 px bar band ellipsises to `0…`"
        );
        assert!(
            runs.iter()
                .any(|run| (run.2 - anchor).abs() <= INK_INSET_TOLERANCE && run.2 - run.0 <= 17),
            "at least one five-character label sits on the y-axis anchor"
        );
        // The two runs differ, so the engine drew a *value* label rather than repeating one
        // string at every tick: a widget that lost the tick loop's `min_y + span * t` would
        // paint five identical boxes.
        assert_ne!(runs[0], runs[4], "the ticks carry different values, so different ink");
    }

    /// Grid toggling must reach the shared engine: `draw_y_ticks` adds grid lines
    /// when asked, so enabling the grid must increase the line count.
    #[test]
    fn bar_chart_grid_toggle_changes_rendered_line_count() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.set_bars(vec![BarEntry::new("A", 10.0), BarEntry::new("B", 20.0)]);

        bc.set_show_grid(false);
        let without_grid = render_to_svg(&mut bc).matches("<line").count();

        bc.set_show_grid(true);
        let with_grid = render_to_svg(&mut bc).matches("<line").count();

        assert!(
            with_grid > without_grid,
            "grid must add lines through the shared engine (off={without_grid}, on={with_grid})"
        );
    }

    /// N-CH-04: non-finite bar values are dropped at the data entry.
    #[test]
    fn non_finite_bars_are_dropped_at_entry() {
        let mut bc = BarChart::new(Rect::new(0, 0, 200, 100));
        bc.set_bars(vec![
            BarEntry::new("a", 1.0),
            BarEntry::new("bad", f64::NAN),
            BarEntry::new("inf", f64::INFINITY),
            BarEntry::new("b", 2.0),
        ]);
        let labels: Vec<&str> = bc.bars().iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, vec!["a", "b"], "only finite bars survive");

        let before = bc.bars().len();
        bc.add_bar(BarEntry::new("nan", f64::NAN));
        assert_eq!(bc.bars().len(), before, "add_bar must refuse a non-finite value");
        bc.add_bar(BarEntry::new("c", 3.0));
        assert_eq!(bc.bars().len(), before + 1);
    }

    // ── D09-STYLE-01: the axis/category label consumes the resolved theme/caller font ──

    /// A caller-authored `style.font` must change the ink the category axis labels paint.
    ///
    /// # The defect this pins
    ///
    /// The value and category labels built a fixed `sans-serif` face by hand, so the theme body
    /// font and the user's text scale never reached the chart chrome. They are now derived from
    /// `metrics::effective_font` at their role sizes.
    #[test]
    fn a_custom_font_changes_the_category_axis_label_ink() {
        let render = |font: Option<rust_widgets::core::Font>| {
            let mut bc = BarChart::new(Rect::new(0, 0, 400, 300));
            bc.set_bars(vec![BarEntry::new("Category", 5.0), BarEntry::new("Second", 3.0)]);
            if let Some(font) = font {
                bc.set_style(rust_widgets::style::WidgetStyle::default().with_font(font));
            }
            render_to_svg(&mut bc)
        };

        let base = render(None);
        let big = render(Some(rust_widgets::core::Font::simple("Test", 30.0)));
        // The control must actually carry the caller font in its resolved style; if this fails the
        // defect is upstream of the chart's own measurement.
        let mut probe = BarChart::new(Rect::new(0, 0, 400, 300));
        probe.set_style(
            rust_widgets::style::WidgetStyle::default()
                .with_font(rust_widgets::core::Font::simple("Test", 30.0)),
        );
        assert_eq!(
            rust_widgets::widget::metrics::effective_font(probe.style()).size(),
            30.0,
            "the caller font must reach the chart's resolved style"
        );
        assert!(!base.is_empty(), "the chart must paint something for this test to mean anything");
        assert_ne!(base, big, "a caller-authored larger font must change what the chart paints");
    }

    /// Multi-series grouped and stacked modes both paint, and the model round-trips.
    #[test]
    fn multi_series_grouped_and_stacked_render() {
        let mut bc = BarChart::new(Rect::new(0, 0, 400, 260));
        bc.set_series(
            vec![
                BarSeries::new("revenue", vec![3.0, 5.0, 2.0]),
                BarSeries::new("cost", vec![1.0, 2.0, 4.0]),
            ],
            vec!["Q1".to_string(), "Q2".to_string(), "Q3".to_string()],
        );
        assert_eq!(bc.series().len(), 2);
        assert_eq!(bc.category_count(), 3);
        let grouped = render_to_svg(&mut bc);
        bc.set_grouping(BarGrouping::Stacked);
        let stacked = render_to_svg(&mut bc);
        assert!(grouped.starts_with("<svg") && stacked.starts_with("<svg"));
        assert_ne!(grouped, stacked, "stacking changes the painted bars");
        bc.set_orientation(BarOrientation::Horizontal);
        assert_eq!(bc.orientation(), BarOrientation::Horizontal);
        assert!(render_to_svg(&mut bc).starts_with("<svg"));
    }

    /// The growth animation is opt-in and advances toward its target.
    #[test]
    fn bar_growth_animation_advances_when_enabled() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.set_bars(vec![BarEntry::new("A", 5.0)]);
        assert_eq!(bc.growth_progress(), 1.0, "the default is already grown");
        bc.set_animate_bars(true);
        bc.set_bars(vec![BarEntry::new("A", 5.0)]);
        assert_eq!(bc.growth_progress(), 0.0);
        assert!(bc.is_animating());
        let _ = bc.tick(16);
        assert!(bc.growth_progress() > 0.0, "a frame advances the reveal");
    }

    /// Hover reports the category under the pointer and leaves cleanly.
    #[test]
    fn hovering_a_category_reports_it() {
        let mut bc = BarChart::new(Rect::new(0, 0, 300, 200));
        bc.set_bars(vec![BarEntry::new("A", 1.0), BarEntry::new("B", 2.0)]);
        let _ = render_to_svg(&mut bc);
        let plot = bc.last_plot_area.expect("the paint records the plot area");
        bc.handle_event(&Event::MouseMove {
            pos: Point::new(plot.x + plot.width as i32 / 4, plot.y + 4),
        });
        assert_eq!(bc.hovered_bar(), Some(0));
        bc.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });
        assert_eq!(bc.hovered_bar(), None);
    }

    /// A click reaches both published spellings through one path.
    ///
    /// R-22: the pair is the source and the single-index signal is its category projection.
    /// This pins that a subscriber of either spelling hears the click and that the two values
    /// describe the same bar rather than two independently maintained copies.
    #[test]
    fn both_bar_click_spellings_deliver_on_a_click() {
        use std::sync::{Arc, Mutex};

        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 1.0), BarEntry::new("B", 2.0)]);
        let _ = render_to_svg(&mut chart);
        let plot = chart.last_plot_area.expect("the paint records the plot area");

        let legacy = Arc::new(Mutex::new(Vec::new()));
        let legacy_sink = Arc::clone(&legacy);
        chart.bar_clicked.connect(move |index| {
            if let Ok(mut seen) = legacy_sink.lock() {
                seen.push(*index);
            }
        });
        let pair = Arc::new(Mutex::new(Vec::new()));
        let pair_sink = Arc::clone(&pair);
        chart.bar_clicked_with_series.connect(move |value| {
            if let Ok(mut seen) = pair_sink.lock() {
                seen.push(*value);
            }
        });

        chart.handle_event(&Event::mouse_press(plot.x + plot.width as i32 / 4, plot.y + 4, 1));

        let legacy = legacy.lock().unwrap();
        let pair = pair.lock().unwrap();
        assert_eq!(legacy.len(), 1, "the single-index spelling hears the click");
        assert_eq!(pair.len(), 1, "the pair spelling hears the same click");
        assert_eq!(
            legacy[0], pair[0].1,
            "the single-index payload is the pair's category component"
        );
    }

    // ── Value-change easing (issue-20261023, BarChart) ──

    /// The easing is opt-in: with the flag off, an update is painted on the next frame and the
    /// document is identical to a chart built directly from the new data.
    #[test]
    fn value_changes_are_immediate_and_identical_when_the_flag_is_off() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 10.0), BarEntry::new("B", 20.0)]);
        let before = render_to_svg(&mut chart);

        chart.set_bars(vec![BarEntry::new("A", 4.0), BarEntry::new("B", 8.0)]);
        assert!(!chart.animate_value_changes(), "the easing is opt-in");
        assert!(!chart.is_animating(), "default-off updates do not owe frames");
        let after = render_to_svg(&mut chart);

        let mut fresh = BarChart::new(Rect::new(0, 0, 300, 200));
        fresh.set_bars(vec![BarEntry::new("A", 4.0), BarEntry::new("B", 8.0)]);
        assert_eq!(
            after,
            render_to_svg(&mut fresh),
            "default-off must paint the new data immediately"
        );
        assert_ne!(before, after, "the update must still change the painted heights");
    }

    /// One frame into a transition draws a value strictly between the old and the new one.
    #[test]
    fn a_value_change_eases_between_the_old_and_new_heights() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 0.0), BarEntry::new("B", 10.0)]);
        chart.set_animate_value_changes(true);

        chart.set_bars(vec![BarEntry::new("A", 100.0), BarEntry::new("B", -30.0)]);
        assert!(chart.is_animating(), "the update starts a transition");
        assert_eq!(chart.rendered_bar_value(0), Some(0.0), "the first frame is the old value");
        assert_eq!(chart.rendered_bar_value(1), Some(10.0));

        assert!(chart.tick(16), "a short frame leaves frames owing");
        let a = chart.rendered_bar_value(0).expect("bar A exists");
        let b = chart.rendered_bar_value(1).expect("bar B exists");
        assert!(a > 0.0 && a < 100.0, "bar A must be strictly inside its ends, got {a}");
        assert!(b < 10.0 && b > -30.0, "a negative target eases too, got {b}");
    }

    /// The transition lands exactly on the new values and stops owing frames.
    #[test]
    fn a_value_transition_settles_exactly_on_its_target() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 0.0), BarEntry::new("B", 10.0)]);
        chart.set_animate_value_changes(true);
        chart.set_bars(vec![BarEntry::new("A", 42.0), BarEntry::new("B", -7.0)]);

        let mut frames = 0;
        while chart.tick(16) {
            frames += 1;
            assert!(frames < 200, "the transition must terminate rather than tick forever");
        }
        assert!(frames > 1, "easing must span more than one frame, or it is a cut");
        assert_eq!(chart.rendered_bar_value(0), Some(42.0));
        assert_eq!(chart.rendered_bar_value(1), Some(-7.0));
        assert!(!chart.is_animating());
        assert!(!chart.tick(16), "a settled transition stays settled");
    }

    /// A count change has no compatible previous frame, so it jumps instead of easing.
    #[test]
    fn a_shape_change_jumps_instead_of_easing() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 0.0), BarEntry::new("B", 0.0)]);
        chart.set_animate_value_changes(true);
        chart.set_bars(vec![BarEntry::new("A", 10.0), BarEntry::new("B", 20.0)]);
        assert!(chart.is_animating());

        chart.set_bars(vec![
            BarEntry::new("A", 1.0),
            BarEntry::new("B", 2.0),
            BarEntry::new("C", 3.0),
        ]);
        assert!(!chart.is_animating(), "a third category must jump, not interpolate");
        assert_eq!(chart.rendered_bar_value(0), Some(1.0));
        assert_eq!(chart.rendered_bar_value(2), Some(3.0));

        chart.set_series(
            vec![BarSeries::new("s", vec![5.0, 6.0])],
            vec!["x".to_string(), "y".to_string()],
        );
        assert!(!chart.is_animating(), "switching models must jump, not interpolate");
        assert_eq!(chart.rendered_series_value(0, 1), Some(6.0));
    }

    /// Turning the flag off mid-flight lands on the new values at once.
    #[test]
    fn disabling_value_easing_mid_transition_lands_on_the_target() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 0.0)]);
        chart.set_animate_value_changes(true);
        chart.set_bars(vec![BarEntry::new("A", 50.0)]);
        assert!(chart.tick(16));
        let mid = chart.rendered_bar_value(0).expect("bar A exists");
        assert!(mid > 0.0 && mid < 50.0, "the fixture must be mid-flight: {mid}");

        chart.set_animate_value_changes(false);
        assert!(!chart.animate_value_changes());
        assert!(!chart.is_animating());
        assert_eq!(chart.rendered_bar_value(0), Some(50.0), "the target is drawn at once");
        assert!(!chart.tick(16), "the dropped transition owes no frames");
    }

    /// Every series and category eases from its own previous value, and a per-series count
    /// change is a shape change that jumps.
    #[test]
    fn multi_series_value_changes_ease_per_series_and_category() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 260));
        chart.set_series(
            vec![
                BarSeries::new("revenue", vec![0.0, 10.0]),
                BarSeries::new("cost", vec![5.0, 0.0]),
            ],
            vec!["Q1".to_string(), "Q2".to_string()],
        );
        chart.set_animate_value_changes(true);
        chart.set_series(
            vec![
                BarSeries::new("revenue", vec![100.0, 50.0]),
                BarSeries::new("cost", vec![25.0, 40.0]),
            ],
            vec!["Q1".to_string(), "Q2".to_string()],
        );
        assert!(chart.is_animating());
        assert_eq!(chart.rendered_series_value(0, 0), Some(0.0));
        assert_eq!(chart.rendered_series_value(1, 1), Some(0.0));

        assert!(chart.tick(16));
        let revenue = chart.rendered_series_value(0, 0).expect("revenue Q1 exists");
        let cost = chart.rendered_series_value(1, 0).expect("cost Q1 exists");
        let revenue_q2 = chart.rendered_series_value(0, 1).expect("revenue Q2 exists");
        assert!(revenue > 0.0 && revenue < 100.0, "revenue Q1 eased, got {revenue}");
        assert!(cost > 5.0 && cost < 25.0, "cost Q1 eased, got {cost}");
        assert!(revenue_q2 > 10.0 && revenue_q2 < 50.0, "revenue Q2 eased, got {revenue_q2}");

        chart.set_series(
            vec![BarSeries::new("revenue", vec![1.0]), BarSeries::new("cost", vec![2.0])],
            vec!["Q1".to_string()],
        );
        assert!(!chart.is_animating(), "a per-series count change must jump");
        assert_eq!(chart.rendered_series_value(0, 0), Some(1.0));
        assert_eq!(chart.rendered_series_value(1, 0), Some(2.0));
    }

    /// Re-reporting the same values is not a movement, and negative targets ease through zero.
    #[test]
    fn zero_and_negative_value_changes_behave() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 5.0), BarEntry::new("B", 0.0)]);
        chart.set_animate_value_changes(true);

        chart.set_bars(vec![BarEntry::new("A", 5.0), BarEntry::new("B", 0.0)]);
        assert!(!chart.is_animating(), "an unchanged value has nothing to ease");
        assert_eq!(chart.rendered_bar_value(0), Some(5.0));

        chart.set_bars(vec![BarEntry::new("A", 5.0), BarEntry::new("B", -20.0)]);
        assert!(chart.is_animating());
        assert!(chart.tick(16));
        let value = chart.rendered_bar_value(1).expect("bar B exists");
        assert!(value < 0.0 && value > -20.0, "the negative value eased, got {value}");
        assert_eq!(
            chart.rendered_bar_value(0),
            Some(5.0),
            "a bar whose value did not change stays put"
        );

        while chart.tick(16) {}
        assert_eq!(chart.rendered_bar_value(1), Some(-20.0));
        assert!(!chart.is_animating());
    }

    /// CH-03/CH-04/CH-07: the tooltip lists every series, the signals name the series, and the
    /// title is painted.
    #[test]
    fn series_tooltip_signals_and_title_are_wired() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 300));
        chart.set_series(
            vec![BarSeries::new("Revenue", vec![10.0]), BarSeries::new("Cost", vec![5.0])],
            vec!["Q1".to_string()],
        );
        chart.set_show_tooltip(true);
        chart.set_show_legend(true);
        chart.set_title("Totals");
        chart.set_x_axis_label("Quarter");
        chart.set_y_axis_label("USD");
        let baseline = rust_widgets::widget::svg::render_to_svg(&mut chart);
        let runs_without_tooltip = rust_widgets::widget::svg::text_ink_boxes(&baseline).len();
        let plot = chart.last_plot_area.expect("plot area");

        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&seen);
        chart.bar_hovered_with_series.connect(move |pair| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*pair);
            }
        });

        // The first eighth of the single category is inside the first series' strip.
        let pos = Point::new(plot.x + plot.width as i32 / 8, plot.y + plot.height as i32 / 2);
        chart.handle_event(&Event::MouseMove { pos });
        assert_eq!(*seen.lock().unwrap(), vec![(0, 0)], "the signal names (series, category)");

        let svg = rust_widgets::widget::svg::render_to_svg(&mut chart);
        assert!(
            rust_widgets::widget::svg::text_ink_boxes(&svg).len() > runs_without_tooltip,
            "the tooltip adds text runs"
        );
    }

    /// CH-001: a legend click toggles the series and reports it.
    ///
    /// Gated on `chart`: the legend hit area is recorded by the engine-backed draw path, so a
    /// build without that feature has no rows to click.
    #[cfg(feature = "charts")]
    #[test]
    fn a_bar_legend_click_toggles_the_series() {
        use std::sync::{Arc, Mutex};
        let mut chart = BarChart::new(Rect::new(0, 0, 480, 300));
        chart.set_series(
            vec![BarSeries::new("Revenue", vec![10.0]), BarSeries::new("Cost", vec![5.0])],
            vec!["Q1".to_string()],
        );
        chart.set_show_legend(true);
        let _ = rust_widgets::widget::svg::render_to_svg(&mut chart);
        let area = chart.last_legend_area.expect("the legend has a hit area");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        chart.series_toggled.connect(move |value| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*value);
            }
        });
        chart.handle_event(&Event::mouse_press(area.x + 4, area.y + 4, 1));
        assert!(!chart.is_series_visible(0));
        assert_eq!(*seen.lock().unwrap(), vec![(0, false)]);
    }

    /// CH-007: a stacked hover names the segment's own series.
    #[test]
    fn a_stacked_hover_names_the_segment_series() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 300));
        chart.set_grouping(BarGrouping::Stacked);
        chart.set_series(
            vec![BarSeries::new("a", vec![10.0]), BarSeries::new("b", vec![20.0])],
            vec!["Q1".to_string()],
        );
        let _ = rust_widgets::widget::svg::render_to_svg(&mut chart);
        let plot = chart.last_plot_area.expect("plot area");
        let (y_min, y_max) = chart.resolve_y_range();
        let x = plot.x + plot.width as i32 / 2;
        let first_mid = (chart.value_pixel(0.0, y_min, y_max, plot)
            + chart.value_pixel(10.0, y_min, y_max, plot))
            / 2;
        let second_mid = (chart.value_pixel(10.0, y_min, y_max, plot)
            + chart.value_pixel(30.0, y_min, y_max, plot))
            / 2;
        assert_eq!(chart.series_at(Point::new(x, first_mid), plot, 0), 0);
        assert_eq!(chart.series_at(Point::new(x, second_mid), plot, 0), 1);
    }

    /// CH-003/CH-004: the value axis honours logarithmic and reversed modes.
    #[test]
    fn the_bar_value_axis_honours_log_and_reverse() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 300));
        let plot = Rect::new(0, 0, 400, 300);
        let linear = chart.value_pixel(20.0, 1.0, 100.0, plot);
        chart.set_value_scale(AxisScale::Logarithmic);
        let logarithmic = chart.value_pixel(20.0, 1.0, 100.0, plot);
        assert_ne!(linear, logarithmic, "a log value axis maps the datum differently");
        chart.set_value_reversed(true);
        let reversed = chart.value_pixel(20.0, 1.0, 100.0, plot);
        assert_ne!(reversed, logarithmic, "a reversed value axis flips the mapping");
    }

    /// Chapter-3 gap 8: a mounted standard legend toggles a series through the chart's existing
    /// visibility path.
    #[test]
    fn an_attached_legend_toggle_hides_the_series() {
        let mut chart = BarChart::new(Rect::new(0, 0, 480, 300));
        chart.set_series(
            vec![BarSeries::new("Revenue", vec![10.0]), BarSeries::new("Cost", vec![5.0])],
            vec!["Q1".to_string()],
        );
        chart.set_legend(Some(rust_widgets::widget::companions::Legend::new(Rect::new(
            0, 0, 120, 60,
        ))));
        assert_eq!(chart.legend().expect("attached").entries().len(), 2);
        chart.handle_event(&Event::mouse_press(10, 10, 1));
        assert!(!chart.is_series_visible(0));
        assert!(!chart.legend().expect("attached").entries()[0].visible);
    }

    /// COMP-A8: attaching a data table pushes the chart's current series immediately.
    #[test]
    fn attaching_a_bar_chart_data_table_pushes_the_current_series() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 260));
        chart.set_series(
            vec![BarSeries::new("revenue", vec![3.0, 5.0]), BarSeries::new("cost", vec![1.0, 2.0])],
            vec!["Q1".to_string(), "Q2".to_string()],
        );
        let mut table = ChartDataTable::new(Rect::new(0, 0, 240, 120));
        chart.attach_chart_data_table(&mut table);
        assert!(chart.is_chart_data_table_attached());
        assert_eq!(table.series_count(), 2, "both series reach the table");
        assert_eq!(table.rows().len(), 4, "one row per category per series");
        assert_eq!(table.rows()[0][0], "revenue");
        assert_eq!(table.rows()[1][0], "revenue");
        assert_eq!(table.rows()[2][0], "cost");
    }

    /// COMP-A8: a changed chart refreshes the table on the next poll, and an unchanged one does
    /// not; detaching leaves the table's last snapshot in place.
    #[test]
    fn polling_a_bar_chart_data_table_refreshes_only_after_a_data_change() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 260));
        chart.set_series(vec![BarSeries::new("revenue", vec![3.0])], vec!["Q1".to_string()]);
        let mut table = ChartDataTable::new(Rect::new(0, 0, 240, 120));
        chart.attach_chart_data_table(&mut table);
        assert!(!chart.poll_chart_data_table(), "an unchanged chart pushes nothing");

        chart.set_series(
            vec![BarSeries::new("revenue", vec![3.0, 5.0])],
            vec!["Q1".to_string(), "Q2".to_string()],
        );
        assert!(chart.poll_chart_data_table(), "the changed series are queued");
        assert_eq!(table.rows().len(), 1, "the table drains on its own paint path");
        assert!(table.sync_series_updates());
        assert_eq!(table.rows().len(), 2, "the new category reached the table");
        assert!(!chart.poll_chart_data_table(), "the same snapshot is not re-pushed");

        chart.detach_chart_data_table();
        assert!(!chart.is_chart_data_table_attached());
        chart.set_series(vec![BarSeries::new("revenue", Vec::new())], Vec::new());
        assert!(!chart.poll_chart_data_table(), "a detached table receives nothing");
        assert_eq!(table.rows().len(), 2, "the last state stays");
    }

    /// COMP-A8: a table row click toggles the same series on the chart.
    #[test]
    fn a_bar_chart_data_table_toggle_hides_the_series_in_the_chart() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 260));
        chart.set_series(
            vec![BarSeries::new("revenue", vec![3.0]), BarSeries::new("cost", vec![1.0])],
            vec!["Q1".to_string()],
        );
        let mut table = ChartDataTable::new(Rect::new(0, 0, 240, 120));
        chart.attach_chart_data_table(&mut table);
        assert!(table.toggle_series(0), "the table hides the first series");
        assert!(chart.poll_chart_data_table(), "the toggle is applied");
        assert!(!chart.is_series_visible(0), "the chart hides the same series");
        assert!(table.sync_series_updates());
        assert!(!table.series_visible(0), "the refresh keeps the table's state");
        assert!(chart.is_series_visible(1), "the other series is untouched");
    }

    /// COMP-A8: a strip level sets the category window by `category_count / level` around the
    /// current centre.
    #[test]
    fn a_bar_zoom_strip_request_sets_the_window_around_the_current_centre() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 260));
        chart.set_series(
            vec![BarSeries::new("revenue", vec![1.0, 2.0, 3.0, 4.0])],
            vec!["Q1".to_string(), "Q2".to_string(), "Q3".to_string(), "Q4".to_string()],
        );
        chart.set_view_window(Some((1.0, 3.0)));
        let mut strip = ZoomStrip::new(Rect::new(0, 0, 240, 28));
        chart.attach_zoom_strip(&mut strip);
        assert!(chart.is_zoom_strip_attached());
        assert!((strip.zoom_level() - 2.0).abs() < 1e-6, "attaching mirrors the factor");

        strip.set_zoom(4.0);
        assert!(chart.poll_zoom_strip(), "the strip request is applied");
        let (low, high) = chart.view_window().expect("a category window is installed");
        assert!(((low + high) * 0.5 - 2.0).abs() < 1e-6, "the window keeps its centre");
        assert!((high - low - 1.0).abs() < 1e-6, "span = category count / level");
    }

    /// COMP-A8: Fit restores the full category axis and the mirrored readout returns to 100%.
    #[test]
    fn a_bar_zoom_strip_fit_request_restores_the_full_axis() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 260));
        chart.set_series(
            vec![BarSeries::new("revenue", vec![1.0, 2.0, 3.0, 4.0])],
            vec!["Q1".to_string(), "Q2".to_string(), "Q3".to_string(), "Q4".to_string()],
        );
        chart.set_view_window(Some((1.0, 3.0)));
        let mut strip = ZoomStrip::new(Rect::new(0, 0, 240, 28));
        chart.attach_zoom_strip(&mut strip);

        strip.fit_requested.emit(rust_widgets::widget::companions::ZoomMode::FitWidth);
        assert!(chart.poll_zoom_strip(), "the fit request is applied");
        assert_eq!(chart.view_window(), None, "the full axis is restored");
        assert!(strip.sync_zoom_updates());
        assert!((strip.zoom_level() - 1.0).abs() < 1e-6, "the readout follows the reset");
        assert!(!chart.poll_zoom_strip(), "an idle strip reports nothing");
    }

    /// COMP-A8: the picker receives the series names, and its assignments are recorded as ignored
    /// rather than mapped onto an axis model this chart does not have.
    #[test]
    fn a_bar_axis_picker_assignment_is_recorded_but_not_invented() {
        let mut chart = BarChart::new(Rect::new(0, 0, 400, 260));
        chart.set_series(
            vec![BarSeries::new("revenue", vec![3.0]), BarSeries::new("cost", vec![1.0])],
            vec!["Q1".to_string()],
        );
        let mut picker = AxisPicker::new(Rect::new(0, 0, 220, 120));
        chart.attach_axis_picker(&mut picker);
        assert!(chart.is_axis_picker_attached());
        assert_eq!(picker.series_names().len(), 2);
        assert_eq!(picker.series_names()[0], "revenue");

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

    /// The data revision and its signal move together, so a host can key a snapshot on either.
    #[test]
    fn data_mutations_bump_the_revision_and_emit_data_changed() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        let hits = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&hits);
        chart.data_changed.connect(move |_| {
            *lock(&sink) += 1;
        });

        let start = chart.data_revision();
        chart.add_bar(BarEntry::new("A", 3.0));
        assert_eq!(chart.data_revision(), start + 1);
        assert_eq!(*lock(&hits), 1, "one emission per bump");

        chart.set_bar_data(0, 4.0);
        assert_eq!(chart.data_revision(), start + 2);
        assert_eq!(*lock(&hits), 2);
    }

    /// The multi-series incremental API keeps every other series and the category labels.
    #[test]
    fn series_can_be_added_updated_and_removed_incrementally() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_series(vec![BarSeries::new("one", vec![1.0, 2.0])], vec!["a".into(), "b".into()]);

        let index = chart.add_series(BarSeries::new("two", vec![3.0, 4.0]));
        assert_eq!(index, 1);
        assert_eq!(chart.series().len(), 2);
        assert_eq!(chart.category_labels().len(), 2, "the shared category labels survive");

        assert!(chart.update_bar(1, 0, 9.0));
        assert_eq!(chart.series()[1].values[0], 9.0);
        assert!(!chart.update_bar(9, 0, 9.0), "an absent series is refused");
        assert!(!chart.update_bar(1, 9, 9.0), "an absent category is refused");

        assert!(chart.remove_series(1));
        assert_eq!(chart.series().len(), 1);
        assert!(!chart.remove_series(7));
    }

    /// The single-series data primitive writes one bar in place and refuses a bad index.
    #[test]
    fn set_bar_data_updates_one_bar_in_place() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 1.0), BarEntry::new("B", 2.0)]);
        assert!(chart.set_bar_data(1, 7.0));
        assert_eq!(chart.bars()[1].value, 7.0);
        assert!(!chart.set_bar_data(5, 7.0));
        assert!(!chart.set_bar_data(0, f64::NAN), "a non-finite value is refused");
    }

    /// The growth reveal can be scrubbed to an exact frame instead of only being read.
    #[test]
    fn bar_growth_progress_can_be_scrubbed() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 5.0)]);
        chart.set_bar_growth_progress(0.25);
        assert!((chart.growth_progress() - 0.25).abs() < f32::EPSILON);
        chart.set_bar_growth_progress(2.0);
        assert!((chart.growth_progress() - 1.0).abs() < f32::EPSILON);
        chart.set_bar_growth_progress(f32::NAN);
        assert!((chart.growth_progress() - 1.0).abs() < f32::EPSILON, "NaN is ignored");
    }

    /// A non-finite value keeps its category slot instead of shifting the labels after it.
    ///
    /// # The defect this pins
    ///
    /// `set_series`/`add_series` used `values.retain(is_finite)`, so a NaN at category 1 deleted
    /// the slot and moved category 2's value left: label "b" drew "c"'s value and "c" lost its
    /// bar. A category-indexed list must keep its positions; the painter skips the bad slot.
    #[test]
    fn a_non_finite_series_value_keeps_its_category_slot() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_series(
            vec![BarSeries::new("s", vec![1.0, f64::NAN, 3.0])],
            vec!["a".into(), "b".into(), "c".into()],
        );
        assert_eq!(chart.series()[0].values.len(), 3, "the NaN slot stays in the row");
        assert!(chart.series()[0].values[1].is_nan());
        assert_eq!(chart.series()[0].values[2], 3.0, "category c keeps its own value");
        assert_eq!(chart.category_count(), 3);
        assert_eq!(chart.rendered_series_value(0, 1), None, "the NaN slot draws no bar");
        assert_eq!(chart.rendered_series_value(0, 2), Some(3.0));

        let appended = chart.add_series(BarSeries::new("t", vec![f64::INFINITY, 2.0]));
        assert_eq!(appended, 1);
        assert_eq!(chart.series()[1].values.len(), 2, "an appended row keeps its slots too");
        assert!(chart.series()[1].values[0].is_infinite());
        assert_eq!(chart.series()[1].values[1], 2.0);
    }

    /// The hover band uses the zoom window, so it covers the bar the pointer names.
    ///
    /// # The defect this pins
    ///
    /// The band was `plot_width / category_count` at the absolute index, while the painter and
    /// `category_at` used `first..last`; a 3-of-10 zoom highlighted a slot beside the painted bar.
    #[test]
    fn the_hover_band_follows_the_zoom_window() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars((0..10).map(|index| BarEntry::new(std::format!("c{index}"), 1.0)).collect());
        chart.set_view_window(Some((0.0, 3.0)));
        let plot = Rect::new(0, 0, 300, 200);

        let band = chart.hover_band(2, plot).expect("category 2 is visible");
        assert_eq!(band.x, 200, "the third visible slot, not the third of ten");
        assert_eq!(band.width, 100);
        assert_eq!(chart.hover_band(5, plot), None, "a category outside the window is not painted");
    }

    /// A multi-series export carries the shared category labels into each data point.
    #[cfg(widgets_unstripped)]
    #[test]
    fn an_exported_multi_series_carries_its_category_labels() {
        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_series(
            vec![BarSeries::new("s", vec![1.0, 2.0, 3.0])],
            vec!["Q1".into(), "Q2".into(), "Q3".into()],
        );
        let exported = chart.export_series();
        let labels: Vec<Option<String>> =
            exported[0].data.iter().map(|p| p.label.clone()).collect();
        assert_eq!(labels, vec![Some("Q1".into()), Some("Q2".into()), Some("Q3".into())]);
    }
    /// Element ④: a disabled chart does not route pointer input, and still paints.
    #[test]
    fn a_disabled_chart_ignores_the_pointer_and_still_paints() {
        use std::sync::{Arc, Mutex};

        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_bars(vec![BarEntry::new("A", 1.0), BarEntry::new("B", 2.0)]);
        let enabled_svg = render_to_svg(&mut chart);
        let plot = chart.last_plot_area.expect("the paint records the plot area");

        let clicks = Arc::new(Mutex::new(Vec::<usize>::new()));
        let sink = Arc::clone(&clicks);
        chart.bar_clicked.connect(move |index| {
            if let Ok(mut seen) = sink.lock() {
                seen.push(*index);
            }
        });

        chart.set_enabled(false);
        chart.handle_event(&Event::MouseMove {
            pos: Point::new(plot.x + plot.width as i32 / 4, plot.y + 4),
        });
        assert_eq!(chart.hovered_bar(), None, "a disabled chart must not hover");
        chart.handle_event(&Event::MousePress {
            pos: Point::new(plot.x + plot.width as i32 / 4, plot.y + 4),
            button: 1,
            modifiers: 0,
        });
        assert!(clicks.lock().unwrap().is_empty(), "a disabled chart must not click");

        // The control still paints, but as an inert surface rather than the active one.
        let disabled_svg = render_to_svg(&mut chart);
        assert!(disabled_svg.starts_with("<svg"));
        assert_ne!(enabled_svg, disabled_svg, "the disabled ink must be visible in the paint");
    }

    /// Element ④: a disabled chart keeps its model toggle but announces nothing.
    #[test]
    fn a_disabled_chart_toggles_its_model_without_announcing_it() {
        use std::sync::{Arc, Mutex};

        let mut chart = BarChart::new(Rect::new(0, 0, 300, 200));
        chart.set_series(
            vec![BarSeries::new("one", vec![1.0, 2.0]), BarSeries::new("two", vec![2.0, 3.0])],
            vec![String::from("A"), String::from("B")],
        );
        let seen = Arc::new(Mutex::new(Vec::<(usize, bool)>::new()));
        let sink = Arc::clone(&seen);
        chart.series_toggled.connect(move |payload| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*payload);
            }
        });

        chart.set_enabled(false);
        assert!(chart.set_series_visible(0, false));
        assert!(seen.lock().unwrap().is_empty(), "a disabled chart must not announce a toggle");

        chart.set_enabled(true);
        assert!(chart.set_series_visible(0, true));
        assert_eq!(*seen.lock().unwrap(), vec![(0, true)]);
    }
}
