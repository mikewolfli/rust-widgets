// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `Plot2D` — the widget-layer container for the composable 2D plot model.

use rust_widgets::compat::{lock, Arc, Mutex};
use rust_widgets::core::{Point, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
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
#[cfg(feature = "interact")]
use crate::interact::PlotInteractions;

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
    #[cfg(feature = "interact")]
    interactions: Option<PlotInteractions>,
    last_pointer: Option<Point>,
    last_hovered_item: Option<usize>,
    /// Emitted with `(x_min, x_max, y_min, y_max)` after the view ranges change.
    pub view_changed: Signal1<(f64, f64, f64, f64)>,
    /// Emitted with the item index under the pointer.
    pub item_hovered: Signal1<usize>,
    /// Emitted with the item index clicked in the plot area.
    pub item_clicked: Signal1<usize>,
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
            #[cfg(feature = "interact")]
            interactions: None,
            last_pointer: None,
            last_hovered_item: None,
            view_changed: Signal1::new(),
            item_hovered: Signal1::new(),
            item_clicked: Signal1::new(),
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
        self.model.set_x_axis(axis);
        self.emit_view_changed();
    }

    /// Sets the y axis definition.
    pub fn set_y_axis(&mut self, axis: PlotAxis) {
        self.model.set_y_axis(axis);
        self.emit_view_changed();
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
    fn set_x_range(&mut self, range: Interval) -> bool {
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
    fn update_pointer_overlays(&mut self, event: &Event) {
        let bounds = self.base.geometry();
        let layout = self.model.layout_in(bounds);
        let canvas = layout.canvas;
        let mapper = PointMapper::new(canvas, self.model.x_axis().range, self.model.y_axis().range);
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
                            crosshair.show_at_data(*pos, data);
                        }
                        if let Some(tooltip) = self.tooltip.as_mut() {
                            let text = self
                                .model
                                .items()
                                .iter()
                                .filter(|item| item.is_visible())
                                .find_map(|item| {
                                    let (x, y, w, h) = item.bounding_rect()?;
                                    (data.0 >= x
                                        && data.0 <= x + w
                                        && data.1 >= y
                                        && data.1 <= y + h)
                                        .then(|| item.tooltip(data.0, data.1))
                                        .flatten()
                                });
                            match text {
                                Some(text) => {
                                    tooltip.show_at(*pos, vec![TooltipLine::new(text)]);
                                }
                                None => tooltip.hide(),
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

impl WidgetProperties for Plot2D {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title().to_string())),
            "item_count" => Ok(CapabilityValue::UInt(self.model.item_count() as u64)),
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
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["title", "item_count"]
    }
}

impl EventHandler for Plot2D {
    fn handle_event(&mut self, event: &Event) {
        self.poll_data_table();
        self.poll_zoom_strip();
        self.poll_axis_picker();
        let bounds = self.base.geometry();
        let layout = self.model.layout_in(bounds);
        let canvas = layout.canvas;
        let x_range = self.model.x_axis().range;
        let y_range = self.model.y_axis().range;
        let mapper = PointMapper::new(canvas, x_range, y_range);
        #[cfg(feature = "interact")]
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
        }
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        if self.model.legend_item_mut().is_some_and(|item| item.handle_event(event)) {
            self.model.sync_from_legend_item();
            self.base.request_redraw();
        }
        self.update_pointer_overlays(event);
    }
}

impl Draw for Plot2D {
    fn draw(&mut self, context: &mut RenderContext) {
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
    use crate::engine::plot2d::PlotAxis;
    use crate::items::CurveItem;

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
}
