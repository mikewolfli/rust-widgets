// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! RadarChart — multi-series values plotted on a shared set of dimension axes.
//!
//! # Why this is a control of its own rather than a `ChartWidget` variant
//!
//! `ChartWidget`'s data model is a one-dimensional ordered series (`Vec<f64>`
//! plus a label per point), and every one of its nine styles is a function of
//! `(index, value)`. A radar chart's geometry is a function of `(axis, series)`:
//! the angle comes from **which dimension** a value belongs to, and each series
//! becomes a closed polygon over those dimensions.
//!
//! Those are not the same shape:
//!
//! | | `ChartWidget` | `RadarChart` |
//! |---|---|---|
//! | data | `Vec<Vec<f64>>` — series over one index order | `Vec<Vec<f64>>` — series **over dimensions** |
//! | x position | derived from the point's index | derived from the **dimension's angle** |
//! | a series draws | a line of marks | a **closed polygon** |
//! | axes | one value axis, implied | **one axis per dimension**, labelled |
//!
//! Forcing radar into `ChartWidget` would mean adding a second, incompatible
//! meaning for the same fields — which rule #80's criterion (\"same data model *and*
//! same interaction\") does not permit. Hence a separate `WidgetKind`.
//!
//! # What is shared rather than duplicated
//!
//! The legend, the hover readout and the colour palette follow `ChartWidget`'s
//! conventions (same palette order, same hover-by-nearest-index signal shape), so
//! a caller switching between the two does not have to relearn them.

//! # Reachability
//!
//! Registered in the widget factory as `radar_chart` (aliases `radar`, `spider_chart`),
//! so it is reachable by name from the declarative JSON path (`"radarchart"`), from a
//! CSS selector (`RadarChart`), and through the typed `create_radar_chart` on
//! `ControlBackend`. `WidgetKind::RadarChart` is its own kind rather than a
//! `chart_type` token, because its data model is series-over-dimensions.

use core::cell::RefCell;
use core::fmt::Write as _;
use rust_widgets::compat::{lock, Arc, Mutex};
use rust_widgets::impl_draw_bridge;

use rust_widgets::core::{deg_to_rad, Color, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::{RenderContext, TEXT_FIT_MARGIN};
use rust_widgets::signal::Signal1;
use rust_widgets::style::{MotionSlot, PropertyDriver};
use rust_widgets::widget::capability::coercion::expect_bool;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::companions::{Legend, LegendEntry};
use rust_widgets::widget::metrics::role_font;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};

thread_local! {
    /// Reused ring-value label buffer (one label per ring per frame).
    static RING_VALUE_SCRATCH: rust_widgets::compat::RefCell<String> =
        const { rust_widgets::compat::RefCell::new(String::new()) };
}
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// The angular start of the first axis, in degrees measured clockwise from
/// 12 o'clock.
///
/// North rather than east because a radar chart is read like a compass rose: the
/// first dimension should be the one directly above the centre, and every
/// documented example of the form does it that way.
const FIRST_AXIS_DEGREES: f32 = 0.0;

/// The six series colours, in `ChartWidget`'s order.
///
/// Duplicated as a constant rather than imported because `ChartWidget::PALETTE` is
/// private to that module; the *order* is what matters for consistency, and the
/// comment is what keeps the two from drifting apart unnoticed.
const PALETTE: [Color; 6] = [
    Color::rgb(66, 133, 244),
    Color::rgb(219, 68, 55),
    Color::rgb(244, 180, 0),
    Color::rgb(15, 157, 88),
    Color::rgb(171, 71, 188),
    Color::rgb(0, 172, 193),
];

/// The chart's resolved chrome, so one `style`-then-theme lookup feeds every consumer.
///
/// Five fields because five distinct things are painted; the **series palette is deliberately
/// absent**, because a series colour is data rather than chrome (see [`RadarChart::chrome_colors`]).
#[derive(Debug, Clone, Copy)]
struct RadarChrome {
    /// The plotting surface the polygons are drawn on.
    surface: Color,
    /// The control's own frame.
    border: Color,
    /// The rings and spokes. Weaker than `border`, derived from it.
    grid: Color,
    /// The axis names.
    label: Color,
    /// The "No data" caption.
    placeholder: Color,
    /// The legend's text and the hover read-out's text.
    ///
    /// # Why these are chrome rather than data
    ///
    /// A legend's own words and a hover read-out name what the chart shows; they are not part
    /// of what it plots. They used to be literals (`rgb(70,70,70)` and `rgb(60,60,60)`), which
    /// were the only two places in this control a dark theme still produced dark-on-dark text —
    /// the five colours resolved here simply did not cover them, so the legend and the read-out
    /// bypassed the one derivation every other piece of chrome goes through.
    legend_ink: Color,
    /// The spoke drawn from the centre to the hovered dimension's vertex.
    ///
    /// Chrome, not data: it points at a dimension rather than plotting a value.
    hover_spoke: Color,
}

/// Nudges a text box of `width`×`height` at `(x, y)` back inside `rect`.
///
/// The returned box is the caller's own measured size, moved so it lies within `rect`.
/// A box larger than the control cannot be made to fit by moving, so it is pinned to the
/// control's origin and left for `draw_text_fitted` to fit to the room that remains:
/// the fitting step is the one place that answers "too wide to fit", and duplicating
/// that judgement here would let the two disagree.
fn label_box(x: i32, y: i32, width: i32, height: i32, rect: Rect) -> Rect {
    let max_x = (rect.x + rect.width as i32 - width).max(rect.x);
    let max_y = (rect.y + rect.height as i32 - height).max(rect.y);
    Rect::new(x.clamp(rect.x, max_x), y.clamp(rect.y, max_y), width as u32, height as u32)
}

/// The data-derived values every vertex projection reads, cached per data revision.
///
/// `data_max` scans every series and `axis_maximum` consulted it again for every vertex, so a
/// frame with `s` series over `a` axes scanned the data `s * a + 1` times (SP-101). The ratios are
/// the projection's only data-dependent half — geometry and the entry animation stay per frame —
/// so caching them leaves the painted geometry bit-identical while removing the repeated scans.
#[derive(Debug, Default)]
struct RadarProjection {
    /// The `data_revision` this cache was built for; `None` until the first read.
    revision: Option<u64>,
    /// The shared maximum, or `None` when the data has no positive finite value.
    data_max: Option<f64>,
    /// `series[s][a]`'s clamped `value / axis_max`, index-aligned with `series`.
    ratios: Vec<Vec<f32>>,
}

/// A radar (spider) chart: several series measured against shared dimension axes.
///
/// # Data model
///
/// `axes[i]` names dimension `i`. `series[s][i]` is series `s`'s value on
/// dimension `i`. Every series is plotted against the same axes, so a series
/// shorter than `axes` leaves the trailing dimensions at zero — the honest reading
/// of \"no value supplied\" on a chart where the dimension exists.
pub struct RadarChart {
    base: BaseWidget,
    axes: Vec<String>,
    series: Vec<Vec<f64>>,
    /// Display names, index-aligned with `series`. An empty entry falls back to `Series N`.
    series_names: Vec<String>,
    /// Whether the value rings and the spoke lines are drawn.
    show_grid: bool,
    /// Whether axis names are drawn around the perimeter.
    show_axis_labels: bool,
    /// Whether the legend is drawn.
    show_legend: bool,
    /// The axis index nearest the pointer, or `None` when the pointer is away.
    hovered_axis: Option<usize>,
    /// The `(series, axis)` vertex nearest the pointer.
    hovered_vertex: Option<(usize, usize)>,
    /// Per-series visibility, index-aligned with `series` and short lists treated as visible.
    ///
    /// A hidden series is skipped by the paint and by the hit tests, which is what lets a reader
    /// isolate two overlapping polygons on a crowded chart (SP-55).
    series_visible: Vec<bool>,
    /// Per-axis maximum values. Empty means every axis uses the shared data maximum.
    axis_maxima: Vec<f64>,
    /// The number of concentric value rings.
    ring_count: u32,
    /// Whether polygons grow out from the centre on first paint.
    animate_entry: bool,
    /// The entry animation's progress.
    reveal: PropertyDriver,
    /// Emitted when the pointer's nearest axis changes.
    pub axis_hovered: Signal1<usize>,
    /// Emitted with the axis the pointer left, so a host can withdraw its read-out (W7-21).
    pub axis_unhovered: Signal1<usize>,
    /// Emitted when a series polygon is clicked, carrying the series index.
    pub series_clicked: Signal1<usize>,
    /// Emitted when a `(series, axis)` vertex is hovered or clicked.
    pub vertex_hovered: Signal1<(usize, usize)>,
    /// Emitted with the vertex the pointer left (W7-21).
    pub vertex_unhovered: Signal1<(usize, usize)>,
    /// Emitted when a `(series, axis)` vertex is clicked.
    pub vertex_clicked: Signal1<(usize, usize)>,
    /// Emitted with `(series, visible)` after a series is shown or hidden.
    pub series_visibility_changed: Signal1<(usize, bool)>,
    /// Bumped whenever the data or the axis maxima change, keying the projection cache.
    data_revision: u64,
    /// The cached data maximum and per-vertex projection ratios (SP-101).
    projection: RefCell<RadarProjection>,
    /// Reused polygon-vertex buffer for the paint pass.
    vertices_scratch: RefCell<Vec<Point>>,
    crosshair: Option<crate::engine::chart_surface::ChartCrosshair>,
    /// An attached standard legend; when set it replaces the self-drawn column.
    legend: Option<Legend>,
    /// Bumped whenever the legend rows (names, count, visibility) change.
    legend_revision: u64,
    /// The rows cache for the attached legend and the revision they were built from.
    legend_entries_cache: Option<(u64, rust_widgets::compat::Vec<LegendEntry>)>,
    /// Toggles queued by the attached legend's `series_toggled` signal.
    legend_events: Arc<Mutex<rust_widgets::compat::Vec<(usize, bool)>>>,
}

impl RadarChart {
    /// Creates a radar chart with no axes and no series.
    ///
    /// Defaults: grid on, axis labels on, legend on.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::RadarChart, geometry, "RadarChart"),
            axes: Vec::new(),
            series: Vec::new(),
            series_names: Vec::new(),
            show_grid: true,
            show_axis_labels: true,
            show_legend: true,
            hovered_axis: None,
            hovered_vertex: None,
            crosshair: None,
            series_visible: Vec::new(),
            axis_maxima: Vec::new(),
            ring_count: 4,
            animate_entry: false,
            reveal: PropertyDriver::at(1.0, MotionSlot::Normal),
            axis_hovered: Signal1::new(),
            axis_unhovered: Signal1::new(),
            series_clicked: Signal1::new(),
            vertex_hovered: Signal1::new(),
            vertex_unhovered: Signal1::new(),
            vertex_clicked: Signal1::new(),
            series_visibility_changed: Signal1::new(),
            data_revision: 0,
            projection: RefCell::new(RadarProjection::default()),
            vertices_scratch: RefCell::new(Vec::new()),
            legend: None,
            legend_revision: 0,
            legend_entries_cache: None,
            legend_events: Arc::new(Mutex::new(rust_widgets::compat::Vec::new())),
        }
    }

    /// Marks the projection cache stale after a change to the data or the axis maxima.
    fn invalidate_projection(&mut self) {
        self.data_revision = self.data_revision.wrapping_add(1);
    }

    /// Marks the attached legend's row cache stale after a name/count/visibility change.
    fn invalidate_legend(&mut self) {
        self.legend_revision = self.legend_revision.wrapping_add(1);
    }

    /// Mounts `legend` as this chart's legend, or restores the self-drawn column with `None`.
    ///
    /// The attached legend is checkable, and its `series_toggled` signal drives
    /// [`Self::set_series_visible`]. While one is attached the chart paints it and skips its own
    /// column; the self-drawn path is unchanged when no legend is attached.
    pub fn set_legend(&mut self, legend: Option<Legend>) {
        lock(&self.legend_events).clear();
        let mut legend = legend;
        if let Some(attached) = legend.as_mut() {
            attached.set_checkable(true);
            let events = Arc::clone(&self.legend_events);
            attached.series_toggled.connect(move |value| {
                lock(&events).push(*value);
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
                let label = self
                    .series_name(index)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("Series {}", index + 1));
                LegendEntry::new(label, Self::series_color(index))
                    .with_visible(self.is_series_visible(index))
            })
            .collect()
    }

    /// Brings the attached legend's rows in line with the chart's series and visibility.
    fn sync_legend(&mut self) {
        self.drain_legend_toggles();
        if self.legend.is_none() {
            return;
        }
        let stale = match &self.legend_entries_cache {
            Some((revision, _)) => *revision != self.legend_revision,
            None => true,
        };
        if stale {
            let entries = self.legend_entries();
            self.legend_entries_cache = Some((self.legend_revision, entries));
        }
        let Some((_, desired)) = self.legend_entries_cache.as_ref() else {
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
            let mut events = lock(&self.legend_events);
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

    /// Sets a maximum for each dimension.
    ///
    /// A radar chart compares dimensions with different units (speed, weight, cost), so one
    /// shared maximum flattens every axis whose own range is smaller. An entry of zero or a
    /// non-finite value means "use the shared data maximum" for that axis; a shorter list
    /// leaves the remaining axes shared too.
    pub fn set_axis_maxima(&mut self, maxima: Vec<f64>) {
        if self.axis_maxima == maxima {
            return;
        }
        self.axis_maxima = maxima;
        self.invalidate_projection();
        self.base.request_redraw();
    }

    /// Returns the per-axis maxima as configured.
    pub fn axis_maxima(&self) -> &[f64] {
        &self.axis_maxima
    }

    /// The maximum used to scale `axis`.
    pub fn axis_maximum(&self, axis: usize) -> Option<f64> {
        match self.axis_maxima.get(axis).copied() {
            Some(value) if value.is_finite() && value > 0.0 => Some(value),
            _ => self.data_max(),
        }
    }

    /// Sets the number of concentric value rings (clamped to one through twelve).
    pub fn set_ring_count(&mut self, rings: u32) {
        let rings = rings.clamp(1, 12);
        if self.ring_count == rings {
            return;
        }
        self.ring_count = rings;
        self.base.request_redraw();
    }

    /// Returns the number of concentric value rings.
    pub fn ring_count(&self) -> u32 {
        self.ring_count
    }

    /// Enables the polygon entry animation.
    pub fn set_animate_entry(&mut self, animate: bool) {
        if self.animate_entry == animate {
            return;
        }
        self.animate_entry = animate;
        if animate {
            self.reveal.jump_to(0.0);
            self.reveal.set_target(1.0);
        } else {
            self.reveal.jump_to(1.0);
        }
        self.base.request_redraw();
    }

    /// Returns whether polygons animate in.
    pub fn animate_entry(&self) -> bool {
        self.animate_entry
    }

    /// The `(series, axis)` vertex under the pointer, if any.
    pub fn hovered_vertex(&self) -> Option<(usize, usize)> {
        self.hovered_vertex
    }

    /// Attaches a crosshair companion driven by the hovered vertex.
    pub fn set_crosshair(
        &mut self,
        crosshair: Option<crate::engine::chart_surface::ChartCrosshair>,
    ) {
        self.crosshair = crosshair;
        self.sync_crosshair();
        self.base.request_redraw();
    }

    /// The attached crosshair, when one is mounted.
    pub fn crosshair(&self) -> Option<&crate::engine::chart_surface::ChartCrosshair> {
        self.crosshair.as_ref()
    }

    /// The attached crosshair mutably, when one is mounted.
    pub fn crosshair_mut(&mut self) -> Option<&mut crate::engine::chart_surface::ChartCrosshair> {
        self.crosshair.as_mut()
    }

    fn sync_crosshair(&mut self) {
        let anchor = self.hovered_vertex.and_then(|(series, axis)| {
            let (center, radius) = self.geometry_center_radius()?;
            let ratio = self.projection_ratio(series, axis).unwrap_or(0.0);
            let point = Self::vertex_from_ratio(center, radius, self.axis_angle(axis), ratio);
            let value = self.value_at(series, axis).unwrap_or(0.0);
            Some((point, (axis as f64, value)))
        });
        let Some(crosshair) = self.crosshair.as_mut() else {
            return;
        };
        match anchor {
            Some((point, data)) => crosshair.show_at_data(point, data),
            None => crosshair.hide(),
        }
    }

    /// The radius scale the polygons are drawn at, in `0.0..=1.0`.
    fn reveal_scale(&self) -> f32 {
        if self.animate_entry {
            self.reveal.value()
        } else {
            1.0
        }
    }

    /// Replaces the dimension axes with `axes`.
    ///
    /// At least three axes are needed for a polygon, so fewer than three is
    /// refused and the previous axes are kept: a two-spoke \"radar\" is a line, and
    /// silently drawing one would look like a rendering fault rather than a
    /// rejected input.
    pub fn set_axes(&mut self, axes: Vec<String>) -> bool {
        if axes.len() < 3 {
            return false;
        }
        self.axes = axes;
        self.hovered_axis = None;
        self.invalidate_projection();
        self.base.request_redraw();
        true
    }

    /// Returns the dimension axis labels.
    pub fn axes(&self) -> &[String] {
        &self.axes
    }

    /// Returns the number of dimension axes.
    pub fn axis_count(&self) -> usize {
        self.axes.len()
    }

    /// Replaces every series.
    pub fn set_series(&mut self, series: Vec<Vec<f64>>) {
        self.series = series;
        // A visibility flag belongs to a *position*, and replacing the list keeps the reader's
        // per-position choices where they still address a series.
        self.series_visible.resize(self.series.len(), true);
        self.invalidate_projection();
        self.invalidate_legend();
        self.sync_legend();
        self.base.request_redraw();
    }

    /// Shows or hides series `index`, returning `false` when the index is not a series.
    pub fn set_series_visible(&mut self, index: usize, visible: bool) -> bool {
        if index >= self.series.len() {
            return false;
        }
        if self.series_visible.len() <= index {
            self.series_visible.resize(index + 1, true);
        }
        if self.series_visible[index] == visible {
            return true;
        }
        self.series_visible[index] = visible;
        self.invalidate_legend();
        self.sync_legend();
        self.series_visibility_changed.emit((index, visible));
        self.base.request_redraw();
        true
    }

    /// Whether series `index` is painted; an index past the list answers `false`.
    pub fn is_series_visible(&self, index: usize) -> bool {
        if index >= self.series.len() {
            return false;
        }
        self.series_visible.get(index).copied().unwrap_or(true)
    }

    /// Toggles series `index`, as a legend click does.
    pub fn toggle_series_visible(&mut self, index: usize) -> bool {
        let next = !self.is_series_visible(index);
        self.set_series_visible(index, next)
    }

    /// Returns every series.
    pub fn series(&self) -> &[Vec<f64>] {
        &self.series
    }

    /// Returns the number of series.
    pub fn series_count(&self) -> usize {
        self.series.len()
    }

    /// Returns the series display names as configured.
    ///
    /// Entries are index-aligned with the series and may be shorter; a series with no name still
    /// draws, under the `Series N` fallback.
    pub fn series_names(&self) -> &[String] {
        &self.series_names
    }

    /// Replaces the series display names.
    pub fn set_series_names(&mut self, names: Vec<String>) {
        if self.series_names == names {
            return;
        }
        self.series_names = names;
        self.invalidate_legend();
        self.sync_legend();
        self.base.request_redraw();
    }

    /// Names one series, returning `false` when the index is not a series.
    ///
    /// # Why a name is a separate row from the values
    ///
    /// The legend and the hover read-out had to call every series `Series N`, because the only thing
    /// the chart knew about a series was its values. A name is the one datum the *reader* needs that
    /// the numbers do not carry.
    pub fn set_series_name(&mut self, index: usize, name: impl Into<String>) -> bool {
        if index >= self.series.len() {
            return false;
        }
        if self.series_names.len() <= index {
            self.series_names.resize(index + 1, String::new());
        }
        self.series_names[index] = name.into();
        self.invalidate_legend();
        self.sync_legend();
        self.base.request_redraw();
        true
    }

    /// The display name of series `index`, or `None` when it has none.
    fn series_name(&self, index: usize) -> Option<&str> {
        self.series_names.get(index).map(String::as_str).filter(|name| !name.is_empty())
    }

    /// Adds one series, returning its index.
    pub fn add_series(&mut self, values: Vec<f64>) -> usize {
        let index = self.series.len();
        self.series.push(values);
        self.series_visible.resize(self.series.len(), true);
        self.invalidate_projection();
        self.invalidate_legend();
        self.sync_legend();
        self.base.request_redraw();
        index
    }

    /// Returns the value of `series` on `axis`, or `None` when either index is
    /// unset.
    ///
    /// A series shorter than the axis list reports `None` rather than `0.0`, so a
    /// caller can tell \"no value\" from \"a value of zero\".
    pub fn value_at(&self, series: usize, axis: usize) -> Option<f64> {
        self.series.get(series).and_then(|values| values.get(axis)).copied()
    }

    /// Whether the grid rings and spokes are drawn.
    pub fn show_grid(&self) -> bool {
        self.show_grid
    }

    /// Sets whether the grid rings and spokes are drawn.
    pub fn set_show_grid(&mut self, show: bool) {
        if self.show_grid == show {
            return;
        }
        self.show_grid = show;
        self.base.request_redraw();
    }

    /// Whether axis names are drawn.
    pub fn show_axis_labels(&self) -> bool {
        self.show_axis_labels
    }

    /// Sets whether axis names are drawn.
    pub fn set_show_axis_labels(&mut self, show: bool) {
        if self.show_axis_labels == show {
            return;
        }
        self.show_axis_labels = show;
        self.base.request_redraw();
    }

    /// Whether the legend is drawn.
    pub fn show_legend(&self) -> bool {
        self.show_legend
    }

    /// Sets whether the legend is drawn.
    pub fn set_show_legend(&mut self, show: bool) {
        if self.show_legend == show {
            return;
        }
        self.show_legend = show;
        self.base.request_redraw();
    }

    /// The largest value in the data, or `None` when there is none.
    ///
    /// Every series is scaled against the same maximum so the polygons are
    /// comparable; scaling each series against its own maximum would make a series
    /// of small numbers look identical to one of large numbers.
    fn data_max(&self) -> Option<f64> {
        self.sync_projection();
        self.projection.borrow().data_max
    }

    /// Rebuilds the projection cache when the data revision has moved.
    fn sync_projection(&self) {
        let mut cache = self.projection.borrow_mut();
        if cache.revision == Some(self.data_revision) {
            return;
        }
        let data_max = Self::aggregate_max(&self.series);
        let axis_count = self.axes.len();
        let axis_maxima: Vec<Option<f64>> =
            (0..axis_count).map(|axis| self.resolved_axis_maximum(axis, data_max)).collect();
        let ratios = self
            .series
            .iter()
            .map(|values| {
                axis_maxima
                    .iter()
                    .enumerate()
                    .map(|(axis, maximum)| {
                        let value = values.get(axis).copied().unwrap_or(0.0);
                        maximum.map_or(0.0, |maximum| (value / maximum).clamp(0.0, 1.0) as f32)
                    })
                    .collect()
            })
            .collect();
        *cache = RadarProjection { revision: Some(self.data_revision), data_max, ratios };
    }

    /// The largest finite positive value across every series.
    fn aggregate_max(series: &[Vec<f64>]) -> Option<f64> {
        let max = series
            .iter()
            .flatten()
            .copied()
            .filter(|value| value.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        (max.is_finite() && max > 0.0).then_some(max)
    }

    /// The configured maximum of `axis`, falling back to the shared data maximum.
    fn resolved_axis_maximum(&self, axis: usize, data_max: Option<f64>) -> Option<f64> {
        match self.axis_maxima.get(axis).copied() {
            Some(value) if value.is_finite() && value > 0.0 => Some(value),
            _ => data_max,
        }
    }

    /// The cached projection ratio of `series` on `axis`, or `None` for an unset series.
    fn projection_ratio(&self, series: usize, axis: usize) -> Option<f32> {
        self.sync_projection();
        self.projection.borrow().ratios.get(series).and_then(|row| row.get(axis)).copied()
    }

    /// The geometry the plot is drawn within.
    ///
    /// The legend reserves a strip on the right and the axis labels need room
    /// outside the outermost ring, so the radius is derived from the smallest
    /// usable dimension rather than from the raw rectangle.
    fn geometry_center_radius(&self) -> Option<(Point, u32)> {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return None;
        }
        /// Room outside the outermost ring for the axis labels.
        const LABEL_MARGIN: u32 = 44;
        /// Room on the right for the legend.
        const LEGEND_WIDTH: u32 = 96;
        /// Room below for the legend-free bottom margin.
        const BOTTOM_MARGIN: u32 = 8;

        let legend = if self.show_legend && self.series.len() > 1 { LEGEND_WIDTH } else { 0 };
        let usable_w = rect.width.saturating_sub(LABEL_MARGIN * 2 + legend).max(1);
        let usable_h = rect.height.saturating_sub(LABEL_MARGIN + BOTTOM_MARGIN).max(1);
        let radius = usable_w.min(usable_h) / 2;
        if radius < 8 {
            return None;
        }
        let center = Point::new(
            rect.x + LABEL_MARGIN as i32 + radius as i32,
            rect.y + LABEL_MARGIN as i32 + radius as i32,
        );
        Some((center, radius))
    }

    /// The angle of `axis` in radians, measured clockwise from 12 o'clock.
    fn axis_angle(&self, axis: usize) -> f32 {
        let count = self.axis_count().max(1) as f32;
        let step = 360.0 / count;
        // `-90` converts \"0 degrees = 3 o'clock\" to \"0 degrees = 12 o'clock\".
        deg_to_rad(FIRST_AXIS_DEGREES + step * axis as f32 - 90.0)
    }

    /// The point a series reaches on `axis`, given the plot geometry.
    #[cfg(test)]
    fn vertex(&self, center: Point, radius: u32, angle: f32, value: f64, max: f64) -> Point {
        // Negative values would point backwards past the centre, which a radar
        // chart has no way to show; they are clamped to the centre.
        let ratio = (value / max).clamp(0.0, 1.0) as f32;
        Self::vertex_from_ratio(center, radius, angle, ratio)
    }

    /// The point at `ratio` of the radius, where the ratio comes from the projection cache.
    fn vertex_from_ratio(center: Point, radius: u32, angle: f32, ratio: f32) -> Point {
        let r = radius as f32 * ratio;
        Point::new(center.x + (r * angle.cos()) as i32, center.y + (r * angle.sin()) as i32)
    }

    /// The axis whose spoke is nearest `pos`, when the pointer is in the plot.
    /// The axis nearest `pos`'s bearing from the centre, or `None` when `pos` is outside the
    /// control.
    ///
    /// # Why the containment test comes first
    ///
    /// This used to reduce the point to an *angle* about the centre and snap that to the nearest
    /// spoke, with no rectangle test at all. An angle is defined for every point in the plane, so a
    /// press anywhere on the window -- in a sibling control, on the window's own chrome, in another
    /// window entirely once the point is translated -- still resolved to *some* axis, and the press
    /// arm then reported a series click for a gesture that never touched the chart. `nearest_series`
    /// below cannot catch it either: it picks the closest of a fixed series set with no distance
    /// threshold, so it always answers `Some`.
    ///
    /// The guard therefore belongs here, at the outermost of the two, and it is the same predicate
    /// every other control in the crate uses (`contains_point_with_touch_expansion`, which adds the
    /// device class's touch-target expansion).
    fn axis_at(&self, pos: Point) -> Option<usize> {
        if !self.base.contains_point_with_touch_expansion(pos) {
            return None;
        }
        let (center, _) = self.geometry_center_radius()?;
        if self.axis_count() == 0 {
            return None;
        }
        let dx = (pos.x - center.x) as f32;
        let dy = (pos.y - center.y) as f32;
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        // The pointer's own angle, in the same convention the axes use.
        let pointer = dy.atan2(dx).to_degrees() + 90.0;
        let step = 360.0 / self.axis_count() as f32;
        // Snap to the nearest spoke, wrapping at 360.
        let normalized = ((pointer % 360.0) + 360.0) % 360.0;
        let index = ((normalized + step / 2.0) / step).floor() as usize % self.axis_count();
        Some(index)
    }

    /// Submits one animated frame as damage bounded by the painted box plus the shared
    /// margin, so an animation tick does not bump the global structure generation.
    ///
    /// `bounds` is supplied by [`Self::tick`], because the animation sweep calls `tick`
    /// while it holds the widget registry; passing the rectangle keeps that path from
    /// asking the runtime to read the geometry back. A control that is unmounted falls
    /// back to [`BaseWidget::request_redraw`], which keeps the redraw signal contract for
    /// host-owned controls.
    fn request_frame_repaint(&self, bounds: Option<Rect>) {
        let _ = bounds;
        #[cfg(not(alloc_frugal))]
        {
            if let Some(id) = rust_widgets::widget::runtime::registry_id_of(self.id()) {
                let narrow = rust_widgets::widget::runtime::repaint_mode(id)
                    != rust_widgets::widget::runtime::RepaintMode::Full;
                if narrow || bounds.is_none() {
                    let damage = bounds
                        .or_else(|| {
                            rust_widgets::widget::runtime::painted_box_with_damage_margin(id)
                        })
                        .unwrap_or_else(|| self.damage_bounds());
                    rust_widgets::widget::runtime::request_repaint_rect(id, damage);
                    // The replaced `request_redraw` emitted this signal; keep it.
                    self.base.redraw_requested.emit();
                    return;
                }
            }
        }
        self.base.request_redraw();
    }

    /// This control's own rectangle grown by the shared damage margin.
    fn damage_bounds(&self) -> Rect {
        let rect = self.geometry();
        let margin = rust_widgets::widget::metrics::DAMAGE_MARGIN;
        let offset = margin as i32;
        Rect::new(
            rect.x.saturating_sub(offset),
            rect.y.saturating_sub(offset),
            rect.width.saturating_add(margin).saturating_add(margin),
            rect.height.saturating_add(margin).saturating_add(margin),
        )
    }
}

impl Widget for RadarChart {
    fn capability_name(&self) -> Option<&'static str> {
        Some("radar_chart")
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
        Size::new(
            rust_widgets::widget::metrics::dimensions::RADAR_CHART_DEFAULT_SIZE,
            rust_widgets::widget::metrics::dimensions::RADAR_CHART_DEFAULT_SIZE,
        )
    }

    /// Advances the polygon entry animation.
    fn tick(&mut self, delta_ms: u32) -> bool {
        if !self.animate_entry {
            return false;
        }
        let moving = self.reveal.tick(delta_ms);
        if moving {
            self.request_frame_repaint(Some(self.damage_bounds()));
        }
        moving
    }

    /// Whether the entry animation still owes frames.
    fn is_animating(&self) -> bool {
        self.animate_entry && self.reveal.is_moving()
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
            "series_clicked" => {
                Some(EventSignalRef::mapped("series_clicked", &self.series_clicked, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "axis_hovered" => {
                Some(EventSignalRef::mapped("axis_hovered", &self.axis_hovered, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "axis_unhovered" => {
                Some(EventSignalRef::mapped("axis_unhovered", &self.axis_unhovered, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "vertex_clicked" => {
                Some(EventSignalRef::mapped("vertex_clicked", &self.vertex_clicked, |v| {
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::Int(v.0 as i64),
                            rust_widgets::widget::capability::CapabilityValue::Int(v.1 as i64),
                        ]),
                    )
                }))
            }
            "vertex_hovered" => {
                Some(EventSignalRef::mapped("vertex_hovered", &self.vertex_hovered, |v| {
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::Int(v.0 as i64),
                            rust_widgets::widget::capability::CapabilityValue::Int(v.1 as i64),
                        ]),
                    )
                }))
            }
            "vertex_unhovered" => {
                Some(EventSignalRef::mapped("vertex_unhovered", &self.vertex_unhovered, |v| {
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::Int(v.0 as i64),
                            rust_widgets::widget::capability::CapabilityValue::Int(v.1 as i64),
                        ]),
                    )
                }))
            }
            "series_visibility_changed" => Some(EventSignalRef::mapped(
                "series_visibility_changed",
                &self.series_visibility_changed,
                // `(series index, visible)` — a number and a flag, so the declared shape is `Mixed`.
                |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::Bool(v.1),
                    ]))
                },
            )),
            _ => None,
        }
    }
}

/// `RadarChart`'s property contract.
///
/// The axes and series are lists of strings and numbers, so they are written
/// through `set_axes` / `set_series`; what the property layer reports is the
/// derived counts plus the three display switches, following the same convention
/// `Meter`'s threshold bands and `ScrollArea`'s sticky regions use.
impl WidgetProperties for RadarChart {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "axis_count" => Ok(CapabilityValue::UInt(self.axis_count() as u64)),
            "series_count" => Ok(CapabilityValue::UInt(self.series_count() as u64)),
            "show_grid" => Ok(CapabilityValue::Bool(self.show_grid())),
            "show_axis_labels" => Ok(CapabilityValue::Bool(self.show_axis_labels())),
            "show_legend" => Ok(CapabilityValue::Bool(self.show_legend())),
            "hovered_axis" => Ok(match self.hovered_axis {
                Some(axis) => CapabilityValue::UInt(axis as u64),
                None => CapabilityValue::Null,
            }),
            "series_names" => Ok(CapabilityValue::Tuple(
                self.series_names()
                    .iter()
                    .map(|name| CapabilityValue::String(name.clone()))
                    .collect(),
            )),
            // RW-71: the dimension labels and the sample matrix. The matrix is flattened row by
            // row with `axis_count()` values per series, because the property API has no nested
            // list; the stride is published as `axis_count` so a reader can split it back.
            "axes" => Ok(CapabilityValue::Tuple(
                self.axes().iter().map(|axis| CapabilityValue::String(axis.clone())).collect(),
            )),
            "series" => Ok(CapabilityValue::Tuple(
                self.series()
                    .iter()
                    .flat_map(|series| series.iter())
                    .map(|value| CapabilityValue::Float(*value))
                    .collect(),
            )),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "show_grid" => {
                self.set_show_grid(expect_bool(value)?);
                Ok(())
            }
            "show_axis_labels" => {
                self.set_show_axis_labels(expect_bool(value)?);
                Ok(())
            }
            "show_legend" => {
                self.set_show_legend(expect_bool(value)?);
                Ok(())
            }
            "series_names" => {
                let names = rust_widgets::widget::capability::coercion::expect_string_list(value)?;
                self.set_series_names(names);
                Ok(())
            }
            "axes" => {
                let axes = rust_widgets::widget::capability::coercion::expect_string_list(value)?;
                if axes.is_empty() {
                    // The fresh state has no axes, and clearing back to it is the honest
                    // round-trip of the declared default. `set_axes` refuses fewer than three
                    // because a polygon needs them, so the reset is applied here.
                    self.axes.clear();
                    self.hovered_axis = None;
                    self.invalidate_projection();
                    self.base.request_redraw();
                    Ok(())
                } else if self.set_axes(axes) {
                    Ok(())
                } else {
                    // Fewer than three axes is not a radar chart; the control refuses the shape
                    // rather than drawing a degenerate polygon.
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "series" => {
                let values = rust_widgets::widget::capability::coercion::expect_number_list(value)?;
                let stride = self.axis_count();
                let series = if stride == 0 {
                    if values.is_empty() {
                        Vec::new()
                    } else {
                        // No axes declared yet: one series is the only shape that can be read
                        // back, and the caller can set `axes` first for the intended split.
                        vec![values]
                    }
                } else if values.len() % stride == 0 {
                    values.chunks(stride).map(|chunk| chunk.to_vec()).collect()
                } else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_series(series);
                Ok(())
            }
            // `hovered_axis` is written through the pointer, not through the
            // property layer: a name that could be set to an arbitrary index would
            // claim a hover that is not happening.
            "axis_count" | "series_count" | "hovered_axis" => {
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        // Mirrors `RADAR_CHART_PROPERTIES`.
        property_names_of![
            "axes",
            "series",
            "axis_count",
            "series_count",
            "show_grid",
            "show_axis_labels",
            "show_legend",
            "hovered_axis",
            "series_names",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `radar_chart` publishes.
    ///
    /// `add_series` cannot execute bare: a series is a list of values per axis, and
    /// `add_series` reports the index it appended at, so there is no default the
    /// control could supply without inventing data. The name is valid and the
    /// *argument* is what is missing, which is
    /// [`CapabilityAccessError::OutOfRange`], not `UnknownCommand`. `set_axes` and
    /// `set_series` likewise carry their own payloads.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "add_series" | "set_axes" | "set_series" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl Draw for RadarChart {
    fn draw(&mut self, context: &mut RenderContext) {
        self.sync_legend();
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let chrome = self.chrome_colors();
        context.face_with_gradient_corners(
            rect,
            chrome.surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        rust_widgets::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            chrome.border,
            1,
        );
        // One font derivation for every piece of text the chart paints this frame.
        let font = role_font(self.style(), 10.0);

        let axis_count = self.axis_count();
        let Some(_max) = self.data_max() else {
            self.draw_placeholder(context, rect, &font, &chrome);
            // The panel is already on screen, so a disabled chart still has to recede.
            self.base.paint_disabled_veil(context, rect);
            return;
        };
        let Some((center, radius)) = self.geometry_center_radius() else {
            return;
        };
        if axis_count == 0 {
            self.draw_placeholder(context, rect, &font, &chrome);
            // Same exit as the no-data branch above: the frame and caption are painted.
            self.base.paint_disabled_veil(context, rect);
            return;
        }

        if self.show_grid {
            self.draw_grid(context, center, radius, axis_count, &font, &chrome);
        }
        if self.show_axis_labels {
            self.draw_axis_labels(context, center, radius, axis_count, &font, &chrome);
        }
        // One vertex buffer for every series, owned by the control so its capacity survives
        // between frames.
        let mut vertices = self.vertices_scratch.borrow_mut();
        for series_index in 0..self.series.len() {
            if !self.is_series_visible(series_index) {
                continue;
            }
            self.draw_series(context, center, radius, series_index, &mut vertices);
        }
        // The hovered vertex is marked so the pointer's nearest point is visible before a
        // click commits to it.
        if let Some((series, axis)) = self.hovered_vertex {
            if self.is_series_visible(series) {
                if let Some(value) = self.value_at(series, axis) {
                    let _ = value;
                    let ratio = self.projection_ratio(series, axis).unwrap_or(0.0);
                    let point =
                        Self::vertex_from_ratio(center, radius, self.axis_angle(axis), ratio);
                    context.fill_circle(point, 3, Self::series_color(series));
                    context.draw_circle_stroke(point, 5, chrome.border, 1);
                }
            }
        }
        if self.legend.is_none() && self.show_legend && self.series.len() > 1 {
            self.draw_legend(context, rect, &font, &chrome);
        }
        // The hovered spoke last, so it is legible over every polygon.
        if let Some(axis) = self.hovered_axis {
            self.draw_hover_spoke(context, center, radius, axis, &chrome);
        }
        // Release the vertex scratch before the veil: the veil is a `&self` call that must not
        // run while a `RefCell` borrow of the same control is still held.
        drop(vertices);
        if let Some(legend) = self.legend.as_mut() {
            if legend.is_visible() {
                legend.draw(context);
            }
        }
        if let Some(crosshair) = self.crosshair.as_mut() {
            crosshair.base_mut().set_geometry(rect);
            crosshair.draw(context);
        }
        // A disabled radar refuses hover and selection, so the painted chart must recede (W5-03).
        self.base.paint_disabled_veil(context, rect);
    }
}

impl RadarChart {
    /// The chart's **chrome** colours, resolved once: axe surface, border, grid, label ink and the
    /// empty-state caption.
    ///
    /// # Why the chrome moved off literals
    ///
    /// Every one of these was a literal — a `rgb(255,255,255)` surface, a `rgb(200,200,200)` frame,
    /// a `rgb(225,225,225)` grid and two greys for the ink — so the control painted a **white board
    /// with near-black lettering** on every appearance and `audit_appearance.py` counted it among the
    /// Draw files that read no style at all. The **series palette is deliberately not here**: which
    /// colour identifies which axis polygon is the data's identity, and recolouring it by appearance
    /// would misrepresent it (the exemption `tools/control_color_exemptions.txt` records for
    /// `radar_chart`).
    ///
    /// Precedence mirrors every other panel in the crate: an explicit style wins, then the active
    /// theme's roles, then the literal as the last resort for a build with no theme.
    fn chrome_colors(&self) -> RadarChrome {
        let style = self.style();
        // `palette_shared()` returns a snapshot rather than taking the manager mutex, so there is
        // no guard to hold when `self.style()` is consumed below.
        let themed = rust_widgets::style::palette_shared().map(|colors| {
            (colors.surface_container, colors.outline_variant, colors.foreground, colors.secondary)
        });
        let (surface, divider, ink, muted) = themed.unwrap_or((
            Color::rgb(255, 255, 255),
            Color::rgb(200, 200, 200),
            Color::rgb(90, 90, 90),
            Color::rgb(180, 180, 180),
        ));

        let surface = style.background_color.unwrap_or(surface);
        let ink = style.text_color.unwrap_or(ink);
        let divider = style.border_color.unwrap_or(divider);
        RadarChrome {
            surface,
            border: divider,
            // The grid is a *derivative* of the axes rather than a second token: it must read as
            // weaker than the frame it sits inside on any appearance.
            grid: surface.blend(&divider, 0.55),
            label: ink,
            placeholder: muted,
            // The legend text sits *on* the control's own surface, so it is the same ink the
            // axis names use — one role, two consumers, and no way for the two to disagree.
            legend_ink: ink,
            // A hover spoke points at a dimension, so it belongs with the axis ink rather than
            // with the series colours; a step toward the surface keeps it visibly weaker than
            // the frame while still follows the appearance.
            hover_spoke: ink.blend(&surface, 0.35),
        }
    }

    /// Draws the "no data" caption.
    fn draw_placeholder(
        &self,
        context: &mut RenderContext,
        rect: Rect,
        font: &rust_widgets::core::Font,
        chrome: &RadarChrome,
    ) {
        context.draw_text_fitted_ellipsis(
            rect,
            "No data",
            font,
            chrome.placeholder,
            HorizontalAlignment::Left,
        );
    }

    /// Draws the concentric rings, the spokes and the value scale on the upward axis.
    fn draw_grid(
        &self,
        context: &mut RenderContext,
        center: Point,
        radius: u32,
        axis_count: usize,
        font: &rust_widgets::core::Font,
        chrome: &RadarChrome,
    ) {
        let grid = chrome.grid;
        let rings = self.ring_count.max(1);
        // Rings: one per quarter of the radius, so the gauge reading is easy to
        // estimate. Drawn as polylines through the axis angles, which is what makes
        // them polygons rather than circles — a radar chart's rings are the shapes
        // of the plotted polygons themselves.
        for ring in 1..=rings {
            let ring_radius = radius * ring / rings;
            for axis in 0..axis_count {
                let angle = self.axis_angle(axis);
                let next_angle = self.axis_angle((axis + 1) % axis_count);
                let from = Point::new(
                    center.x + (ring_radius as f32 * angle.cos()) as i32,
                    center.y + (ring_radius as f32 * angle.sin()) as i32,
                );
                let to = Point::new(
                    center.x + (ring_radius as f32 * next_angle.cos()) as i32,
                    center.y + (ring_radius as f32 * next_angle.sin()) as i32,
                );
                context.draw_line_stroke(from, to, grid, 1);
            }
        }
        // Spokes: one per axis, from the centre to the outermost ring.
        for axis in 0..axis_count {
            let angle = self.axis_angle(axis);
            let outer = Point::new(
                center.x + (radius as f32 * angle.cos()) as i32,
                center.y + (radius as f32 * angle.sin()) as i32,
            );
            context.draw_line_stroke(center, outer, grid, 1);
        }
        // Ring values along the first spoke (straight up). A ring's radius is a fraction of the
        // axis maximum, so without a number the reader can only guess the magnitude the rings
        // stand for (SP-54). The first axis is used because it is the one drawn upward, which is
        // where a scale is conventionally read.
        let scale_axis = 0usize;
        if let Some(max) = self.axis_maximum(scale_axis) {
            let angle = self.axis_angle(scale_axis);
            let ink = chrome.label.blend(&chrome.surface, 0.25);
            for ring in 1..=rings {
                if ring == rings {
                    // The outermost ring's value is the axis maximum, which the axis label above
                    // it already states; repeating it crowds the corner.
                    continue;
                }
                let ring_radius = radius * ring / rings;
                let value = max * f64::from(ring) / f64::from(rings);
                let text_point = Point::new(
                    center.x + (ring_radius as f32 * angle.cos()) as i32 + 3,
                    center.y + (ring_radius as f32 * angle.sin()) as i32 - 10,
                );
                RING_VALUE_SCRATCH.with(|cell| {
                    let mut text = cell.borrow_mut();
                    format_ring_value_into(value, &mut text);
                    context.draw_text(text_point, &text, font, ink, HorizontalAlignment::Left);
                });
            }
        }
    }

    /// Draws the axis names just outside the outermost ring.
    fn draw_axis_labels(
        &self,
        context: &mut RenderContext,
        center: Point,
        radius: u32,
        axis_count: usize,
        font: &rust_widgets::core::Font,
        chrome: &RadarChrome,
    ) {
        const LABEL_GAP: u32 = 10;
        let rect = self.base.geometry();
        let label_ink = chrome.label;
        let label_radius = radius + LABEL_GAP;
        for axis in 0..axis_count {
            let Some(label) = self.axes.get(axis) else {
                continue;
            };
            let angle = self.axis_angle(axis);
            let anchor_x = center.x + (label_radius as f32 * angle.cos()) as i32;
            let anchor_y = center.y + (label_radius as f32 * angle.sin()) as i32;
            let metrics = context.measure_text(label, font);
            // Centre the text on the anchor horizontally and on the spoke's vertical
            // position, then clamp the *fitted* box into the control.
            //
            // The anchor sits outside the outermost ring, so on the upward-pointing
            // spokes it lands above the control and on the downward ones below it; a
            // label centred there had half its glyph box outside the widget. Fitting the
            // text to the room the clamp leaves is what keeps a long axis name both inside
            // the control and readable, rather than being clipped away by the raster
            // backend and running off the picture in the SVG one.
            let text_x = anchor_x - metrics.width as i32 / 2;
            // Origin is the glyph box's top edge, so centring on the spoke is half the line
            // box; the removed `+ ascent / 2` sat the label half a line low on the anchor.
            let text_y = anchor_y - metrics.height as i32 / 2;
            // The box is the *measured* width **plus both fit margins**. `draw_text_fitted`
            // insets three pixels at each end, so handing it the bare measured width asks it
            // to fit the label into 6 px less than the label needs — which it answers by
            // truncating to `...`. Every axis label on the census canvas was three dots for
            // exactly that reason, which reads as a broken chart rather than a tight one.
            let margin = TEXT_FIT_MARGIN as i32;
            let bounds = label_box(
                text_x - margin,
                text_y,
                metrics.width as i32 + 2 * margin,
                metrics.height as i32,
                rect,
            );
            context.draw_text_fitted_ellipsis(
                bounds,
                label,
                font,
                label_ink,
                HorizontalAlignment::Left,
            );
        }
    }

    /// Draws one series as a stroked, filled polygon.
    fn draw_series(
        &self,
        context: &mut RenderContext,
        center: Point,
        radius: u32,
        series_index: usize,
        vertices: &mut Vec<Point>,
    ) {
        if self.series.get(series_index).is_none() {
            return;
        }
        let axis_count = self.axis_count();
        if axis_count == 0 {
            return;
        }
        let color = Self::series_color(series_index);
        let scale = self.reveal_scale();
        vertices.clear();
        for axis in 0..axis_count {
            let angle = self.axis_angle(axis);
            // A missing dimension reads as zero, which lands on the centre,
            // matching `value_at` returning `None` for it.
            let ratio = self.projection_ratio(series_index, axis).unwrap_or(0.0);
            let scaled_radius = (radius as f32 * scale).max(0.0) as u32;
            vertices.push(Self::vertex_from_ratio(center, scaled_radius, angle, ratio));
        }

        // Fill first, then stroke: the render context has no filled-polygon
        // primitive, so the fill is a fan of triangles from the centre — exact for a
        // star-shaped polygon, which a radar polygon always is because every vertex
        // lies on a ray from the centre.
        //
        // One radial line per vertex, then one edge per vertex. The previous loop painted
        // `center→from`, `center→to` and `from→to` for every edge, so each radial line was drawn
        // twice (once as the previous edge's `to`, once as this edge's `from`) — twice the ink for
        // the same fan, and the adjacent-segment overlap made the spokes look darker than the rim.
        // One edge per vertex, drawn once. The previous form painted the same data edge twice —
        // once with `draw_line` and again with `draw_line_stroke` — so every polygon's rim was
        // double ink for a single segment (SP-P61). The radial fan stays: it is what reads as a
        // filled area on a renderer with no filled-polygon primitive.
        for vertex in vertices.iter() {
            context.draw_line(center, *vertex, color);
        }
        for axis in 0..axis_count {
            let from = vertices[axis];
            let to = vertices[(axis + 1) % axis_count];
            context.draw_line_stroke(from, to, color, 2);
        }
        for vertex in vertices.iter() {
            context.fill_circle(*vertex, 2, color);
        }
    }

    /// Draws the series legend down the right edge.
    fn draw_legend(
        &self,
        context: &mut RenderContext,
        rect: Rect,
        font: &rust_widgets::core::Font,
        chrome: &RadarChrome,
    ) {
        const SWATCH: u32 = 10;
        const ROW_HEIGHT: i32 = 18;
        // One derivation for the legend's ink, shared with every other piece of chrome.
        let legend_ink = chrome.legend_ink;
        let x = rect.x + rect.width as i32 - 90;
        let mut y = rect.y + 12;
        // One buffer reused across rows: `format!` per series per frame was a fresh
        // allocation for a label that a `write!` renders in place.
        let mut label = String::new();
        for index in 0..self.series.len() {
            // A hidden series' swatch is drawn faded, so the legend states which polygons are off
            // rather than only which ones exist (SP-55).
            let visible = self.is_series_visible(index);
            let swatch = Self::series_color(index);
            context.fill_rect(
                Rect::new(x, y, SWATCH, SWATCH),
                if visible { swatch } else { swatch.with_alpha(50) },
            );
            label.clear();
            match self.series_name(index) {
                Some(name) => label.push_str(name),
                None => {
                    let _ = write!(label, "Series {}", index + 1);
                }
            }
            // The legend strip is fixed at 90 px on the right, so the text is fitted to
            // what remains of it beside the swatch: an unfitted `Series 12` ran past the
            // control's right edge and only the raster backends hid it.
            let text_x = x + SWATCH as i32 + 6;
            let row =
                Rect::new(text_x, y, (rect.x + rect.width as i32 - text_x).max(0) as u32, SWATCH);
            context.draw_text_fitted_ellipsis(
                row,
                label.as_str(),
                font,
                // The legend swatch's ink, taken from the same `chrome_colors()` the rest of
                // the chart's chrome uses. A literal here was the one place a dark theme still
                // produced dark-on-dark text: the five colours `chrome_colors()` resolves
                // (surface, border, grid, label, placeholder) did not include the legend, so
                // this arm bypassed them.
                if visible { legend_ink } else { legend_ink.blend(&chrome.surface, 0.4) },
                HorizontalAlignment::Left,
            );
            y += ROW_HEIGHT;
        }
    }

    /// Draws the hovered axis's spoke emphasised, with its value marked.
    fn draw_hover_spoke(
        &self,
        context: &mut RenderContext,
        center: Point,
        radius: u32,
        axis: usize,
        chrome: &RadarChrome,
    ) {
        if axis >= self.axis_count() {
            return;
        }
        let angle = self.axis_angle(axis);
        let outer = Point::new(
            center.x + (radius as f32 * angle.cos()) as i32,
            center.y + (radius as f32 * angle.sin()) as i32,
        );
        context.draw_line_stroke(center, outer, chrome.hover_spoke, 1);
        // The read-out for every series on this dimension, which is what makes the
        // hover worth doing on a chart whose polygons overlap.
        let font = role_font(self.style(), 9.0);
        let mut text_y = outer.y + 4;
        // One buffer reused across the read-outs, for the same reason as `draw_legend`.
        let mut label = String::new();
        for series_index in 0..self.series.len() {
            // A hidden series is skipped by the paint and by the hit tests; its hover read-out
            // must be skipped too, or a legend-hidden polygon still marks and labels its values.
            if !self.is_series_visible(series_index) {
                continue;
            }
            let Some(value) = self.value_at(series_index, axis) else {
                continue;
            };
            let ratio = self.projection_ratio(series_index, axis).unwrap_or(0.0);
            let marker = Self::vertex_from_ratio(center, radius, angle, ratio);
            context.fill_circle(marker, 4, Self::series_color(series_index));
            label.clear();
            // A named series is identified by its name; an unnamed one keeps the old bare value, so
            // the read-out cannot invent a label the caller did not give it.
            match self.series_name(series_index) {
                Some(name) => {
                    let _ = write!(label, "{name}: {value:.1}");
                }
                None => {
                    let _ = write!(label, "{value:.1}");
                }
            }
            context.draw_text(
                Point { x: outer.x + 4, y: text_y },
                &label,
                &font,
                chrome.legend_ink,
                HorizontalAlignment::Left,
            );
            text_y += 12;
        }
    }

    /// The colour of series `index`, cycling through [`PALETTE`].
    fn series_color(index: usize) -> Color {
        PALETTE[index % PALETTE.len()]
    }
}

impl EventHandler for RadarChart {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // A mounted legend owns its rectangle: forward the pointer there, apply the toggles its
        // `series_toggled` queued, and keep the radar hit paths out of the same press.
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
                let axis = self.axis_at(*pos);
                // Capture the comparison before the assignment: the old `else if` compared the
                // new value with itself, so an axis-only move never repainted (SP-102).
                let axis_changed = axis != self.hovered_axis;
                if axis_changed {
                    self.hovered_axis = axis;
                    if let Some(axis) = axis {
                        self.axis_hovered.emit(axis);
                    }
                }
                let vertex = self.vertex_at(*pos);
                if vertex != self.hovered_vertex {
                    self.hovered_vertex = vertex;
                    if let Some(vertex) = vertex {
                        self.vertex_hovered.emit(vertex);
                    }
                    self.base.request_redraw();
                } else if axis_changed {
                    self.base.request_redraw();
                }
                self.sync_crosshair();
            }
            Event::MouseLeave { .. } => {
                let left_axis = self.hovered_axis.take();
                let left_vertex = self.hovered_vertex.take();
                if let Some(axis) = left_axis {
                    self.axis_unhovered.emit(axis);
                }
                if let Some(vertex) = left_vertex {
                    self.vertex_unhovered.emit(vertex);
                }
                if left_axis.is_some() || left_vertex.is_some() {
                    self.base.request_redraw();
                }
                self.sync_crosshair();
            }
            Event::MousePress { pos, button, .. } if *button == 1 => {
                self.base.set_mouse_pressed(true);
                // The inline legend is an interactive toggle when it is painted. A press there
                // hides or shows the series it names, which is what lets a reader isolate two
                // overlapping polygons (SP-55).
                if let Some(index) = self.legend_entry_at(*pos) {
                    self.toggle_series_visible(index);
                    self.base.clicked.emit();
                    return;
                }
                if let Some(vertex) = self.vertex_at(*pos) {
                    self.vertex_clicked.emit(vertex);
                }
                if let Some(axis) = self.axis_at(*pos) {
                    // The nearest series polygon is reported, so a click on a
                    // chart tells the caller *which* series was aimed at rather
                    // than only which dimension.
                    if let Some(series) = self.nearest_series(axis, *pos) {
                        self.base.clicked.emit();
                        self.series_clicked.emit(series);
                    }
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                self.base.set_mouse_pressed(false);
            }
            _ => {}
        }
    }
}

impl RadarChart {
    /// The series whose vertex is nearest `pos` among those crossing `axis`.
    ///
    /// \"Nearest\" is measured by the vertex the series has on the hovered axis, so
    /// the result is the series whose marker the pointer is closest to — which is
    /// what a caller clicking at a chart expects, and is stable regardless of which
    /// side of the spoke they clicked.
    fn nearest_series(&self, axis: usize, pos: Point) -> Option<usize> {
        let (center, radius) = self.geometry_center_radius()?;
        // No positive data means the polygons are placeholders, so there is no series to pick.
        let _ = self.data_max()?;
        let angle = self.axis_angle(axis);
        let mut best: Option<(usize, i64)> = None;
        for series_index in 0..self.series.len() {
            if !self.is_series_visible(series_index) {
                continue;
            }
            let ratio = self.projection_ratio(series_index, axis).unwrap_or(0.0);
            let vertex = Self::vertex_from_ratio(center, radius, angle, ratio);
            let dx = (vertex.x - pos.x) as i64;
            let dy = (vertex.y - pos.y) as i64;
            // Squared distance, which orders identically to the distance and
            // avoids a square root per series.
            let distance = dx * dx + dy * dy;
            if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                best = Some((series_index, distance));
            }
        }
        best.map(|(index, _)| index)
    }

    /// The vertex nearest `pos`, within a pointer-sized tolerance.
    fn vertex_at(&self, pos: Point) -> Option<(usize, usize)> {
        let (center, radius) = self.geometry_center_radius()?;
        self.data_max()?;
        if !self.base.contains_point_with_touch_expansion(pos) {
            return None;
        }
        let mut best: Option<((usize, usize), i64)> = None;
        for series_index in 0..self.series.len() {
            if !self.is_series_visible(series_index) {
                continue;
            }
            for axis in 0..self.axis_count() {
                let ratio = self.projection_ratio(series_index, axis).unwrap_or(0.0);
                let point = Self::vertex_from_ratio(center, radius, self.axis_angle(axis), ratio);
                let dx = i64::from(point.x - pos.x);
                let dy = i64::from(point.y - pos.y);
                let distance = dx * dx + dy * dy;
                if distance <= 14 * 14 && best.is_none_or(|(_, near)| distance < near) {
                    best = Some(((series_index, axis), distance));
                }
            }
        }
        best.map(|(vertex, _)| vertex)
    }

    /// The legend row under `pos`, when the inline legend is painted.
    fn legend_entry_at(&self, pos: Point) -> Option<usize> {
        if self.legend.is_some() || !self.show_legend || self.series.len() <= 1 {
            return None;
        }
        let rect = self.geometry();
        let x = rect.x + rect.width as i32 - 90;
        const ROW_HEIGHT: i32 = 18;
        let top = rect.y + 12;
        if pos.x < x || pos.y < top {
            return None;
        }
        let row = (pos.y - top) / ROW_HEIGHT;
        let index = row as usize;
        (index < self.series.len()).then_some(index)
    }
}

/// Formats one ring's value for the grid scale.
///
/// Whole numbers stay whole and fractional values keep one decimal, so a scale from `0` to `1`
/// reads `0.25`/`0.5`/`0.75` while a scale from `0` to `100` reads `25`/`50`/`75`.
fn format_ring_value_into(value: f64, out: &mut String) {
    use core::fmt::Write as _;
    out.clear();
    if !value.is_finite() {
        out.push('-');
        return;
    }
    let magnitude = value.abs();
    if magnitude >= 100.0 || (magnitude - magnitude.round()).abs() < 0.05 {
        let _ = write!(out, "{}", magnitude.round() as i64);
    } else {
        let _ = write!(out, "{magnitude:.1}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::render::{PaintBackend, SoftwarePaintBackend};

    /// RW-71: axes and the row-major series carrier round-trip.
    #[test]
    fn axes_and_series_round_trip() {
        use rust_widgets::widget::capability::WidgetProperties;
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        chart
            .set(
                "axes",
                CapabilityValue::Tuple(vec![
                    CapabilityValue::String("a".into()),
                    CapabilityValue::String("b".into()),
                    CapabilityValue::String("c".into()),
                ]),
            )
            .expect("three axes are accepted");
        chart
            .set(
                "series",
                CapabilityValue::Tuple(vec![
                    CapabilityValue::Float(1.0),
                    CapabilityValue::Float(2.0),
                    CapabilityValue::Float(3.0),
                    CapabilityValue::Float(4.0),
                    CapabilityValue::Float(5.0),
                    CapabilityValue::Float(6.0),
                ]),
            )
            .expect("the flattened series are accepted");
        assert_eq!(chart.series(), &[vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]]);
        let CapabilityValue::Tuple(flat) = chart.get("series").expect("readable") else {
            panic!("series must be a tuple");
        };
        assert_eq!(flat.len(), 6);
        // A length that is not a whole number of axes is refused.
        assert!(chart
            .set("series", CapabilityValue::Tuple(vec![CapabilityValue::Float(1.0)]),)
            .is_err());
    }

    fn chart() -> RadarChart {
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        assert!(chart.set_axes(vec![
            "Speed".to_string(),
            "Power".to_string(),
            "Range".to_string(),
            "Comfort".to_string(),
            "Safety".to_string(),
        ]));
        chart.add_series(vec![80.0, 60.0, 90.0, 70.0, 50.0]);
        chart
    }

    /// Renders the chart and returns the RGBA frame.
    fn render(chart: &mut RadarChart, size: Size) -> Vec<u8> {
        let mut backend = SoftwarePaintBackend::new(size, 1.0);
        backend.begin_frame(Color::WHITE);
        let mut context = RenderContext::new(&mut backend);
        chart.draw(&mut context);
        backend.end_frame();
        backend.frame_rgba().to_vec()
    }

    /// Counts pixels near `target`.
    fn count_near(rgba: &[u8], target: (u8, u8, u8)) -> usize {
        const TOLERANCE: i32 = 24;
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| {
                (px[0] as i32 - target.0 as i32).abs() <= TOLERANCE
                    && (px[1] as i32 - target.1 as i32).abs() <= TOLERANCE
                    && (px[2] as i32 - target.2 as i32).abs() <= TOLERANCE
                    && px[3] > 0
            })
            .count()
    }

    /// The chart's plotting surface follows the appearance.
    ///
    /// # The defect this pins
    ///
    /// `draw` filled the whole rectangle with a literal `rgb(255,255,255)` and framed it with a
    /// `rgb(200,200,200)` stroke, so a radar chart painted a **white board** on the dark appearance —
    /// the same shape as `font_preview`'s unthemed panel. The grid and both inks were literals too.
    ///
    /// # What must **not** change
    ///
    /// The series palette stays put: which colour identifies which axis polygon is the data's
    /// identity, and the exemption table records that judgement for this control. The assertion is
    /// therefore about the surface and not about the coloured series at all.
    #[test]
    #[cfg(all(device_profile, feature = "desktop"))]
    fn the_plotting_surface_follows_the_appearance() {
        let _guard = rust_widgets::style::theme_test_guard();
        rust_widgets::widget::census::install_preset_appearances();
        let rect = Rect::new(0, 0, 240, 200);
        let size = Size::new(240, 200);

        let surface_pixel = |appearance| -> (u8, u8, u8) {
            rust_widgets::theme::global_theme_manager().set_appearance(appearance);
            let mut chart = RadarChart::new(rect);
            chart.set_axes(vec!["A".to_string(), "B".to_string(), "C".to_string()]);
            rust_widgets::theme::apply_theme_to_widget(&mut chart);
            let frame = render(&mut chart, size);
            // A point that is **only** the surface: past the frame stroke, past the grid rings and
            // away from every label box. The top-left was tried and rejected by measurement — it lands
            // on the frame stroke, and the grid rings reach further in than they look, so a point near
            // the corner read one of those instead and the assertion passed with the surface restored
            // to white. The bottom strip below the outermost ring is clear of all three.
            let width = size.width as usize;
            let x = 6usize;
            let y = size.height as usize - 3;
            let offset = (y * width + x) * 4;
            let px = &frame[offset..offset + 3];
            (px[0], px[1], px[2])
        };

        let dark = surface_pixel(rust_widgets::theme::AppearanceMode::Dark);
        let light = surface_pixel(rust_widgets::theme::AppearanceMode::Light);
        assert_ne!(
            dark, light,
            "the plotting surface must follow the appearance; both were {dark:?}"
        );
        assert_ne!(
            dark,
            (255, 255, 255),
            "the surface must not be the fixed white the defect used"
        );
    }

    #[test]
    fn radar_chart_creation_defaults() {
        let chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        assert_eq!(chart.kind(), WidgetKind::RadarChart);
        assert_eq!(chart.axis_count(), 0);
        assert_eq!(chart.series_count(), 0);
        assert!(chart.show_grid());
        assert!(chart.show_axis_labels());
        assert!(chart.show_legend());
    }

    #[test]
    fn radar_chart_set_axes_requires_three() {
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        // A two-spoke radar is a line, not a polygon.
        assert!(!chart.set_axes(vec!["A".to_string(), "B".to_string()]));
        assert_eq!(chart.axis_count(), 0, "a refused input must not change state");
        assert!(chart.set_axes(vec!["A".to_string(), "B".to_string(), "C".to_string()]));
        assert_eq!(chart.axis_count(), 3);
    }

    #[test]
    fn radar_chart_value_at_distinguishes_missing_from_zero() {
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        chart.set_axes(vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        chart.add_series(vec![1.0, 0.0]);
        // A supplied zero.
        assert_eq!(chart.value_at(0, 1), Some(0.0));
        // A dimension the series has no value for.
        assert_eq!(chart.value_at(0, 2), None);
        // An unset series.
        assert_eq!(chart.value_at(9, 0), None);
    }

    #[test]
    fn radar_chart_series_count_and_polygon_pixels() {
        let mut chart = chart();
        assert_eq!(chart.series_count(), 1);
        let rgba = render(&mut chart, Size::new(320, 320));
        // Series zero's colour must be on the canvas, which proves the polygon was
        // actually drawn rather than only stored.
        assert!(count_near(&rgba, (66, 133, 244)) > 0);
    }

    /// W11-03: a mounted standard legend toggles a series through the chart's existing
    /// visibility path, and the legend's own entry follows it.
    #[test]
    fn an_attached_legend_toggle_hides_the_series() {
        let mut chart = chart();
        chart.add_series(vec![50.0, 90.0, 60.0, 85.0, 95.0]);
        chart.set_series_names(vec!["First".to_string(), "Second".to_string()]);
        chart.set_legend(Some(rust_widgets::widget::companions::Legend::new(Rect::new(
            0, 0, 120, 60,
        ))));
        {
            let legend = chart.legend().expect("attached");
            assert_eq!(legend.entries().len(), 2);
            assert_eq!(legend.entries()[0].label, "First");
            assert_eq!(legend.entries()[1].label, "Second");
            assert!(legend.entries()[0].visible);
        }
        chart.handle_event(&Event::mouse_press(10, 10, 1));
        assert!(!chart.is_series_visible(0));
        assert!(!chart.legend().expect("attached").entries()[0].visible);
    }

    #[test]
    fn radar_chart_multiple_series_use_distinct_colours() {
        let mut chart = chart();
        chart.add_series(vec![50.0, 90.0, 60.0, 85.0, 95.0]);
        assert_eq!(chart.series_count(), 2);
        let rgba = render(&mut chart, Size::new(320, 320));
        assert!(count_near(&rgba, (66, 133, 244)) > 0, "series zero");
        assert!(count_near(&rgba, (219, 68, 55)) > 0, "series one");
    }

    #[test]
    fn radar_chart_empty_draw_does_not_panic() {
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        let rgba = render(&mut chart, Size::new(320, 320));
        assert!(!rgba.is_empty());
    }

    #[test]
    fn radar_chart_zero_geometry_does_not_panic() {
        let mut chart = chart();
        let rgba = render(&mut chart, Size::new(4, 4));
        assert!(!rgba.is_empty());
    }

    #[test]
    fn radar_chart_axis_hover_emits_nearest_axis() {
        let mut chart = chart();
        let hovered = std::sync::Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
        let sink = hovered.clone();
        chart.axis_hovered.connect(move |axis| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*axis);
            }
        });

        // First axis points straight up from the centre; hovering above the centre
        // must select it.
        let (center, _) = chart.geometry_center_radius().expect("geometry");
        chart.handle_event(&Event::mouse_move(center.x, center.y - 40));
        assert_eq!(*hovered.lock().expect("hover lock poisoned"), vec![0]);
        assert_eq!(chart.get("hovered_axis").unwrap(), CapabilityValue::UInt(0));

        // Leaving clears the hover.
        chart.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });
        assert_eq!(chart.get("hovered_axis").unwrap(), CapabilityValue::Null);
    }

    #[test]
    fn radar_chart_axis_at_centres_on_the_first_spoke() {
        let chart = chart();
        let (center, _) = chart.geometry_center_radius().expect("geometry");
        // Straight up is axis 0; straight right is axis 1 on a five-axis chart
        // (72 degrees per spoke, so 90 degrees is nearest to spoke 1).
        assert_eq!(chart.axis_at(Point::new(center.x, center.y - 30)), Some(0));
        assert_eq!(chart.axis_at(Point::new(center.x + 30, center.y)), Some(1));
        // The exact centre has no direction and therefore no axis.
        assert_eq!(chart.axis_at(center), None);
    }

    #[test]
    fn radar_chart_click_emits_nearest_series() {
        let mut chart = chart();
        chart.add_series(vec![20.0, 20.0, 20.0, 20.0, 20.0]);
        let clicked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
        let sink = clicked.clone();
        chart.series_clicked.connect(move |series| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*series);
            }
        });

        let (center, radius) = chart.geometry_center_radius().expect("geometry");
        let max = chart.data_max().expect("data");
        // Click exactly on series zero's vertex for axis 0.
        let vertex = chart.vertex(center, radius, chart.axis_angle(0), 80.0, max);
        chart.handle_event(&Event::mouse_press(vertex.x, vertex.y, 1));
        assert_eq!(*clicked.lock().expect("click lock poisoned"), vec![0]);
    }

    /// A press that never touched the chart must not report a series click.
    ///
    /// # Why this is the test the geometry assertion above could not replace
    ///
    /// `axis_at` used to reduce the point to an *angle* about the centre with no rectangle test. An
    /// angle exists for every point in the plane, so a press in a sibling control -- or on the
    /// window chrome -- still resolved to *some* axis, and `nearest_series` then answered `Some`
    /// because it picks the closest of a fixed set with no distance threshold. The vertex test above
    /// cannot see that: it presses *inside*, where both the old and the new code agree.
    ///
    /// The point is chosen well outside on every side, because "outside" was not previously
    /// distinguished from "inside" in any direction: the old guard had no x bound, no y bound and no
    /// radius test.
    #[test]
    fn a_press_outside_the_chart_reports_no_series() {
        let mut chart = chart();
        chart.add_series(vec![20.0, 20.0, 20.0, 20.0, 20.0]);
        let clicks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sink = clicks.clone();
        chart.series_clicked.connect(move |_| {
            sink.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });

        let rect = chart.geometry();
        // One point just outside each edge and one far away, so a guard on a single side would not
        // pass this.
        let outside = [
            Point::new(rect.x - 40, rect.y + rect.height as i32 / 2),
            Point::new(rect.x + rect.width as i32 + 40, rect.y + rect.height as i32 / 2),
            Point::new(rect.x + rect.width as i32 / 2, rect.y - 40),
            Point::new(rect.x + rect.width as i32 / 2, rect.y + rect.height as i32 + 40),
            Point::new(5000, 5000),
        ];
        for point in outside {
            assert_eq!(
                chart.axis_at(point),
                None,
                "a point outside the control at {point:?} must resolve to no axis"
            );
            chart.handle_event(&Event::mouse_press(point.x, point.y, 1));
        }
        assert_eq!(
            clicks.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "a press outside the chart emitted a series click"
        );
    }

    #[test]
    fn radar_chart_display_switches_round_trip() {
        let mut chart = chart();
        for name in ["show_grid", "show_axis_labels", "show_legend"] {
            chart.set(name, CapabilityValue::Bool(false)).unwrap();
            assert_eq!(chart.get(name).unwrap(), CapabilityValue::Bool(false));
            chart.set(name, CapabilityValue::Bool(true)).unwrap();
            assert_eq!(chart.get(name).unwrap(), CapabilityValue::Bool(true));
        }
        assert!(chart.set("show_grid", CapabilityValue::UInt(1)).is_err());
    }

    #[test]
    fn radar_chart_derived_properties_are_read_only() {
        let mut chart = chart();
        for name in ["axis_count", "series_count", "hovered_axis"] {
            assert_eq!(
                chart.set(name, CapabilityValue::UInt(1)),
                Err(CapabilityAccessError::ReadOnlyProperty),
                "{name} must be read-only"
            );
        }
        assert_eq!(chart.get("axis_count").unwrap(), CapabilityValue::UInt(5));
        assert_eq!(chart.get("series_count").unwrap(), CapabilityValue::UInt(1));
    }

    #[test]
    fn radar_chart_hidden_grid_removes_grid_pixels() {
        // # Why this asserts on the two frames rather than on a probed colour
        //
        // The first version counted pixels near the literal `(225,225,225)` — the grid's colour when
        // this test was written. The grid is **derived** from the chrome palette now, so that literal
        // names nothing and both counts collapsed to the background (`100149 vs 100149`). Probing the
        // derived colour instead was tried and also wrong (`0 vs 101425`): the strokes are rasterised
        // with coverage, so almost no pixel equals the stroke colour exactly. Both failures are the
        // same lesson — **counting pixels of one colour is a fragile probe for "a set of lines was
        // drawn"**. Comparing the two whole frames states the intent directly: turning the grid off
        // must change the picture, and turning it back on must restore it.
        let size = Size::new(320, 320);
        let mut with_grid = chart();
        with_grid.set_show_axis_labels(false);
        let painted = render(&mut with_grid, size);

        let mut without_grid = chart();
        without_grid.set_show_axis_labels(false);
        without_grid.set_show_grid(false);
        let bare = render(&mut without_grid, size);

        assert_ne!(painted.len(), 0);
        assert_eq!(painted.len(), bare.len(), "both renders cover the same surface");
        let differing = painted
            .as_chunks::<4>()
            .0
            .iter()
            .zip(bare.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            differing > 0,
            "turning the grid off must change the picture; the two renders were identical"
        );
    }

    #[test]
    fn radar_chart_series_shorter_than_axes_reads_as_zero() {
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        chart.set_axes(vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        // Only two of three dimensions supplied.
        chart.add_series(vec![10.0, 20.0]);
        let rgba = render(&mut chart, Size::new(320, 320));
        assert!(!rgba.is_empty());
        assert_eq!(chart.value_at(0, 2), None);
    }

    #[test]
    fn series_names_replace_the_generic_legend_label() {
        let mut chart = chart();
        assert_eq!(chart.series_name(0), None);
        assert!(chart.set_series_name(0, "Current"));
        assert_eq!(chart.series_name(0), Some("Current"));
        assert!(!chart.set_series_name(9, "Missing"), "there is no series 9");

        // The property is the same row, as a list of strings.
        chart
            .set(
                "series_names",
                CapabilityValue::Tuple(vec![CapabilityValue::String("Current".to_string())]),
            )
            .expect("a string list is accepted");
        assert_eq!(chart.get("series_names").unwrap(), {
            CapabilityValue::Tuple(vec![CapabilityValue::String("Current".to_string())])
        });
    }

    /// A recorder that keeps every render command, so the paint's line count is observable.
    struct Recorder {
        commands: Vec<rust_widgets::render::RenderCommand>,
        inner: SoftwarePaintBackend,
    }

    impl PaintBackend for Recorder {
        fn begin_frame(&mut self, clear: Color) {
            self.inner.begin_frame(clear);
        }
        fn end_frame(&mut self) {
            self.inner.end_frame();
        }
        fn execute_command(&mut self, command: &rust_widgets::render::RenderCommand) {
            self.commands.push(command.clone());
            self.inner.execute_command(command);
        }
        fn size(&self) -> Size {
            self.inner.size()
        }
        fn set_size(&mut self, size: Size) {
            self.inner.set_size(size);
        }
        fn dpi_scale(&self) -> f32 {
            self.inner.dpi_scale()
        }
        fn set_dpi_scale(&mut self, scale: f32) {
            self.inner.set_dpi_scale(scale);
        }
        fn measure_text(
            &self,
            text: &str,
            font: &rust_widgets::core::Font,
        ) -> rust_widgets::render::TextMetrics {
            self.inner.measure_text(text, font)
        }
        fn shape_text(
            &self,
            text: &str,
            font: &rust_widgets::core::Font,
        ) -> rust_widgets::compat::Rc<rust_widgets::render::ShapedText> {
            self.inner.shape_text(text, font)
        }
        fn frame_rgba(&self) -> &[u8] {
            self.inner.frame_rgba()
        }
        fn apply_render_config(&mut self, config: rust_widgets::render::SoftwareRenderConfig) {
            self.inner.apply_render_config(config)
        }
    }

    /// SP-36: the fan fill paints one radial line per vertex, not one per edge per endpoint.
    ///
    /// The old loop drew `center→from`, `center→to` and `from→to` for every edge, so each radial
    /// line was emitted twice. With the grid, labels, legend and hover all off, one series of `n`
    /// dimensions must therefore emit exactly `2n` plain lines: `n` radials and `n` edges.
    #[test]
    fn fan_fill_draws_each_radial_once() {
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        chart.set_axes(vec!["A".to_string(), "B".to_string(), "C".to_string(), "D".to_string()]);
        chart.add_series(vec![10.0, 20.0, 30.0, 40.0]);
        chart.set_show_grid(false);
        chart.set_show_axis_labels(false);
        chart.set_show_legend(false);

        let mut recorder = Recorder {
            commands: Vec::new(),
            inner: SoftwarePaintBackend::new(Size::new(320, 320), 1.0),
        };
        recorder.begin_frame(Color::WHITE);
        {
            let mut context = RenderContext::new(&mut recorder);
            chart.draw(&mut context);
        }
        recorder.end_frame();

        // The fan is one radial per vertex, and each data edge is stroked **once**. The previous
        // form drew every edge twice (plain and stroked), which is the double ink SP-P61 removed.
        let radials = recorder
            .commands
            .iter()
            .filter(|command| {
                matches!(command, rust_widgets::render::RenderCommand::DrawLine { .. })
            })
            .count();
        let edges = recorder
            .commands
            .iter()
            .filter(|command| {
                matches!(command, rust_widgets::render::RenderCommand::DrawLineStroke { .. })
            })
            .count();
        assert_eq!(radials, 4, "4 dimensions must emit one radial each, got {radials}");
        assert_eq!(edges, 4, "each data edge is stroked exactly once, got {edges}");
    }

    /// SP-101: the projection cache follows the data revision instead of going stale.
    #[test]
    fn projection_cache_tracks_data_and_axis_changes() {
        let mut chart = chart();
        assert_eq!(chart.data_max(), Some(90.0));
        let first = chart.projection_ratio(0, 0).expect("series zero has axis zero");
        assert!((first - (80.0 / 90.0) as f32).abs() < 1e-6, "first ratio was {first}");

        // Replacing the data must rebuild both the maximum and every ratio.
        chart.set_series(vec![vec![10.0, 20.0, 30.0, 40.0, 50.0]]);
        assert_eq!(chart.data_max(), Some(50.0));
        let ratio = chart.projection_ratio(0, 0).expect("series zero still has axis zero");
        assert!((ratio - 0.2).abs() < 1e-6, "ratio after set_series was {ratio}");

        // A per-axis maximum is part of the projection key too.
        chart.set_axis_maxima(vec![100.0]);
        assert_eq!(chart.axis_maximum(0), Some(100.0));
        let ratio =
            chart.projection_ratio(0, 0).expect("the axis maximum did not remove the ratio");
        assert!((ratio - 0.1).abs() < 1e-6, "ratio after set_axis_maxima was {ratio}");

        // Appending a series keeps the cached per-axis maximum but extends the ratios.
        chart.add_series(vec![200.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(chart.data_max(), Some(200.0));
        assert_eq!(chart.axis_maximum(0), Some(100.0));
        let ratio = chart.projection_ratio(1, 0).expect("the appended series is projected");
        assert!((ratio - 1.0).abs() < 1e-6, "an over-max value is clamped to 1.0, got {ratio}");
        assert_eq!(chart.projection_ratio(9, 0), None);
    }

    /// A single-series chart paints no legend, so it must not reserve the legend strip.
    ///
    /// # The defect this pins
    ///
    /// `geometry_center_radius` reserved 96 px for the legend whenever the series list was
    /// non-empty, while the legend itself was painted only for `series.len() > 1`. On a 320x320
    /// single-series chart the ring was 68 px instead of 116 px, centred in a blank band.
    #[test]
    fn a_single_series_chart_reserves_no_legend_strip() {
        let mut chart = chart();
        let (shown_center, shown_radius) =
            chart.geometry_center_radius().expect("the chart has a plot");
        chart.set_show_legend(false);
        let (hidden_center, hidden_radius) =
            chart.geometry_center_radius().expect("the chart has a plot");
        assert_eq!(
            shown_radius, hidden_radius,
            "with one series the legend flag must not change the radius"
        );
        assert_eq!(shown_center, hidden_center, "the centre follows the same predicate");

        // Two series do paint the legend, so the reservation is real there.
        chart.set_show_legend(true);
        chart.add_series(vec![20.0, 30.0, 40.0, 50.0, 60.0]);
        let (_, two_series_radius) =
            chart.geometry_center_radius().expect("the chart still has a plot");
        assert!(
            two_series_radius < shown_radius,
            "a painted legend column must shrink the ring: {two_series_radius} vs {shown_radius}"
        );
    }

    /// The hover spoke marks and reads out only the series the paint actually draws.
    ///
    /// # The defect this pins
    ///
    /// `draw_hover_spoke` walked every series with no visibility check, so a legend-hidden
    /// polygon still got a coloured marker and a value line, contradicting `series_visible`'s
    /// documented contract.
    #[test]
    fn a_hidden_series_paints_no_hover_spoke_marker() {
        let mut chart = RadarChart::new(Rect::new(0, 0, 320, 320));
        chart.set_axes(vec!["A".to_string(), "B".to_string(), "C".to_string(), "D".to_string()]);
        chart.set_series(vec![vec![10.0, 20.0, 30.0, 40.0], vec![40.0, 30.0, 20.0, 10.0]]);
        chart.set_series_visible(1, false);

        let (center, radius) = chart.geometry_center_radius().expect("the chart has a plot");
        let chrome = chart.chrome_colors();
        let mut recorder = Recorder {
            commands: Vec::new(),
            inner: SoftwarePaintBackend::new(Size::new(320, 320), 1.0),
        };
        recorder.begin_frame(Color::WHITE);
        {
            let mut context = RenderContext::new(&mut recorder);
            chart.draw_hover_spoke(&mut context, center, radius, 0, &chrome);
        }
        recorder.end_frame();

        let markers = recorder
            .commands
            .iter()
            .filter(|command| {
                matches!(command, rust_widgets::render::RenderCommand::FillCircle { .. })
            })
            .count();
        let readouts = recorder
            .commands
            .iter()
            .filter(|command| {
                matches!(command, rust_widgets::render::RenderCommand::DrawText { .. })
            })
            .count();
        assert_eq!(markers, 1, "only the visible series gets a marker");
        assert_eq!(readouts, 1, "only the visible series gets a value read-out");
    }
}
