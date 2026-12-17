// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `Plot2D` — the widget-layer container for the composable 2D plot model.

use rust_widgets::compat::{lock, Arc, Mutex};
use rust_widgets::core::{Point, Rect, Size};
use rust_widgets::data_binding::Binding;
use rust_widgets::event::{key_codes, Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{ConnectionScope, Signal1};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::companions::{
    ChartDataTable, ChartSeriesSnapshot, ChartTooltip, TooltipLine, ZoomStrip,
};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::base::Interval;
use crate::companions::{AxisEdge, AxisPicker};
use crate::engine::adapter::ChartContextAdapter;
use crate::engine::chart_surface::ChartCrosshair;
use crate::engine::legend::PlotLegendItem;
use crate::engine::mapper::PointMapper;
use crate::engine::plot2d::{Plot2D as Plot2DModel, PlotAxis};
use crate::engine::scale_draw::AxisKind;
#[cfg(feature = "interact")]
use crate::interact::PlotInteractions;
use crate::items::CurveItem;

/// Title of the curve item fed by an attached model binding.
const BINDING_SERIES_TITLE: &str = "Bound series";
/// Keyboard pan step as a fraction of the visible span.
const KEYBOARD_PAN_FRACTION: f64 = 0.1;
/// Keyboard zoom factor applied by `+` / `=` (zoom in).
const KEYBOARD_ZOOM_IN: f64 = 0.8;
/// Keyboard zoom factor applied by `-` (zoom out).
const KEYBOARD_ZOOM_OUT: f64 = 1.25;
/// The ASCII key code for `+`.
const KEY_PLUS: u32 = 43;
/// The ASCII key code for `=`, the unshifted half of the zoom-in key.
const KEY_EQUALS: u32 = 61;
/// The ASCII key code for `-`.
const KEY_MINUS: u32 = 45;

/// Scales an interval around its centre, refusing degenerate or non-finite results.
fn scaled_interval(range: Interval, factor: f64) -> Option<Interval> {
    if !range.is_valid() || range.width() <= 0.0 || !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    let centre = range.min + range.width() * 0.5;
    let half = range.width() * factor * 0.5;
    let scaled = Interval::new(centre - half, centre + half);
    (scaled.is_valid()
        && scaled.min.is_finite()
        && scaled.max.is_finite()
        && scaled.width() > f64::EPSILON)
        .then_some(scaled)
}

/// Ties an attached [`ChartDataTable`] to this container.
struct DataTableBinding {
    snapshots: Arc<Mutex<Option<ChartSeriesSnapshot>>>,
    toggles: Arc<Mutex<Vec<usize>>>,
    last_snapshot: ChartSeriesSnapshot,
    _scope: ConnectionScope,
}

/// Ties an attached [`ZoomStrip`] to this container.
struct ZoomStripBinding {
    requests: Arc<Mutex<Option<f32>>>,
    fit_requests: Arc<Mutex<bool>>,
    mirror: Arc<Mutex<Option<f32>>>,
    last_pushed: f32,
    home_x: Interval,
    _scope: ConnectionScope,
}

/// Ties an attached [`AxisPicker`] to this container.
struct AxisPickerBinding {
    assignments: Arc<Mutex<Vec<(usize, AxisEdge)>>>,
    applied: Option<(usize, AxisEdge)>,
    _scope: ConnectionScope,
}

/// A 2D plot control composing items, axes, grid and a legend.
pub struct Plot2D {
    base: BaseWidget,
    model: Plot2DModel,
    crosshair: Option<ChartCrosshair>,
    tooltip: Option<ChartTooltip>,
    data_table: Option<DataTableBinding>,
    zoom_strip: Option<ZoomStripBinding>,
    axis_picker: Option<AxisPickerBinding>,
    binding: Option<crate::binding::ChartSeriesBinding>,
    #[cfg(feature = "interact")]
    interactions: Option<PlotInteractions>,
    last_pointer: Option<Point>,
    last_hovered_item: Option<usize>,
    /// Reused line buffer handed to the attached tooltip on a hover move.
    tooltip_lines: Vec<TooltipLine>,
    /// Emitted with `(x_min, x_max, y_min, y_max)` after the view ranges change.
    pub view_changed: Signal1<(f64, f64, f64, f64)>,
    /// Emitted with the item index under the pointer.
    pub item_hovered: Signal1<usize>,
    /// Emitted with the item index clicked in the plot area.
    pub item_clicked: Signal1<usize>,
    /// The axis ranges last configured through `set_x_axis`/`set_y_axis` or the initial state,
    /// restored by `reset_view`.
    home_x: Interval,
    home_y: Interval,
}

impl Plot2D {
    /// Creates a `Plot2D` control occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let mut model = Plot2DModel::new();
        model.set_title("Plot2D");
        Self {
            base: BaseWidget::new(WidgetKind::Plot2D, geometry, "Plot2D"),
            model,
            crosshair: None,
            tooltip: None,
            data_table: None,
            zoom_strip: None,
            axis_picker: None,
            binding: None,
            #[cfg(feature = "interact")]
            interactions: None,
            last_pointer: None,
            last_hovered_item: None,
            tooltip_lines: Vec::new(),
            view_changed: Signal1::new(),
            item_hovered: Signal1::new(),
            item_clicked: Signal1::new(),
            home_x: Interval::new(0.0, 1.0),
            home_y: Interval::new(0.0, 1.0),
        }
    }

    /// Access to the underlying plot model.
    pub fn model(&self) -> &Plot2DModel {
        &self.model
    }

    /// Mutable access to the underlying plot model.
    pub fn model_mut(&mut self) -> &mut Plot2DModel {
        &mut self.model
    }

    /// The plot title.
    pub fn title(&self) -> &str {
        self.model.title()
    }

    /// Sets the plot title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.model.set_title(title);
    }

    /// Sets the x axis definition.
    pub fn set_x_axis(&mut self, axis: PlotAxis) {
        self.home_x = axis.range;
        self.model.set_x_axis(axis);
        self.emit_view_changed();
    }

    /// Sets the y axis definition.
    pub fn set_y_axis(&mut self, axis: PlotAxis) {
        self.home_y = axis.range;
        self.model.set_y_axis(axis);
        self.emit_view_changed();
    }

    /// Whether the grid is painted.
    pub fn grid_enabled(&self) -> bool {
        self.model.grid_enabled()
    }

    /// Enables or disables the grid.
    pub fn set_grid_enabled(&mut self, enabled: bool) {
        self.model.set_grid_enabled(enabled);
        self.base.request_redraw();
    }

    /// Whether axes are painted.
    pub fn show_axes(&self) -> bool {
        self.model.show_axes()
    }

    /// Enables or disables axis rendering.
    pub fn set_show_axes(&mut self, show: bool) {
        self.model.set_show_axes(show);
        self.base.request_redraw();
    }

    /// Whether the legend region is painted.
    pub fn legend_visible(&self) -> bool {
        self.model.legend_visible()
    }

    /// Enables or disables the legend region.
    pub fn set_legend_visible(&mut self, visible: bool) {
        self.model.set_legend_visible(visible);
        self.base.request_redraw();
    }

    /// The x axis caption.
    pub fn x_label(&self) -> &str {
        &self.model.x_axis().label
    }

    /// Sets the x axis caption.
    pub fn set_x_label(&mut self, label: impl Into<String>) {
        self.model.x_axis_mut().label = label.into();
        self.base.request_redraw();
    }

    /// The y axis caption.
    pub fn y_label(&self) -> &str {
        &self.model.y_axis().label
    }

    /// Sets the y axis caption.
    pub fn set_y_label(&mut self, label: impl Into<String>) {
        self.model.y_axis_mut().label = label.into();
        self.base.request_redraw();
    }

    /// The x axis tick interval count.
    pub fn x_tick_count(&self) -> usize {
        self.model.x_axis().tick_count
    }

    /// Sets the x axis tick interval count.
    pub fn set_x_tick_count(&mut self, count: usize) {
        self.model.x_axis_mut().tick_count = count.max(1);
        self.base.request_redraw();
    }

    /// The y axis tick interval count.
    pub fn y_tick_count(&self) -> usize {
        self.model.y_axis().tick_count
    }

    /// Sets the y axis tick interval count.
    pub fn set_y_tick_count(&mut self, count: usize) {
        self.model.y_axis_mut().tick_count = count.max(1);
        self.base.request_redraw();
    }

    /// The x axis kind (`linear`, `log` or `date`).
    pub fn x_axis_kind(&self) -> AxisKind {
        self.model.x_axis().axis_kind
    }

    /// Sets the x axis kind.
    pub fn set_x_axis_kind(&mut self, kind: AxisKind) {
        self.model.x_axis_mut().axis_kind = kind;
        self.base.request_redraw();
    }

    /// The y axis kind.
    pub fn y_axis_kind(&self) -> AxisKind {
        self.model.y_axis().axis_kind
    }

    /// Sets the y axis kind.
    pub fn set_y_axis_kind(&mut self, kind: AxisKind) {
        self.model.y_axis_mut().axis_kind = kind;
        self.base.request_redraw();
    }

    /// Zooms the view in around its centre.
    pub fn zoom_in(&mut self) -> bool {
        self.zoom_ranges(KEYBOARD_ZOOM_IN)
    }

    /// Zooms the view out around its centre.
    pub fn zoom_out(&mut self) -> bool {
        self.zoom_ranges(KEYBOARD_ZOOM_OUT)
    }

    /// Pans the view by a fraction of its span on each axis.
    pub fn pan_by(&mut self, x_fraction: f64, y_fraction: f64) -> bool {
        self.pan_ranges(x_fraction, y_fraction)
    }

    /// Restores the axis ranges configured when the axes were last set.
    pub fn reset_view(&mut self) -> bool {
        let x = self.set_x_range(self.home_x);
        let y = self.set_y_range(self.home_y);
        x || y
    }

    /// The current view bounds as `(x_min, x_max, y_min, y_max)`.
    pub fn view_bounds(&self) -> (f64, f64, f64, f64) {
        let x = self.model.x_axis().range;
        let y = self.model.y_axis().range;
        (x.min, x.max, y.min, y.max)
    }

    fn emit_view_changed(&self) {
        let (x0, x1, y0, y1) = self.view_bounds();
        self.view_changed.emit((x0, x1, y0, y1));
    }

    /// The visible item whose bounding rectangle contains `data`.
    fn item_at_data(&self, data: (f64, f64)) -> Option<usize> {
        self.model.items().iter().enumerate().find_map(|(index, item)| {
            if !item.is_visible() {
                return None;
            }
            let (x, y, width, height) = item.bounding_rect()?;
            (data.0 >= x && data.0 <= x + width && data.1 >= y && data.1 <= y + height)
                .then_some(index)
        })
    }

    // ── Container-level companion wiring ──

    /// Attaches an interactive legend item that replaces the plain legend painting.
    pub fn attach_legend(&mut self, legend: PlotLegendItem) {
        self.model.attach_legend_item(legend);
        self.base.request_redraw();
    }

    /// Detaches the interactive legend item.
    pub fn detach_legend(&mut self) -> Option<PlotLegendItem> {
        let removed = self.model.detach_legend_item();
        if removed.is_some() {
            self.base.request_redraw();
        }
        removed
    }

    /// Whether an interactive legend item is attached.
    pub fn is_legend_attached(&self) -> bool {
        self.model.is_legend_item_attached()
    }

    /// The attached legend item, when one is mounted.
    pub fn legend_item(&self) -> Option<&PlotLegendItem> {
        self.model.legend_item()
    }

    /// The attached legend item mutably, when one is mounted.
    pub fn legend_item_mut(&mut self) -> Option<&mut PlotLegendItem> {
        self.model.legend_item_mut()
    }

    /// Attaches a crosshair companion; the container drives its position.
    pub fn attach_crosshair(&mut self, crosshair: ChartCrosshair) {
        self.crosshair = Some(crosshair);
        self.base.request_redraw();
    }

    /// Detaches the crosshair companion.
    pub fn detach_crosshair(&mut self) -> Option<ChartCrosshair> {
        let removed = self.crosshair.take();
        if removed.is_some() {
            self.base.request_redraw();
        }
        removed
    }

    /// Whether a crosshair companion is attached.
    pub fn is_crosshair_attached(&self) -> bool {
        self.crosshair.is_some()
    }

    /// The attached crosshair, when one is mounted.
    pub fn crosshair(&self) -> Option<&ChartCrosshair> {
        self.crosshair.as_ref()
    }

    /// The attached crosshair mutably, when one is mounted.
    pub fn crosshair_mut(&mut self) -> Option<&mut ChartCrosshair> {
        self.crosshair.as_mut()
    }

    /// Attaches a standard tooltip that paints the hover read-out.
    pub fn attach_tooltip(&mut self, tooltip: ChartTooltip) {
        self.tooltip = Some(tooltip);
        self.base.request_redraw();
    }

    /// Detaches the standard tooltip.
    pub fn detach_tooltip(&mut self) -> Option<ChartTooltip> {
        let removed = self.tooltip.take();
        if removed.is_some() {
            self.base.request_redraw();
        }
        removed
    }

    /// Whether a standard tooltip is attached.
    pub fn is_tooltip_attached(&self) -> bool {
        self.tooltip.is_some()
    }

    /// The attached tooltip, when one is mounted.
    pub fn tooltip(&self) -> Option<&ChartTooltip> {
        self.tooltip.as_ref()
    }

    /// The attached tooltip mutably, when one is mounted.
    pub fn tooltip_mut(&mut self) -> Option<&mut ChartTooltip> {
        self.tooltip.as_mut()
    }

    /// Follows `table` as this container's data table.
    pub fn attach_data_table(&mut self, table: &mut ChartDataTable) {
        let snapshots = Arc::new(Mutex::new(None));
        table.accept_series_updates(Arc::clone(&snapshots));

        let toggles = Arc::new(Mutex::new(Vec::new()));
        let scope = ConnectionScope::new();
        let sink = Arc::clone(&toggles);
        let redraw = self.base.redraw_requested_signal().clone();
        table.series_toggled.connect_scoped(&scope, move |index| {
            lock(&sink).push(*index);
            redraw.emit();
        });

        let snapshot = self.series_snapshot();
        table.set_from_series(&snapshot.0);
        table.set_visible_series(snapshot.1.clone());
        self.data_table =
            Some(DataTableBinding { snapshots, toggles, last_snapshot: snapshot, _scope: scope });
        self.base.request_redraw();
    }

    /// Stops following the attached data table; its last snapshot stays.
    pub fn detach_data_table(&mut self) {
        if self.data_table.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`ChartDataTable`] is attached.
    pub fn is_data_table_attached(&self) -> bool {
        self.data_table.is_some()
    }

    /// Applies the table's toggles and refreshes its rows when the container changed.
    pub fn poll_data_table(&mut self) -> bool {
        let toggles = match self.data_table.as_ref() {
            Some(binding) => core::mem::take(&mut *lock(&binding.toggles)),
            None => return false,
        };
        let mut changed = false;
        for index in toggles {
            changed |= self.toggle_series_visibility(index);
        }
        let current = self.series_snapshot();
        let differs =
            self.data_table.as_ref().is_some_and(|binding| current != binding.last_snapshot);
        if let Some(binding) = self.data_table.as_mut() {
            if differs {
                *lock(&binding.snapshots) = Some(current.clone());
                binding.last_snapshot = current;
            }
        }
        changed | differs
    }

    /// Follows `strip` as this container's zoom control.
    pub fn attach_zoom_strip(&mut self, strip: &mut ZoomStrip) {
        let requests = Arc::new(Mutex::new(None));
        let fit_requests = Arc::new(Mutex::new(false));
        let mirror = Arc::new(Mutex::new(None));
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();

        let home_x = self.home_x_interval();
        let factor = self.zoom_factor_for(home_x);
        strip.set_zoom(factor);
        strip.accept_zoom_updates(Arc::clone(&mirror));

        let request_sink = Arc::clone(&requests);
        let request_redraw = redraw.clone();
        strip.zoom_requested.connect_scoped(&scope, move |level| {
            *lock(&request_sink) = Some(*level);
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
            home_x,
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
    pub fn poll_zoom_strip(&mut self) -> bool {
        let (request, fit, home_x) = {
            let Some(binding) = self.zoom_strip.as_ref() else {
                return false;
            };
            (
                lock(&binding.requests).take(),
                core::mem::replace(&mut *lock(&binding.fit_requests), false),
                binding.home_x,
            )
        };
        let mut changed = fit || request.is_some();
        if fit {
            changed |= self.set_x_range(home_x);
        }
        if let Some(level) = request {
            changed |= self.apply_zoom_level(level, home_x);
        }
        let factor = self.zoom_factor_for(home_x);
        if let Some(binding) = self.zoom_strip.as_mut() {
            if (factor - binding.last_pushed).abs() > f32::EPSILON {
                *lock(&binding.mirror) = Some(factor);
                binding.last_pushed = factor;
                changed = true;
            }
        }
        changed
    }

    /// Follows `picker` as this container's series-to-edge list.
    pub fn attach_axis_picker(&mut self, picker: &mut AxisPicker) {
        picker.set_series(self.series_names());

        let assignments = Arc::new(Mutex::new(Vec::new()));
        let scope = ConnectionScope::new();
        let sink = Arc::clone(&assignments);
        let redraw = self.base.redraw_requested_signal().clone();
        picker.axis_assigned.connect_scoped(&scope, move |value| {
            lock(&sink).push(*value);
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
        if let Some(binding) = self.axis_picker.as_mut() {
            binding.applied = None;
        }
        true
    }

    /// The `(series, edge)` the attached picker last assigned, or `None`.
    ///
    /// A [`Plot2D`] has one X axis and one Y axis, so it cannot honour a per-series edge;
    /// the report is drained and recorded honestly instead of inventing an axis model.
    pub fn axis_assignment(&self) -> Option<(usize, AxisEdge)> {
        self.axis_picker.as_ref().and_then(|binding| binding.applied)
    }

    /// Follows `binding` as this plot's model source (model → control).
    ///
    /// The initial snapshot is applied immediately; later values are queued by the binding
    /// listener and applied by [`Self::poll_binding`] (called from `draw` and `handle_event`).
    pub fn attach_binding(&mut self, binding: &Binding<crate::binding::ChartSeries>) {
        let initial = binding.get();
        let bridge = crate::binding::ChartSeriesBinding::attach(
            binding,
            "plot2d",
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

    /// Attaches the interaction bundle (wheel zoom, drag pan, rescale and opt-in machines).
    #[cfg(feature = "interact")]
    pub fn attach_interactions(&mut self, interactions: PlotInteractions) {
        self.interactions = Some(interactions);
        self.base.request_redraw();
    }

    /// Detaches the interaction bundle.
    #[cfg(feature = "interact")]
    pub fn detach_interactions(&mut self) -> Option<PlotInteractions> {
        let removed = self.interactions.take();
        if removed.is_some() {
            self.base.request_redraw();
        }
        removed
    }

    /// Whether an interaction bundle is attached.
    #[cfg(feature = "interact")]
    pub fn is_interactions_attached(&self) -> bool {
        self.interactions.is_some()
    }

    /// Whether an interaction bundle is attached, answering `false` when the `interact`
    /// feature is compiled out. The capability property stays readable in that build.
    fn interactions_attached(&self) -> bool {
        #[cfg(feature = "interact")]
        {
            self.interactions.is_some()
        }
        #[cfg(not(feature = "interact"))]
        {
            false
        }
    }

    /// The attached interaction bundle, when one is mounted.
    #[cfg(feature = "interact")]
    pub fn interactions(&self) -> Option<&PlotInteractions> {
        self.interactions.as_ref()
    }

    /// The attached interaction bundle mutably, when one is mounted.
    #[cfg(feature = "interact")]
    pub fn interactions_mut(&mut self) -> Option<&mut PlotInteractions> {
        self.interactions.as_mut()
    }

    /// Builds the series snapshot of all extractable items.
    fn series_snapshot(&self) -> ChartSeriesSnapshot {
        let mut series = Vec::new();
        let mut visible = Vec::new();
        for item in self.model.items() {
            let data = item.series_data();
            if data.is_empty() {
                continue;
            }
            for (name, points) in data {
                let index = series.len();
                series.push((name, points));
                if item.is_visible() {
                    visible.push(index);
                }
            }
        }
        (series, visible)
    }

    /// The series names exposed to the axis picker.
    fn series_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for item in self.model.items() {
            let data = item.series_data();
            if data.is_empty() {
                if let Some(label) = item.legend_label() {
                    if !label.is_empty() && !names.iter().any(|name| name == label) {
                        names.push(label.to_string());
                    }
                }
            } else {
                for (name, _) in data {
                    if !name.is_empty() && !names.iter().any(|existing| existing == &name) {
                        names.push(name);
                    }
                }
            }
        }
        names
    }

    /// Toggles the item owning series `index`, updating its legend entry.
    fn toggle_series_visibility(&mut self, series_index: usize) -> bool {
        let mut cursor = 0usize;
        let mut found = None;
        for (item_index, item) in self.model.items().iter().enumerate() {
            let count = item.series_data().len();
            if count == 0 {
                continue;
            }
            if series_index < cursor + count {
                found = Some((item_index, item.legend_label().map(str::to_string)));
                break;
            }
            cursor += count;
        }
        let Some((item_index, label)) = found else {
            return false;
        };
        let Some(item) = self.model.items_mut().get_mut(item_index) else {
            return false;
        };
        let next = !item.is_visible();
        item.set_visible(next);
        if let Some(label) = label {
            for entry in self.model.legend_mut().entries_mut() {
                if entry.label == label {
                    entry.visible = next;
                    break;
                }
            }
        }
        self.model.sync_legend_item_entries();
        self.base.request_redraw();
        true
    }

    /// The home x range used by zoom-strip levels.
    fn home_x_interval(&self) -> Interval {
        let range = self.model.x_axis().range;
        if range.is_valid() && range.width() > 0.0 {
            return range;
        }
        if let Some((x, _, width, _)) = self.model.total_data_range(true) {
            if width > 0.0 {
                return Interval::new(x, x + width);
            }
        }
        Interval::new(0.0, 1.0)
    }

    /// The zoom factor represented by the current x range over `home`.
    fn zoom_factor_for(&self, home: Interval) -> f32 {
        let current = self.model.x_axis().range.width();
        if current > 0.0 && home.width() > 0.0 {
            (home.width() / current) as f32
        } else {
            1.0
        }
    }

    /// Replaces the x range, reporting whether it changed.
    pub fn set_x_range(&mut self, range: Interval) -> bool {
        if !range.is_valid() || range.width() <= 0.0 {
            return false;
        }
        let current = self.model.x_axis().range;
        if current == range {
            return false;
        }
        self.model.x_axis_mut().range = range;
        self.emit_view_changed();
        self.base.request_redraw();
        true
    }

    /// Replaces the y range, reporting whether it changed.
    pub fn set_y_range(&mut self, range: Interval) -> bool {
        if !range.is_valid() || range.width() <= 0.0 {
            return false;
        }
        let current = self.model.y_axis().range;
        if current == range {
            return false;
        }
        self.model.y_axis_mut().range = range;
        self.emit_view_changed();
        self.base.request_redraw();
        true
    }

    /// Shifts the visible x/y ranges by fractions of their current spans.
    fn pan_ranges(&mut self, x_fraction: f64, y_fraction: f64) -> bool {
        let mut changed = false;
        if x_fraction != 0.0 {
            let range = self.model.x_axis().range;
            if range.is_valid() && range.width() > 0.0 {
                let shift = range.width() * x_fraction;
                changed |= self.set_x_range(Interval::new(range.min + shift, range.max + shift));
            }
        }
        if y_fraction != 0.0 {
            let range = self.model.y_axis().range;
            if range.is_valid() && range.width() > 0.0 {
                let shift = range.width() * y_fraction;
                changed |= self.set_y_range(Interval::new(range.min + shift, range.max + shift));
            }
        }
        changed
    }

    /// Scales the visible x/y ranges around their centre, reporting whether either moved.
    fn zoom_ranges(&mut self, factor: f64) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let x = self.model.x_axis().range;
        let y = self.model.y_axis().range;
        let next_x = scaled_interval(x, factor);
        let next_y = scaled_interval(y, factor);
        let mut changed = false;
        if let Some(range) = next_x {
            if range != x {
                self.model.x_axis_mut().range = range;
                changed = true;
            }
        }
        if let Some(range) = next_y {
            if range != y {
                self.model.y_axis_mut().range = range;
                changed = true;
            }
        }
        if changed {
            self.emit_view_changed();
            self.base.request_redraw();
        }
        changed
    }

    /// Applies one keyboard navigation key, reporting whether the view moved.
    fn handle_keyboard(&mut self, key: u32) -> bool {
        match key {
            key_codes::LEFT => self.pan_ranges(-KEYBOARD_PAN_FRACTION, 0.0),
            key_codes::RIGHT => self.pan_ranges(KEYBOARD_PAN_FRACTION, 0.0),
            key_codes::UP => self.pan_ranges(0.0, KEYBOARD_PAN_FRACTION),
            key_codes::DOWN => self.pan_ranges(0.0, -KEYBOARD_PAN_FRACTION),
            KEY_PLUS | KEY_EQUALS => self.zoom_ranges(KEYBOARD_ZOOM_IN),
            KEY_MINUS => self.zoom_ranges(KEYBOARD_ZOOM_OUT),
            _ => false,
        }
    }

    /// Applies an absolute zoom level over `home`, centred on the current view.
    fn apply_zoom_level(&mut self, level: f32, home: Interval) -> bool {
        if !level.is_finite() || level <= 0.0 {
            return false;
        }
        let base_span = home.width();
        if !base_span.is_finite() || base_span <= 0.0 {
            return false;
        }
        let current = self.model.x_axis().range;
        let centre = current.min + current.width() * 0.5;
        let span = base_span / f64::from(level);
        let next = Interval::new(centre - span * 0.5, centre + span * 0.5);
        self.set_x_range(next)
    }

    /// Drives the crosshair and tooltip from a pointer position.
    ///
    /// The caller supplies the layout's canvas and mapper, so a pointer event builds them once
    /// instead of twice. Events that do not move or press the pointer leave the overlays alone,
    /// and a move whose hovered item, data, anchor and content are unchanged requests no
    /// repaint from either companion.
    fn update_pointer_overlays(&mut self, event: &Event, canvas: Rect, mapper: &PointMapper) {
        match event {
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                self.last_pointer = Some(*pos);
                if canvas.contains_point(*pos) {
                    if let Some(data) = mapper.inv_map(pos.x as f32, pos.y as f32) {
                        let hovered = self.item_at_data(data);
                        if hovered != self.last_hovered_item {
                            self.last_hovered_item = hovered;
                            if let Some(index) = hovered {
                                self.item_hovered.emit(index);
                            }
                        }
                        if let Some(crosshair) = self.crosshair.as_mut() {
                            let unchanged = crosshair.position() == Some(*pos)
                                && crosshair.data_value() == Some(data);
                            if !unchanged {
                                crosshair.show_at_data(*pos, data);
                            }
                        }
                        if self.tooltip.is_some() {
                            let text = hovered
                                .and_then(|index| self.model.items().get(index))
                                .and_then(|item| item.tooltip(data.0, data.1));
                            match text {
                                Some(text) => {
                                    self.tooltip_lines.clear();
                                    self.tooltip_lines.push(TooltipLine::new(text));
                                    if let Some(tooltip) = self.tooltip.as_mut() {
                                        tooltip.show_lines(*pos, &self.tooltip_lines);
                                    }
                                }
                                None => {
                                    self.tooltip_lines.clear();
                                    if let Some(tooltip) = self.tooltip.as_mut() {
                                        tooltip.hide();
                                    }
                                }
                            }
                        }
                    }
                } else {
                    if let Some(crosshair) = self.crosshair.as_mut() {
                        crosshair.hide();
                    }
                    if let Some(tooltip) = self.tooltip.as_mut() {
                        tooltip.hide();
                    }
                }
            }
            Event::MousePress { pos, button: 1, .. } => {
                if canvas.contains_point(*pos) {
                    if let Some(data) = mapper.inv_map(pos.x as f32, pos.y as f32) {
                        if let Some(index) = self.item_at_data(data) {
                            self.item_clicked.emit(index);
                        }
                    }
                }
            }
            Event::MouseLeave { .. } => {
                self.last_pointer = None;
                self.last_hovered_item = None;
                if let Some(crosshair) = self.crosshair.as_mut() {
                    crosshair.hide();
                }
                if let Some(tooltip) = self.tooltip.as_mut() {
                    tooltip.hide();
                }
            }
            _ => {}
        }
    }
}

impl Widget for Plot2D {
    fn capability_name(&self) -> Option<&'static str> {
        Some("plot2d")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(320, 200)
    }

    fn accessible_name(&self) -> String {
        if !self.title().trim().is_empty() {
            return self.title().to_string();
        }
        let tooltip = self.base.tooltip().trim();
        if !tooltip.is_empty() {
            return tooltip.to_string();
        }
        format!("{:?}", self.kind())
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "view_changed" => {
                Some(EventSignalRef::mapped("view_changed", &self.view_changed, |value| {
                    CapabilityValue::Tuple(vec![
                        CapabilityValue::Float(value.0),
                        CapabilityValue::Float(value.1),
                        CapabilityValue::Float(value.2),
                        CapabilityValue::Float(value.3),
                    ])
                }))
            }
            "item_hovered" => {
                Some(EventSignalRef::mapped("item_hovered", &self.item_hovered, |index| {
                    CapabilityValue::UInt(*index as u64)
                }))
            }
            "item_clicked" => {
                Some(EventSignalRef::mapped("item_clicked", &self.item_clicked, |index| {
                    CapabilityValue::UInt(*index as u64)
                }))
            }
            _ => None,
        }
    }
}

fn axis_kind_token(kind: AxisKind) -> &'static str {
    match kind {
        AxisKind::Linear => "linear",
        AxisKind::Log => "log",
        AxisKind::Date => "date",
    }
}

fn axis_kind_from_token(token: &str) -> Option<AxisKind> {
    match token {
        "linear" => Some(AxisKind::Linear),
        "log" => Some(AxisKind::Log),
        "date" => Some(AxisKind::Date),
        _ => None,
    }
}

impl WidgetProperties for Plot2D {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        let (x0, x1, y0, y1) = self.view_bounds();
        match name {
            "title" => Ok(CapabilityValue::String(self.title().to_string())),
            "item_count" => Ok(CapabilityValue::UInt(self.model.item_count() as u64)),
            "grid_enabled" => Ok(CapabilityValue::Bool(self.grid_enabled())),
            "show_axes" => Ok(CapabilityValue::Bool(self.show_axes())),
            "legend_visible" => Ok(CapabilityValue::Bool(self.legend_visible())),
            "x_label" => Ok(CapabilityValue::String(self.x_label().to_string())),
            "y_label" => Ok(CapabilityValue::String(self.y_label().to_string())),
            "x_min" => Ok(CapabilityValue::Float(x0)),
            "x_max" => Ok(CapabilityValue::Float(x1)),
            "y_min" => Ok(CapabilityValue::Float(y0)),
            "y_max" => Ok(CapabilityValue::Float(y1)),
            "x_tick_count" => Ok(CapabilityValue::UInt(self.x_tick_count() as u64)),
            "y_tick_count" => Ok(CapabilityValue::UInt(self.y_tick_count() as u64)),
            "x_axis_kind" => {
                Ok(CapabilityValue::String(axis_kind_token(self.x_axis_kind()).into()))
            }
            "y_axis_kind" => {
                Ok(CapabilityValue::String(axis_kind_token(self.y_axis_kind()).into()))
            }
            "legend_attached" => Ok(CapabilityValue::Bool(self.is_legend_attached())),
            "crosshair_attached" => Ok(CapabilityValue::Bool(self.is_crosshair_attached())),
            "tooltip_attached" => Ok(CapabilityValue::Bool(self.is_tooltip_attached())),
            "data_table_attached" => Ok(CapabilityValue::Bool(self.is_data_table_attached())),
            "zoom_strip_attached" => Ok(CapabilityValue::Bool(self.is_zoom_strip_attached())),
            "axis_picker_attached" => Ok(CapabilityValue::Bool(self.is_axis_picker_attached())),
            "binding_attached" => Ok(CapabilityValue::Bool(self.is_binding_attached())),
            "interactions_attached" => Ok(CapabilityValue::Bool(self.interactions_attached())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "title" => {
                let CapabilityValue::String(title) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_title(title);
                Ok(())
            }
            "grid_enabled" => {
                let CapabilityValue::Bool(enabled) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_grid_enabled(enabled);
                Ok(())
            }
            "show_axes" => {
                let CapabilityValue::Bool(show) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_show_axes(show);
                Ok(())
            }
            "legend_visible" => {
                let CapabilityValue::Bool(visible) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_legend_visible(visible);
                Ok(())
            }
            "x_label" => {
                let CapabilityValue::String(label) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_x_label(label);
                Ok(())
            }
            "y_label" => {
                let CapabilityValue::String(label) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_y_label(label);
                Ok(())
            }
            "x_min" => {
                let CapabilityValue::Float(min) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let range = self.model.x_axis().range;
                if min >= range.max || !min.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                if self.set_x_range(Interval::new(min, range.max)) {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "x_max" => {
                let CapabilityValue::Float(max) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let range = self.model.x_axis().range;
                if max <= range.min || !max.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                if self.set_x_range(Interval::new(range.min, max)) {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "y_min" => {
                let CapabilityValue::Float(min) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let range = self.model.y_axis().range;
                if min >= range.max || !min.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                if self.set_y_range(Interval::new(min, range.max)) {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "y_max" => {
                let CapabilityValue::Float(max) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let range = self.model.y_axis().range;
                if max <= range.min || !max.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                if self.set_y_range(Interval::new(range.min, max)) {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "x_tick_count" => {
                let CapabilityValue::UInt(count) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_x_tick_count(count.max(1) as usize);
                Ok(())
            }
            "y_tick_count" => {
                let CapabilityValue::UInt(count) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_y_tick_count(count.max(1) as usize);
                Ok(())
            }
            "x_axis_kind" => {
                let CapabilityValue::String(token) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let kind = axis_kind_from_token(&token).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_x_axis_kind(kind);
                Ok(())
            }
            "y_axis_kind" => {
                let CapabilityValue::String(token) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let kind = axis_kind_from_token(&token).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_y_axis_kind(kind);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "title",
            "item_count",
            "grid_enabled",
            "show_axes",
            "legend_visible",
            "x_label",
            "y_label",
            "x_min",
            "x_max",
            "y_min",
            "y_max",
            "x_tick_count",
            "y_tick_count",
            "x_axis_kind",
            "y_axis_kind",
            "legend_attached",
            "crosshair_attached",
            "tooltip_attached",
            "data_table_attached",
            "zoom_strip_attached",
            "axis_picker_attached",
            "binding_attached",
            "interactions_attached",
            BASE_PROPERTY_NAMES
        ]
    }

    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "zoom_in" => self.zoom_in().then_some(()).ok_or(CapabilityAccessError::OutOfRange),
            "zoom_out" => self.zoom_out().then_some(()).ok_or(CapabilityAccessError::OutOfRange),
            "pan_left" => self
                .pan_by(-KEYBOARD_PAN_FRACTION, 0.0)
                .then_some(())
                .ok_or(CapabilityAccessError::OutOfRange),
            "pan_right" => self
                .pan_by(KEYBOARD_PAN_FRACTION, 0.0)
                .then_some(())
                .ok_or(CapabilityAccessError::OutOfRange),
            "pan_up" => self
                .pan_by(0.0, KEYBOARD_PAN_FRACTION)
                .then_some(())
                .ok_or(CapabilityAccessError::OutOfRange),
            "pan_down" => self
                .pan_by(0.0, -KEYBOARD_PAN_FRACTION)
                .then_some(())
                .ok_or(CapabilityAccessError::OutOfRange),
            "reset_view" => {
                self.reset_view().then_some(()).ok_or(CapabilityAccessError::OutOfRange)
            }
            _ => self.default_command(name),
        }
    }
}

impl crate::binding::ChartSeriesSink for Plot2D {
    fn apply_chart_series(&mut self, series: &crate::binding::ChartSeries) -> bool {
        let points = series.points().to_vec();
        let unchanged = self.model.items().iter().any(|item| {
            if item.title() != BINDING_SERIES_TITLE || !item.is_visible() {
                return false;
            }
            let data = item.series_data();
            data.len() == 1 && data[0].1 == points
        });
        if unchanged {
            return false;
        }
        let existed = self.model.remove_item(BINDING_SERIES_TITLE).is_some();
        if points.is_empty() {
            return existed;
        }
        self.model.add_item(Box::new(CurveItem::new(BINDING_SERIES_TITLE, points)));
        true
    }
}

impl EventHandler for Plot2D {
    fn handle_event(&mut self, event: &Event) {
        self.poll_data_table();
        self.poll_zoom_strip();
        self.poll_axis_picker();
        self.poll_binding();
        let bounds = self.base.geometry();
        let layout = self.model.layout_in(bounds);
        let canvas = layout.canvas;
        let x_range = self.model.x_axis().range;
        let y_range = self.model.y_axis().range;
        let mapper = PointMapper::new(canvas, x_range, y_range);
        #[cfg(feature = "interact")]
        let mapper = {
            if let Some(interactions) = self.interactions.as_mut() {
                let mut x = x_range;
                let mut y = y_range;
                if interactions.handle_event(event, canvas, &mapper, &mut x, &mut y) {
                    if x != x_range {
                        self.model.x_axis_mut().range = x;
                    }
                    if y != y_range {
                        self.model.y_axis_mut().range = y;
                    }
                    if x != x_range || y != y_range {
                        self.emit_view_changed();
                    }
                    self.base.request_redraw();
                }
                if x != x_range || y != y_range {
                    PointMapper::new(canvas, x, y)
                } else {
                    mapper
                }
            } else {
                mapper
            }
        };
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        if self.model.legend_item_mut().is_some_and(|item| item.handle_event(event)) {
            self.model.sync_from_legend_item();
            self.base.request_redraw();
        }
        match event {
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                let _ = self.handle_keyboard(*key);
            }
            _ => {}
        }
        self.update_pointer_overlays(event, canvas, &mapper);
    }
}

impl Draw for Plot2D {
    fn draw(&mut self, context: &mut RenderContext) {
        self.poll_binding();
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let layout = self.model.layout_in(rect);
        let canvas = layout.canvas;
        if let Some(crosshair) = self.crosshair.as_mut() {
            crosshair.base_mut().set_geometry(canvas);
        }
        if let Some(tooltip) = self.tooltip.as_mut() {
            tooltip.base_mut().set_geometry(rect);
        }
        {
            let mut adapter = ChartContextAdapter::new(context);
            self.model.draw(&mut adapter, rect);
            #[cfg(feature = "interact")]
            if let Some(interactions) = self.interactions.as_ref() {
                let mapper =
                    PointMapper::new(canvas, self.model.x_axis().range, self.model.y_axis().range);
                interactions.draw_overlay(&mut adapter, &mapper);
            }
        }
        if let Some(crosshair) = self.crosshair.as_mut() {
            crosshair.draw(context);
        }
        if let Some(tooltip) = self.tooltip.as_mut() {
            tooltip.draw(context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;
    use crate::engine::item::PlotItem;
    use crate::engine::plot2d::PlotAxis;
    use crate::engine::types::ChartContext;
    use crate::items::CurveItem;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc as StdArc;

    /// A probe item covering the whole data range and reporting a deterministic tooltip.
    struct HoverProbeItem {
        title: String,
        bounds: (f64, f64, f64, f64),
    }

    impl PlotItem for HoverProbeItem {
        fn title(&self) -> &str {
            &self.title
        }
        fn is_visible(&self) -> bool {
            true
        }
        fn set_visible(&mut self, _visible: bool) {}
        fn bounding_rect(&self) -> Option<(f64, f64, f64, f64)> {
            Some(self.bounds)
        }
        fn tooltip(&self, x: f64, y: f64) -> Option<String> {
            Some(format!("{x:.2}, {y:.2}"))
        }
        fn draw(&self, _mapper: &PointMapper, _ctx: &mut dyn ChartContext) {}
    }

    fn hover_widget() -> Plot2D {
        let mut widget = Plot2D::new(Rect::new(0, 0, 300, 200));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
        widget.model_mut().add_item(Box::new(HoverProbeItem {
            title: "probe".into(),
            bounds: (-1.0, -1.0, 20.0, 20.0),
        }));
        widget
    }

    fn canvas_center(widget: &Plot2D) -> Point {
        let layout = widget.model().layout_in(widget.base.geometry());
        Point::new(
            layout.canvas.x + layout.canvas.width as i32 / 2,
            layout.canvas.y + layout.canvas.height as i32 / 2,
        )
    }

    #[test]
    fn plot2d_widget_exposes_title_and_items() {
        let mut widget = Plot2D::new(Rect::new(0, 0, 200, 120));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget
            .model_mut()
            .add_item(Box::new(CurveItem::new("curve", vec![(0.0, 0.0), (5.0, 5.0), (10.0, 1.0)])));
        assert_eq!(widget.title(), "Plot2D");
        assert_eq!(widget.model().item_count(), 1);
        assert_eq!(widget.kind(), WidgetKind::Plot2D);
        assert_eq!(widget.get("item_count").unwrap(), CapabilityValue::UInt(1));
    }

    #[test]
    fn container_companions_attach_and_sync() {
        let mut widget = Plot2D::new(Rect::new(0, 0, 300, 200));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
        widget
            .model_mut()
            .add_item(Box::new(CurveItem::new("signal", vec![(0.0, 0.0), (10.0, 5.0)])));

        let mut table = ChartDataTable::new(Rect::new(0, 0, 200, 120));
        widget.attach_data_table(&mut table);
        assert!(widget.is_data_table_attached());
        assert_eq!(table.series_count(), 1);
        widget.detach_data_table();

        let mut strip = ZoomStrip::new(Rect::new(0, 0, 200, 28));
        widget.attach_zoom_strip(&mut strip);
        assert!(widget.is_zoom_strip_attached());
        strip.zoom_requested.emit(2.0);
        assert!(widget.poll_zoom_strip());
        assert!((widget.model().x_axis().range.width() - 5.0).abs() < 1e-9);
        widget.detach_zoom_strip();

        let mut picker = AxisPicker::new(Rect::new(0, 0, 200, 80));
        widget.attach_axis_picker(&mut picker);
        assert!(widget.is_axis_picker_attached());
        assert_eq!(picker.series_names(), ["signal"]);
        widget.detach_axis_picker();

        let legend = PlotLegendItem::new(crate::engine::legend::LegendModel::new());
        widget.attach_legend(legend);
        assert!(widget.is_legend_attached());
        widget.detach_legend();

        let crosshair = ChartCrosshair::new(Rect::new(0, 0, 300, 200));
        widget.attach_crosshair(crosshair);
        assert!(widget.is_crosshair_attached());
        widget.detach_crosshair();

        let tooltip = ChartTooltip::new(Rect::new(0, 0, 300, 200));
        widget.attach_tooltip(tooltip);
        assert!(widget.is_tooltip_attached());
        widget.detach_tooltip();
    }

    #[test]
    fn unchanged_hover_move_does_not_request_overlay_redraws() {
        let mut widget = hover_widget();
        widget.attach_crosshair(ChartCrosshair::new(Rect::new(0, 0, 300, 200)));
        widget.attach_tooltip(ChartTooltip::new(Rect::new(0, 0, 300, 200)));

        let cross_redraws = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&cross_redraws);
        widget.crosshair().unwrap().base().redraw_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        let tip_redraws = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&tip_redraws);
        widget.tooltip().unwrap().base().redraw_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        let hovered_emits = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&hovered_emits);
        widget.item_hovered.connect(move |_index| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        let pos = canvas_center(&widget);
        let event = Event::MouseMove { pos };
        widget.handle_event(&event);
        assert_eq!(cross_redraws.load(Ordering::SeqCst), 1);
        assert_eq!(tip_redraws.load(Ordering::SeqCst), 1);
        assert_eq!(hovered_emits.load(Ordering::SeqCst), 1);
        assert!(widget.tooltip().unwrap().is_visible());

        widget.handle_event(&event);
        assert_eq!(
            cross_redraws.load(Ordering::SeqCst),
            1,
            "same hover must not redraw the crosshair"
        );
        assert_eq!(tip_redraws.load(Ordering::SeqCst), 1, "same hover must not redraw the tooltip");
        assert_eq!(hovered_emits.load(Ordering::SeqCst), 1, "hovered item is unchanged");

        let moved = Point::new(pos.x + 3, pos.y + 3);
        widget.handle_event(&Event::MouseMove { pos: moved });
        assert_eq!(cross_redraws.load(Ordering::SeqCst), 2, "a different anchor redraws");
        assert_eq!(tip_redraws.load(Ordering::SeqCst), 2, "changed data content redraws");
    }

    #[test]
    fn hover_reuses_the_tooltip_line_buffer_across_moves() {
        let mut widget = hover_widget();
        widget.attach_tooltip(ChartTooltip::new(Rect::new(0, 0, 300, 200)));
        let pos = canvas_center(&widget);
        widget.handle_event(&Event::MouseMove { pos });
        let buffer = widget.tooltip_lines.as_ptr();
        let capacity = widget.tooltip_lines.capacity();
        assert_eq!(widget.tooltip_lines.len(), 1);
        assert!(capacity > 0);
        let first_text = widget.tooltip().unwrap().content()[0].text.clone();

        let moved = Point::new(pos.x + 5, pos.y + 5);
        widget.handle_event(&Event::MouseMove { pos: moved });
        assert_eq!(widget.tooltip_lines.as_ptr(), buffer, "the line Vec allocation is reused");
        assert_eq!(widget.tooltip_lines.capacity(), capacity);
        assert_eq!(widget.tooltip_lines.len(), 1);
        assert_ne!(widget.tooltip().unwrap().content()[0].text, first_text);
    }

    #[test]
    fn non_pointer_events_leave_pointer_overlays_untouched() {
        let mut widget = hover_widget();
        widget.attach_crosshair(ChartCrosshair::new(Rect::new(0, 0, 300, 200)));
        widget.attach_tooltip(ChartTooltip::new(Rect::new(0, 0, 300, 200)));
        let pos = canvas_center(&widget);
        widget.handle_event(&Event::MouseMove { pos });
        assert!(widget.crosshair().unwrap().is_visible());
        assert!(widget.tooltip().unwrap().is_visible());

        let cross_redraws = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&cross_redraws);
        widget.crosshair().unwrap().base().redraw_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        let tip_redraws = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&tip_redraws);
        widget.tooltip().unwrap().base().redraw_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        widget.handle_event(&Event::KeyPress { key: 65, modifiers: 0 });
        assert_eq!(cross_redraws.load(Ordering::SeqCst), 0);
        assert_eq!(tip_redraws.load(Ordering::SeqCst), 0);
        assert_eq!(widget.crosshair().unwrap().position(), Some(pos));
        assert!(widget.tooltip().unwrap().is_visible());
    }

    #[test]
    fn plot2d_keyboard_navigation_pans_and_zooms_when_focused() {
        use rust_widgets::event::FocusReason;

        let mut widget = Plot2D::new(Rect::new(0, 0, 300, 200));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
        let views = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&views);
        widget.view_changed.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        // Unfocused key presses are ignored.
        widget.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(widget.view_bounds(), (0.0, 10.0, 0.0, 10.0));
        assert_eq!(views.load(Ordering::SeqCst), 0);

        widget.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        let redraws = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&redraws);
        widget.base.redraw_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        widget.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(widget.view_bounds(), (1.0, 11.0, 0.0, 10.0));
        widget.handle_event(&Event::KeyPress { key: key_codes::UP, modifiers: 0 });
        assert_eq!(widget.view_bounds(), (1.0, 11.0, 1.0, 11.0));
        assert_eq!(views.load(Ordering::SeqCst), 2);

        // '+' / '=' zoom in around the view centre; '-' zooms out.
        widget.handle_event(&Event::KeyPress { key: KEY_PLUS, modifiers: 0 });
        let zoomed_in = widget.view_bounds();
        assert!((zoomed_in.1 - zoomed_in.0 - 8.0).abs() < 1e-9);
        assert!((zoomed_in.3 - zoomed_in.2 - 8.0).abs() < 1e-9);
        widget.handle_event(&Event::KeyPress { key: KEY_EQUALS, modifiers: 0 });
        let zoomed_again = widget.view_bounds();
        assert!((zoomed_again.1 - zoomed_again.0 - 6.4).abs() < 1e-9);
        widget.handle_event(&Event::KeyPress { key: KEY_MINUS, modifiers: 0 });
        let zoomed_out = widget.view_bounds();
        assert!((zoomed_out.1 - zoomed_out.0 - 8.0).abs() < 1e-9);
        assert!((zoomed_out.3 - zoomed_out.2 - 8.0).abs() < 1e-9);
        assert_eq!(views.load(Ordering::SeqCst), 5);
        assert!(redraws.load(Ordering::SeqCst) > 0);
    }

    #[test]
    fn attaching_a_chart_series_binding_feeds_plot2d_and_requests_redraw() {
        use crate::binding::ChartSeries;

        let mut widget = Plot2D::new(Rect::new(0, 0, 300, 200));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
        let binding = Binding::new(ChartSeries::from_points(vec![(0.0, 1.0), (1.0, 3.0)]));
        let redraws = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&redraws);
        widget.base.redraw_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        widget.attach_binding(&binding);
        assert!(widget.is_binding_attached());
        let bound_points = |widget: &Plot2D| -> Vec<(f64, f64)> {
            widget
                .model()
                .items()
                .iter()
                .find(|item| item.title() == BINDING_SERIES_TITLE)
                .and_then(|item| item.series_data().into_iter().next())
                .map(|(_, points)| points)
                .unwrap_or_default()
        };
        assert_eq!(bound_points(&widget), vec![(0.0, 1.0), (1.0, 3.0)]);
        assert!(redraws.load(Ordering::SeqCst) > 0);

        let before = redraws.load(Ordering::SeqCst);
        binding.set(ChartSeries::from_points(vec![(0.0, 2.0), (1.0, 4.0), (2.0, 6.0)]));
        assert!(
            redraws.load(Ordering::SeqCst) > before,
            "a model change asks the control to repaint"
        );
        assert!(widget.poll_binding(), "the queued snapshot is applied");
        assert_eq!(bound_points(&widget), vec![(0.0, 2.0), (1.0, 4.0), (2.0, 6.0)]);
        assert!(!widget.poll_binding(), "an idle binding reports nothing");

        widget.detach_binding();
        assert!(!widget.is_binding_attached());
        binding.set(ChartSeries::from_points(vec![(0.0, 9.0)]));
        assert!(!widget.poll_binding(), "a detached binding is not polled");
    }

    #[cfg(feature = "interact")]
    #[test]
    fn plot2d_widget_feeds_events_to_the_interaction_bundle() {
        let mut widget = Plot2D::new(Rect::new(0, 0, 200, 120));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
        widget.attach_interactions(PlotInteractions::new());
        assert!(widget.is_interactions_attached());
        widget.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert!(widget.model().x_axis().range.width() < 10.0);

        let press = Event::MousePress { pos: Point::new(100, 60), button: 1, modifiers: 0 };
        widget.handle_event(&press);
        let before = widget.model().x_axis().range;
        widget.handle_event(&Event::MouseMove { pos: Point::new(130, 60) });
        assert_ne!(widget.model().x_axis().range, before);
        let release = Event::MouseRelease { pos: Point::new(130, 60), button: 1, modifiers: 0 };
        widget.handle_event(&release);
    }

    #[cfg(feature = "interact")]
    #[test]
    fn plot2d_right_click_and_backspace_rollback_zoom_stack() {
        let mut widget = Plot2D::new(Rect::new(0, 0, 200, 120));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
        widget.attach_interactions(PlotInteractions::new());
        let views = StdArc::new(AtomicUsize::new(0));
        let sink = StdArc::clone(&views);
        widget.view_changed.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        let wheel = Event::Wheel { delta: Point::new(0, 1), modifiers: 0 };
        widget.handle_event(&wheel);
        let first = widget.view_bounds();
        widget.handle_event(&wheel);
        let second = widget.view_bounds();
        assert_ne!(first, second);
        assert_ne!(second, (0.0, 10.0, 0.0, 10.0));
        let before_pop = views.load(Ordering::SeqCst);

        widget.handle_event(&Event::KeyPress {
            key: rust_widgets::event::key_codes::BACKSPACE,
            modifiers: 0,
        });
        assert_eq!(widget.view_bounds(), first, "backspace restores the previous view");
        assert!(views.load(Ordering::SeqCst) > before_pop);

        widget.handle_event(&Event::MousePress {
            pos: Point::new(100, 60),
            button: 3,
            modifiers: 0,
        });
        assert_eq!(widget.view_bounds(), (0.0, 10.0, 0.0, 10.0));
        let after_base = views.load(Ordering::SeqCst);
        widget.handle_event(&Event::MousePress {
            pos: Point::new(100, 60),
            button: 3,
            modifiers: 0,
        });
        assert_eq!(widget.view_bounds(), (0.0, 10.0, 0.0, 10.0));
        assert_eq!(views.load(Ordering::SeqCst), after_base, "an empty stack changes nothing");
    }

    #[cfg(feature = "interact")]
    #[test]
    fn plot2d_dispatches_events_to_drag_point_annotation() {
        use crate::items::DragPointAnnotation;
        use std::sync::{Arc as StdShared, Mutex as StdLock};

        let mut widget = Plot2D::new(Rect::new(0, 0, 200, 120));
        widget.set_x_axis(PlotAxis::new("x", Interval::new(0.0, 10.0)));
        widget.set_y_axis(PlotAxis::new("y", Interval::new(0.0, 10.0)));
        let annotation = DragPointAnnotation::new(5.0, 5.0);
        widget.attach_interactions(PlotInteractions::new().with_drag_point_annotation(annotation));
        let positions = StdShared::new(StdLock::new(Vec::new()));
        let sink = StdShared::clone(&positions);
        widget
            .interactions()
            .and_then(|interactions| interactions.drag_point_annotation())
            .expect("annotation mounted")
            .position_changed
            .connect(move |value| {
                sink.lock().unwrap().push(*value);
            });

        let layout = widget.model().layout_in(widget.base.geometry());
        let canvas = layout.canvas;
        let mapper = PointMapper::new(canvas, Interval::new(0.0, 10.0), Interval::new(0.0, 10.0));
        let (sx, sy) = mapper.map(5.0, 5.0).expect("center maps");
        let (ex, ey) = mapper.map(6.0, 6.0).expect("target maps");
        let start = Point::new(sx.round() as i32, sy.round() as i32);
        let end = Point::new(ex.round() as i32, ey.round() as i32);
        widget.handle_event(&Event::MousePress { pos: start, button: 1, modifiers: 0 });
        widget.handle_event(&Event::MouseMove { pos: end });
        widget.handle_event(&Event::MouseRelease { pos: end, button: 1, modifiers: 0 });

        let emitted = positions.lock().unwrap();
        let last = emitted.last().copied().expect("position_changed emitted");
        assert!((last.0 - 6.0).abs() < 0.2 && (last.1 - 6.0).abs() < 0.2, "last = {last:?}");
        let current = widget
            .interactions()
            .and_then(|interactions| interactions.drag_point_annotation())
            .expect("annotation mounted")
            .position();
        assert!((current.0 - last.0).abs() < 1e-9 && (current.1 - last.1).abs() < 1e-9);
    }
}
