// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `PlotFigure` container around the figure grid model.

use rust_widgets::core::{Color, Point, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, SaveState, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::engine::adapter::ChartContextAdapter;
use crate::figure::axis_alignment::{AlignAxis, AlignMode, AxisAlignmentReport, SubplotAxes};
use crate::figure::grid::FIGURE_GRID_STATE_VERSION;
use crate::figure::plot_figure::{FigureLayoutMode, PlotFigure as PlotFigureModel};
use crate::figure::splitter::{FigureSplitter, SplitOrientation};
use crate::figure::{AxisAlignment, FigureError, FigureGrid};

/// Smallest pair ratio a splitter handle can drag to while keeping both adjacent cells positive.
const SPLITTER_MINIMUM_RATIO: f64 = 0.05;
/// Largest pair ratio a splitter handle can drag to while keeping both adjacent cells positive.
const SPLITTER_MAXIMUM_RATIO: f64 = 0.95;

/// Multi-plot figure control with a proportioned grid and title/footer bands.
pub struct PlotFigure {
    base: BaseWidget,
    model: PlotFigureModel,
    /// Draggable dividers for internal column boundaries (vertical dividers).
    column_splitters: Vec<FigureSplitter>,
    /// Draggable dividers for internal row boundaries (horizontal dividers).
    row_splitters: Vec<FigureSplitter>,
    /// The splitter currently being dragged, as `(orientation, boundary index)`.
    active_drag: Option<(SplitOrientation, usize)>,
    /// The contact currently dragging a splitter through touch input.
    #[cfg(feature = "touch")]
    active_touch: Option<u64>,
    /// Emitted with the activated cell index when a subplot is clicked.
    pub subplot_activated: Signal1<usize>,
}

impl PlotFigure {
    /// Creates a single-cell figure occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let grid = FigureGrid::new(1, 1).expect("1x1 grid is valid");
        let model = PlotFigureModel::new(geometry, grid);
        Self::from_model(geometry, model)
    }

    /// Creates a figure with an explicit grid; falls back to 1x1 when the grid has zero size.
    pub fn with_grid(geometry: Rect, rows: usize, columns: usize) -> Self {
        let grid = FigureGrid::new(rows, columns)
            .unwrap_or_else(|_| FigureGrid::new(1, 1).expect("1x1 grid is valid"));
        let model = PlotFigureModel::new(geometry, grid);
        Self::from_model(geometry, model)
    }

    fn from_model(geometry: Rect, model: PlotFigureModel) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::PlotFigure, geometry, "PlotFigure"),
            model,
            column_splitters: Vec::new(),
            row_splitters: Vec::new(),
            active_drag: None,
            #[cfg(feature = "touch")]
            active_touch: None,
            subplot_activated: Signal1::new(),
        }
    }

    /// Access to the figure model.
    pub fn model(&self) -> &PlotFigureModel {
        &self.model
    }

    /// Mutable access to the figure model.
    pub fn model_mut(&mut self) -> &mut PlotFigureModel {
        &mut self.model
    }

    /// The figure title.
    pub fn title(&self) -> &str {
        self.model.title()
    }

    /// Sets the figure title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.model.set_title(title);
    }

    /// Row proportion weights from the model grid.
    pub fn row_ratios(&self) -> &[f64] {
        self.model.grid().row_ratios()
    }

    /// Column proportion weights from the model grid.
    pub fn column_ratios(&self) -> &[f64] {
        self.model.grid().column_ratios()
    }

    /// Replaces the row ratios and refreshes the draggable splitter geometry.
    pub fn set_row_ratios(&mut self, ratios: Vec<f64>) -> Result<(), FigureError> {
        self.model.grid_mut().set_row_ratios(ratios)?;
        self.sync_splitters();
        self.base.request_redraw();
        Ok(())
    }

    /// Replaces the column ratios and refreshes the draggable splitter geometry.
    pub fn set_column_ratios(&mut self, ratios: Vec<f64>) -> Result<(), FigureError> {
        self.model.grid_mut().set_column_ratios(ratios)?;
        self.sync_splitters();
        self.base.request_redraw();
        Ok(())
    }

    /// Draggable dividers for internal column boundaries, in grid order.
    pub fn column_splitters(&self) -> &[FigureSplitter] {
        &self.column_splitters
    }

    /// Draggable dividers for internal row boundaries, in grid order.
    pub fn row_splitters(&self) -> &[FigureSplitter] {
        &self.row_splitters
    }

    /// Per-cell axis ranges and tick counts used for figure-level alignment.
    pub fn subplot_axes(&self) -> &[SubplotAxes] {
        self.model.subplot_axes()
    }

    /// Replaces one cell's axis ranges and tick counts.
    pub fn set_subplot_axes(&mut self, axes: SubplotAxes) -> Result<(), FigureError> {
        let result = self.model.set_subplot_axes(axes);
        if result.is_ok() {
            self.base.request_redraw();
        }
        result
    }

    /// Aligns every subplot's axis ranges and propagates the result into the model.
    pub fn align_axes(&mut self, axis: AlignAxis, mode: AlignMode) -> Option<AxisAlignmentReport> {
        let report = self.model.align_axes(axis, mode);
        if report.is_some() {
            self.base.request_redraw();
        }
        report
    }

    /// Applies an explicit alignment constraint, including optional uniform tick counts.
    pub fn align_axes_with(&mut self, alignment: &AxisAlignment) -> Option<AxisAlignmentReport> {
        let report = self.model.align_axes_with(alignment);
        if report.is_some() {
            self.base.request_redraw();
        }
        report
    }

    /// Serialises the grid row/column ratios for session restore.
    pub fn save_state(&self) -> Vec<u8> {
        self.model.grid().save_state()
    }

    /// Restores grid ratios from [`Self::save_state`] and refreshes the splitters on success.
    pub fn restore_state(&mut self, state: &[u8]) -> bool {
        if !self.model.grid_mut().restore_state(state) {
            return false;
        }
        self.sync_splitters();
        self.base.request_redraw();
        true
    }

    /// Rebuilds each internal boundary splitter from the current grid ratios and layout.
    fn sync_splitters(&mut self) {
        let (rows, columns, column_ratios, row_ratios, content) = {
            let grid = self.model.grid();
            (
                grid.rows(),
                grid.columns(),
                grid.column_ratios().to_vec(),
                grid.row_ratios().to_vec(),
                self.model.content_rect(),
            )
        };
        self.column_splitters.clear();
        for boundary in 0..columns.saturating_sub(1) {
            let Some(left) = self.model.cell_rect(0, boundary) else {
                continue;
            };
            let Some(right) = self.model.cell_rect(0, boundary + 1) else {
                continue;
            };
            let pair = column_ratios[boundary] + column_ratios[boundary + 1];
            let ratio = if pair > 0.0 { column_ratios[boundary] / pair } else { 0.5 };
            let width = (right.x + right.width as i32 - left.x).max(0) as u32;
            let mut splitter = FigureSplitter::with_area(
                SplitOrientation::Horizontal,
                Rect::new(left.x, content.y, width, content.height),
            );
            configure_splitter_ratio(&mut splitter, ratio);
            self.column_splitters.push(splitter);
        }
        self.row_splitters.clear();
        for boundary in 0..rows.saturating_sub(1) {
            let Some(top) = self.model.cell_rect(boundary, 0) else {
                continue;
            };
            let Some(bottom) = self.model.cell_rect(boundary + 1, 0) else {
                continue;
            };
            let pair = row_ratios[boundary] + row_ratios[boundary + 1];
            let ratio = if pair > 0.0 { row_ratios[boundary] / pair } else { 0.5 };
            let height = (bottom.y + bottom.height as i32 - top.y).max(0) as u32;
            let mut splitter = FigureSplitter::with_area(
                SplitOrientation::Vertical,
                Rect::new(content.x, top.y, content.width, height),
            );
            configure_splitter_ratio(&mut splitter, ratio);
            self.row_splitters.push(splitter);
        }
    }

    fn splitter_at(&self, pos: Point) -> Option<(SplitOrientation, usize)> {
        for (index, splitter) in self.column_splitters.iter().enumerate() {
            if splitter.divider_rect().contains_point(pos) {
                return Some((SplitOrientation::Horizontal, index));
            }
        }
        for (index, splitter) in self.row_splitters.iter().enumerate() {
            if splitter.divider_rect().contains_point(pos) {
                return Some((SplitOrientation::Vertical, index));
            }
        }
        None
    }

    fn splitter_mut(
        &mut self,
        orientation: SplitOrientation,
        index: usize,
    ) -> Option<&mut FigureSplitter> {
        match orientation {
            SplitOrientation::Horizontal => self.column_splitters.get_mut(index),
            SplitOrientation::Vertical => self.row_splitters.get_mut(index),
        }
    }

    /// Starts a divider drag when `pos` hits a splitter handle in grid mode.
    fn begin_splitter_drag_at(&mut self, pos: Point) -> bool {
        if self.model.layout_mode() != FigureLayoutMode::Grid {
            return false;
        }
        self.sync_splitters();
        let Some((orientation, index)) = self.splitter_at(pos) else {
            return false;
        };
        let started =
            self.splitter_mut(orientation, index).is_some_and(|splitter| splitter.begin_drag(pos));
        if started {
            self.active_drag = Some((orientation, index));
            let _ = self.apply_splitter_ratio(orientation, index);
            self.base.request_redraw();
        }
        started
    }

    /// Applies the active splitter's ratio to the pair of row/column weights it divides.
    fn apply_splitter_ratio(&mut self, orientation: SplitOrientation, index: usize) -> bool {
        let Some(ratio) = self.splitter_mut(orientation, index).map(|splitter| splitter.ratio())
        else {
            return false;
        };
        let ratios = match orientation {
            SplitOrientation::Horizontal => self.model.grid().column_ratios().to_vec(),
            SplitOrientation::Vertical => self.model.grid().row_ratios().to_vec(),
        };
        if index + 1 >= ratios.len() {
            return false;
        }
        let pair = ratios[index] + ratios[index + 1];
        if !pair.is_finite() || pair <= 0.0 {
            return false;
        }
        let previous_ratio = ratios[index] / pair;
        if !ratio.is_finite() || ratio <= 0.0 || ratio >= 1.0 {
            return false;
        }
        let first = pair * ratio;
        let second = pair * (1.0 - ratio);
        if !(first > 0.0 && second > 0.0) {
            return false;
        }
        let mut next = ratios;
        next[index] = first;
        next[index + 1] = second;
        let applied = match orientation {
            SplitOrientation::Horizontal => self.model.grid_mut().set_column_ratios(next).is_ok(),
            SplitOrientation::Vertical => self.model.grid_mut().set_row_ratios(next).is_ok(),
        };
        if !applied {
            if let Some(splitter) = self.splitter_mut(orientation, index) {
                splitter.set_ratio(previous_ratio);
            }
        }
        applied
    }

    fn update_splitter_drag(&mut self, pos: Point) -> bool {
        let Some((orientation, index)) = self.active_drag else {
            return false;
        };
        let Some(splitter) = self.splitter_mut(orientation, index) else {
            self.active_drag = None;
            return false;
        };
        splitter.drag_to(pos);
        let changed = self.apply_splitter_ratio(orientation, index);
        if changed {
            self.base.request_redraw();
        }
        changed
    }

    fn end_splitter_drag(&mut self) {
        if let Some((orientation, index)) = self.active_drag.take() {
            if let Some(splitter) = self.splitter_mut(orientation, index) {
                splitter.end_drag();
            }
            self.base.request_redraw();
        }
    }

    fn handle_pointer_press(&mut self, pos: Point) {
        self.model.set_rect(self.base.geometry());
        if self.begin_splitter_drag_at(pos) {
            return;
        }
        if let Some((index, _)) =
            self.model.placed_rects().into_iter().find(|(_, rect)| rect.contains_point(pos))
        {
            self.subplot_activated.emit(index);
        }
    }
}

fn configure_splitter_ratio(splitter: &mut FigureSplitter, ratio: f64) {
    let ratio = if ratio.is_finite() { ratio.clamp(0.0, 1.0) } else { 0.5 };
    let minimum = ratio.min(SPLITTER_MINIMUM_RATIO);
    let maximum = ratio.max(SPLITTER_MAXIMUM_RATIO);
    splitter.set_ratio_bounds(minimum, maximum);
    splitter.set_ratio(ratio);
}

impl Widget for PlotFigure {
    fn capability_name(&self) -> Option<&'static str> {
        Some("plot_figure")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(480, 360)
    }

    fn accessible_name(&self) -> String {
        if !self.title().trim().is_empty() {
            return self.title().to_string();
        }
        let tooltip = self.tooltip().trim();
        if !tooltip.is_empty() {
            return tooltip.to_string();
        }
        format!("{:?}", self.kind())
    }

    fn save_state_dyn(&self) -> Option<&dyn SaveState> {
        Some(self)
    }

    fn save_state_dyn_mut(&mut self) -> Option<&mut dyn SaveState> {
        Some(self)
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "subplot_activated" => Some(EventSignalRef::mapped(
                "subplot_activated",
                &self.subplot_activated,
                |index| CapabilityValue::UInt(*index as u64),
            )),
            _ => None,
        }
    }
}

fn ratio_tuple(ratios: &[f64]) -> CapabilityValue {
    CapabilityValue::Tuple(ratios.iter().map(|ratio| CapabilityValue::Float(*ratio)).collect())
}

impl WidgetProperties for PlotFigure {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title().to_string())),
            "chart_count" => Ok(CapabilityValue::UInt(self.model.chart_count() as u64)),
            "row_count" => Ok(CapabilityValue::UInt(self.model.grid().rows() as u64)),
            "column_count" => Ok(CapabilityValue::UInt(self.model.grid().columns() as u64)),
            "row_ratios" => Ok(ratio_tuple(self.row_ratios())),
            "column_ratios" => Ok(ratio_tuple(self.column_ratios())),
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
            "row_ratios" => {
                let ratios = rust_widgets::widget::capability::coercion::expect_number_list(value)?;
                self.set_row_ratios(ratios).map_err(|_| CapabilityAccessError::OutOfRange)
            }
            "column_ratios" => {
                let ratios = rust_widgets::widget::capability::coercion::expect_number_list(value)?;
                self.set_column_ratios(ratios).map_err(|_| CapabilityAccessError::OutOfRange)
            }
            "chart_count" | "row_count" | "column_count" => {
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "title",
            "chart_count",
            "row_count",
            "column_count",
            "row_ratios",
            "column_ratios",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `plot_figure` publishes.
    ///
    /// `align_axes` is payload-free: it applies union alignment to both axes, the common
    /// "share ranges across subplots" action. The axis/mode pair is available through
    /// [`PlotFigure::align_axes`] for callers that need a specific constraint.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "align_axes" => {
                let x = self.align_axes(AlignAxis::X, AlignMode::Union);
                let y = self.align_axes(AlignAxis::Y, AlignMode::Union);
                if x.is_some() || y.is_some() {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            _ => self.default_command(name),
        }
    }
}

impl SaveState for PlotFigure {
    fn state_version(&self) -> u16 {
        u16::from(FIGURE_GRID_STATE_VERSION)
    }

    fn save_state(&self) -> Vec<u8> {
        PlotFigure::save_state(self)
    }

    fn restore_state(&mut self, state: &[u8]) -> bool {
        PlotFigure::restore_state(self, state)
    }
}

impl EventHandler for PlotFigure {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button: 1, .. }
            | Event::PointerPress { pos, button: 1, .. } => self.handle_pointer_press(*pos),
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                self.update_splitter_drag(*pos);
            }
            Event::MouseRelease { button: 1, .. } | Event::PointerRelease { button: 1, .. } => {
                self.end_splitter_drag()
            }
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, touch_id } => {
                self.model.set_rect(self.base.geometry());
                if self.begin_splitter_drag_at(*pos) {
                    self.active_touch = Some(*touch_id);
                }
            }
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, touch_id } if self.active_touch == Some(*touch_id) => {
                self.update_splitter_drag(*pos);
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { touch_id, .. } if self.active_touch == Some(*touch_id) => {
                self.active_touch = None;
                self.end_splitter_drag();
            }
            _ => {}
        }
    }
}

impl Draw for PlotFigure {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        self.model.set_rect(rect);
        {
            let mut adapter = ChartContextAdapter::new(context);
            self.model.draw(&mut adapter);
        }
        self.sync_splitters();
        for splitter in self.column_splitters.iter().chain(self.row_splitters.iter()) {
            let band = splitter.divider_rect();
            context.fill_rect(band, Color::rgb(230, 230, 230));
            let position = splitter.split_position();
            match splitter.orientation() {
                SplitOrientation::Horizontal => {
                    context.fill_rect(
                        Rect::new(position, band.y, 1, band.height),
                        Color::rgb(170, 170, 170),
                    );
                }
                SplitOrientation::Vertical => {
                    context.fill_rect(
                        Rect::new(band.x, position, band.width, 1),
                        Color::rgb(170, 170, 170),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Interval;

    fn subplot_axes(cell: usize, x: (f64, f64), y: (f64, f64)) -> SubplotAxes {
        SubplotAxes {
            cell,
            x: Interval::new(x.0, x.1),
            y: Interval::new(y.0, y.1),
            x_ticks: 4,
            y_ticks: 3,
        }
    }

    #[test]
    fn plot_figure_widget_reports_kind_and_cells() {
        let widget = PlotFigure::with_grid(Rect::new(0, 0, 320, 240), 2, 2);
        assert_eq!(widget.kind(), WidgetKind::PlotFigure);
        assert_eq!(widget.model().cell_capacity(), 4);
        assert_eq!(widget.get("chart_count").unwrap(), CapabilityValue::UInt(0));
    }

    #[test]
    fn column_splitter_drag_updates_column_ratios_and_layout() {
        let mut widget = PlotFigure::with_grid(Rect::new(0, 0, 200, 100), 1, 2);
        widget.handle_event(&Event::mouse_press(100, 50, 1));
        assert!(widget.active_drag.is_some(), "press on the divider starts a drag");
        widget.handle_event(&Event::mouse_move(150, 50));
        assert!((widget.column_ratios()[0] - 1.5).abs() < 1e-9);
        assert!((widget.column_ratios()[1] - 0.5).abs() < 1e-9);
        let cells = widget.model().cell_rects();
        assert_eq!(cells[0][0].width, 150);
        assert_eq!(cells[0][1].width, 50);
        widget.handle_event(&Event::mouse_release(150, 50, 1, 0));
        assert!(!widget.active_drag.is_some());
        widget.handle_event(&Event::mouse_move(20, 50));
        assert!((widget.column_ratios()[0] - 1.5).abs() < 1e-9, "released drag ignores moves");
    }

    #[test]
    fn row_splitter_drag_updates_row_ratios_and_layout() {
        let mut widget = PlotFigure::with_grid(Rect::new(0, 0, 200, 200), 2, 1);
        widget.handle_event(&Event::mouse_press(100, 100, 1));
        assert!(widget.active_drag.is_some());
        widget.handle_event(&Event::mouse_move(100, 140));
        assert!((widget.row_ratios()[0] - 1.4).abs() < 1e-9);
        assert!((widget.row_ratios()[1] - 0.6).abs() < 1e-9);
        let cells = widget.model().cell_rects();
        assert_eq!(cells[0][0].height, 140);
        assert_eq!(cells[1][0].height, 60);
    }

    #[test]
    fn axis_alignment_updates_subplot_ranges_and_runs_via_command() {
        let mut widget = PlotFigure::with_grid(Rect::new(0, 0, 320, 240), 1, 2);
        widget.set_subplot_axes(subplot_axes(0, (0.0, 10.0), (0.0, 2.0))).expect("cell 0");
        widget.set_subplot_axes(subplot_axes(1, (5.0, 20.0), (1.0, 4.0))).expect("cell 1");
        let report = widget.align_axes(AlignAxis::X, AlignMode::Union).expect("union");
        assert_eq!(report.aligned, Interval::new(0.0, 20.0));
        assert_eq!(report.changed, vec![0, 1]);
        assert!(widget.subplot_axes().iter().all(|axes| axes.x == Interval::new(0.0, 20.0)));
        assert_eq!(widget.subplot_axes()[0].y, Interval::new(0.0, 2.0));

        widget.set_subplot_axes(subplot_axes(0, (0.0, 10.0), (0.0, 2.0))).expect("cell 0 reset");
        widget.set_subplot_axes(subplot_axes(1, (5.0, 20.0), (1.0, 4.0))).expect("cell 1 reset");
        assert_eq!(widget.command("align_axes"), Ok(()));
        assert!(widget.subplot_axes().iter().all(|axes| axes.x == Interval::new(0.0, 20.0)));
        assert!(widget.subplot_axes().iter().all(|axes| axes.y == Interval::new(0.0, 4.0)));
    }

    #[test]
    fn layout_state_round_trips_and_rejects_invalid_blobs() {
        let mut widget = PlotFigure::with_grid(Rect::new(0, 0, 200, 200), 2, 2);
        widget.set_row_ratios(vec![1.5, 0.5]).expect("rows");
        widget.set_column_ratios(vec![2.0, 1.0]).expect("columns");
        assert!(widget.save_state_dyn().is_some());
        let saved = widget.save_state();

        let mut restored = PlotFigure::with_grid(Rect::new(0, 0, 200, 200), 2, 2);
        assert!(restored.restore_state(&saved));
        assert_eq!(restored.row_ratios(), &[1.5, 0.5]);
        assert_eq!(restored.column_ratios(), &[2.0, 1.0]);
        assert_eq!(restored.save_state(), saved);
        assert_eq!(restored.column_splitters().len(), 1);
        assert_eq!(restored.row_splitters().len(), 1);

        assert!(!restored.restore_state(&saved[..saved.len() - 1]));
        assert_eq!(restored.row_ratios(), &[1.5, 0.5]);
        assert_eq!(restored.column_ratios(), &[2.0, 1.0]);

        let mut other_shape = PlotFigure::with_grid(Rect::new(0, 0, 200, 200), 1, 2);
        assert!(!other_shape.restore_state(&saved));
        assert_eq!(other_shape.row_ratios(), &[1.0]);
        assert_eq!(other_shape.column_ratios(), &[1.0, 1.0]);
    }
}
