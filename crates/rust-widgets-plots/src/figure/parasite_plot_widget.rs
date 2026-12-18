// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `ParasitePlot` container around the shared-canvas parasite model.

use rust_widgets::core::{Color, Point, Rect, Size};
use rust_widgets::event::{key_codes, Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::engine::adapter::ChartContextAdapter;
use crate::engine::types::ChartContext;
use crate::figure::parasite_plot::ParasitePlot as ParasitePlotModel;
use crate::figure::ParasiteEdge;

/// Shared-canvas parasite plot control with attachable extra axes.
pub struct ParasitePlot {
    base: BaseWidget,
    model: ParasitePlotModel,
    title: String,
    hovered_axis: Option<usize>,
    dragging_axis: Option<(usize, Point)>,
    /// Emitted with the new axis id when an axis is attached.
    pub axis_attached: Signal1<usize>,
    /// Emitted with the removed axis id when an axis is removed.
    pub axis_removed: Signal1<usize>,
    /// Emitted with `(axis_id, minimum, maximum)` when a drag changes an axis range.
    pub axis_range_changed: Signal1<(usize, f64, f64)>,
}

impl ParasitePlot {
    /// Creates a parasite plot occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let model = ParasitePlotModel::new(geometry);
        Self {
            base: BaseWidget::new(WidgetKind::ParasitePlot, geometry, "ParasitePlot"),
            model,
            title: String::new(),
            hovered_axis: None,
            dragging_axis: None,
            axis_attached: Signal1::new(),
            axis_removed: Signal1::new(),
            axis_range_changed: Signal1::new(),
        }
    }

    /// Attaches an axis with the default range and emits `axis_attached`.
    pub fn attach_axis(&mut self, edge: ParasiteEdge, label: impl Into<String>) -> usize {
        let id = self.model.attach_axis(edge, label);
        self.axis_attached.emit(id);
        self.base.request_redraw();
        id
    }

    /// Attaches an axis with an explicit range and emits `axis_attached`.
    pub fn attach_axis_with_range(
        &mut self,
        edge: ParasiteEdge,
        label: impl Into<String>,
        minimum: f64,
        maximum: f64,
    ) -> usize {
        let id = self.model.attach_axis_with_range(edge, label, minimum, maximum);
        self.axis_attached.emit(id);
        self.base.request_redraw();
        id
    }

    /// Removes an axis and emits `axis_removed` when it existed.
    pub fn remove_axis(&mut self, id: usize) -> bool {
        let removed = self.model.remove_axis(id);
        if removed {
            if self.hovered_axis == Some(id) {
                self.hovered_axis = None;
            }
            if self.dragging_axis.is_some_and(|(dragged, _)| dragged == id) {
                self.dragging_axis = None;
            }
            self.axis_removed.emit(id);
            self.base.request_redraw();
        }
        removed
    }

    /// Detaches every axis, emitting `axis_removed` for each.
    pub fn clear_axes(&mut self) {
        let ids: Vec<usize> = self.model.axes().iter().map(|axis| axis.id).collect();
        self.model.clear_axes();
        self.hovered_axis = None;
        self.dragging_axis = None;
        for id in ids {
            self.axis_removed.emit(id);
        }
        self.base.request_redraw();
    }

    /// The axis id currently under the pointer, if any.
    pub fn hovered_axis(&self) -> Option<usize> {
        self.hovered_axis
    }

    /// Whether a pointer drag on a parasite axis is active.
    pub fn is_dragging_axis(&self) -> bool {
        self.dragging_axis.is_some()
    }

    /// The axis id whose rectangle contains `pos`, using the model's painted layout.
    fn axis_at(&self, pos: Point) -> Option<usize> {
        self.model
            .layout()
            .axes
            .into_iter()
            .find(|placed| placed.rect.contains_point(pos))
            .map(|placed| placed.id)
    }

    /// Begins an axis drag when `pos` lands on an axis (W25-83).
    fn begin_axis_press(&mut self, pos: Point) {
        self.model.set_host_rect(self.base.geometry());
        if let Some(id) = self.axis_at(pos) {
            self.dragging_axis = Some((id, pos));
            self.hovered_axis = Some(id);
            self.base.request_redraw();
        }
    }

    /// Moves the active drag or updates the hover highlight (W25-83).
    fn handle_pointer_move(&mut self, pos: Point) {
        self.model.set_host_rect(self.base.geometry());
        if let Some((id, last)) = self.dragging_axis {
            let delta = Point::new(pos.x - last.x, pos.y - last.y);
            self.dragging_axis = Some((id, pos));
            self.drag_axis(id, delta);
            if self.hovered_axis != Some(id) {
                self.hovered_axis = Some(id);
                self.base.request_redraw();
            }
        } else {
            let hovered = self.axis_at(pos);
            if self.hovered_axis != hovered {
                self.hovered_axis = hovered;
                self.base.request_redraw();
            }
        }
    }

    /// Ends an active axis drag (W25-83).
    fn end_axis_drag(&mut self) {
        if self.dragging_axis.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Maps an arrow key to a drag step on the focused/hovered axis (W25-83).
    fn handle_axis_key(&mut self, key: u32) -> bool {
        let Some(id) = self.hovered_axis.or_else(|| self.model.axes().first().map(|axis| axis.id))
        else {
            return false;
        };
        self.model.set_host_rect(self.base.geometry());
        let layout = self.model.layout();
        let Some(placed) = layout.axes.iter().find(|placed| placed.id == id) else {
            return false;
        };
        let vertical = matches!(placed.edge, ParasiteEdge::Left | ParasiteEdge::Right);
        let extent = match placed.edge {
            ParasiteEdge::Left | ParasiteEdge::Right => placed.rect.height,
            ParasiteEdge::Top | ParasiteEdge::Bottom => placed.rect.width,
        };
        let step = (extent / 10).max(1) as i32;
        let delta = if vertical {
            match key {
                key_codes::UP => Point::new(0, -step),
                key_codes::DOWN => Point::new(0, step),
                _ => return false,
            }
        } else {
            match key {
                key_codes::LEFT => Point::new(-step, 0),
                key_codes::RIGHT => Point::new(step, 0),
                _ => return false,
            }
        };
        self.hovered_axis = Some(id);
        self.drag_axis(id, delta)
    }

    /// Shifts `id`'s range by a pointer delta and emits `axis_range_changed`.
    ///
    /// Vertical axes follow the pointer's vertical delta and horizontal axes follow the
    /// pointer's horizontal delta, so grabbing an axis and moving it moves the data window the
    /// way the pointer expects. A single move is clamped to one full span and non-finite results
    /// are refused, keeping the stored range finite and ordered.
    fn drag_axis(&mut self, id: usize, delta: Point) -> bool {
        let layout = self.model.layout();
        let Some(placed) = layout.axes.iter().find(|placed| placed.id == id) else {
            return false;
        };
        let extent = match placed.edge {
            ParasiteEdge::Left | ParasiteEdge::Right => placed.rect.height,
            ParasiteEdge::Top | ParasiteEdge::Bottom => placed.rect.width,
        };
        if extent == 0 {
            return false;
        }
        let Some(axis) = self.model.axis(id) else {
            return false;
        };
        let span = axis.maximum - axis.minimum;
        if !span.is_finite() || span <= 0.0 {
            return false;
        }
        let pixels = match placed.edge {
            ParasiteEdge::Left | ParasiteEdge::Right => delta.y as f64,
            ParasiteEdge::Top | ParasiteEdge::Bottom => -(delta.x as f64),
        };
        let shift = (pixels / extent as f64 * span).clamp(-span, span);
        if !shift.is_finite() || shift == 0.0 {
            return false;
        }
        let minimum = axis.minimum + shift;
        let maximum = axis.maximum + shift;
        if !minimum.is_finite() || !maximum.is_finite() || minimum >= maximum {
            return false;
        }
        if let Some(axis) = self.model.axis_mut(id) {
            axis.minimum = minimum;
            axis.maximum = maximum;
        }
        self.axis_range_changed.emit((id, minimum, maximum));
        self.base.request_redraw();
        true
    }

    /// The plot title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sets the plot title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.base.request_redraw();
    }

    /// Access to the parasite plot model.
    pub fn model(&self) -> &ParasitePlotModel {
        &self.model
    }

    /// Mutable access to the parasite plot model.
    pub fn model_mut(&mut self) -> &mut ParasitePlotModel {
        &mut self.model
    }
}

impl Widget for ParasitePlot {
    fn capability_name(&self) -> Option<&'static str> {
        Some("parasite_plot")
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
        if !self.title.trim().is_empty() {
            return self.title.clone();
        }
        let tooltip = self.tooltip().trim();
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
            "axis_attached" => {
                Some(EventSignalRef::mapped("axis_attached", &self.axis_attached, |id| {
                    CapabilityValue::UInt(*id as u64)
                }))
            }
            "axis_removed" => {
                Some(EventSignalRef::mapped("axis_removed", &self.axis_removed, |id| {
                    CapabilityValue::UInt(*id as u64)
                }))
            }
            "axis_range_changed" => Some(EventSignalRef::mapped(
                "axis_range_changed",
                &self.axis_range_changed,
                |value| {
                    CapabilityValue::Tuple(vec![
                        CapabilityValue::UInt(value.0 as u64),
                        CapabilityValue::Float(value.1),
                        CapabilityValue::Float(value.2),
                    ])
                },
            )),
            _ => None,
        }
    }
}

impl WidgetProperties for ParasitePlot {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title.clone())),
            "axis_count" => Ok(CapabilityValue::UInt(self.model.axis_count() as u64)),
            "dragging_axis" => Ok(CapabilityValue::Bool(self.dragging_axis.is_some())),
            "has_hovered_axis" => Ok(CapabilityValue::Bool(self.hovered_axis.is_some())),
            "gutter_width" => Ok(CapabilityValue::UInt(self.model.gutter_width() as u64)),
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
            "gutter_width" => {
                let CapabilityValue::UInt(width) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                if width > u32::MAX as u64 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.model.set_gutter_width(width as u32);
                self.base.request_redraw();
                Ok(())
            }
            "axis_count" | "dragging_axis" | "has_hovered_axis" => {
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "title",
            "axis_count",
            "dragging_axis",
            "has_hovered_axis",
            "gutter_width",
            BASE_PROPERTY_NAMES
        ]
    }

    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_axes" => {
                self.clear_axes();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for ParasitePlot {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            self.hovered_axis = None;
            self.dragging_axis = None;
            return;
        }
        match event {
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                self.handle_pointer_move(*pos);
            }
            Event::MousePress { pos, button: 1, .. }
            | Event::PointerPress { pos, button: 1, .. } => {
                self.begin_axis_press(*pos);
            }
            Event::MouseRelease { button: 1, .. } | Event::PointerRelease { button: 1, .. } => {
                self.end_axis_drag();
            }
            // Touch and pen share the pointer path (W14-03 precedent); the axis drag machine
            // receives the same press/move/release sequence (W25-83).
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.begin_axis_press(*pos),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => self.handle_pointer_move(*pos),
            #[cfg(feature = "touch")]
            Event::TouchEnd { .. } => self.end_axis_drag(),
            #[cfg(feature = "touch")]
            event if rust_widgets::event::translator::is_touch_cancel(event) => {
                self.end_axis_drag();
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                self.handle_axis_key(*key);
            }
            Event::MouseLeave { .. } => {
                let changed =
                    self.hovered_axis.take().is_some() || self.dragging_axis.take().is_some();
                if changed {
                    self.base.request_redraw();
                }
            }
            _ => {}
        }
    }
}

impl Draw for ParasitePlot {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        self.model.set_host_rect(rect);
        let hovered_axis = self.hovered_axis;
        let mut adapter = ChartContextAdapter::new(context);
        self.model.draw(&mut adapter);
        if let Some(axis_rect) = hovered_axis.and_then(|id| {
            self.model
                .layout()
                .axes
                .into_iter()
                .find(|placed| placed.id == id)
                .map(|placed| placed.rect)
        }) {
            let accent = Color::PRIMARY;
            adapter.draw_rect(axis_rect, accent.with_alpha(48));
            let ring = [
                Point::new(axis_rect.x, axis_rect.y),
                Point::new(axis_rect.x + axis_rect.width as i32, axis_rect.y),
                Point::new(
                    axis_rect.x + axis_rect.width as i32,
                    axis_rect.y + axis_rect.height as i32,
                ),
                Point::new(axis_rect.x, axis_rect.y + axis_rect.height as i32),
                Point::new(axis_rect.x, axis_rect.y),
            ];
            adapter.draw_path(&ring, 2.0, accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::ParasiteEdge;

    #[test]
    fn parasite_widget_reports_axis_count() {
        let mut widget = ParasitePlot::new(Rect::new(0, 0, 200, 120));
        let id = widget.model_mut().attach_axis(ParasiteEdge::Right, "secondary");
        assert!(widget.model().has_axis(id));
        assert_eq!(widget.kind(), WidgetKind::ParasitePlot);
        assert_eq!(widget.get("axis_count").unwrap(), CapabilityValue::UInt(1));
    }

    #[test]
    fn hovering_and_leaving_an_axis_updates_the_highlight() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut widget = ParasitePlot::new(Rect::new(0, 0, 300, 200));
        let left = widget.attach_axis_with_range(ParasiteEdge::Left, "y2", 0.0, 100.0);
        let layout = widget.model().layout();
        let axis_rect = layout.axes.iter().find(|placed| placed.id == left).unwrap().rect;
        let inside = Point::new(
            axis_rect.x + axis_rect.width as i32 / 2,
            axis_rect.y + axis_rect.height as i32 / 2,
        );
        let plain = rust_widgets::widget::svg::render_to_svg(&mut widget);
        widget.handle_event(&Event::MouseMove { pos: inside });
        assert_eq!(widget.hovered_axis(), Some(left));
        let highlighted = rust_widgets::widget::svg::render_to_svg(&mut widget);
        assert_ne!(highlighted, plain, "the hovered axis must paint a highlight");

        widget.handle_event(&Event::MouseMove { pos: Point::new(290, 190) });
        assert_eq!(widget.hovered_axis(), None, "moving off the axis clears the hover");
        widget.handle_event(&Event::MouseMove { pos: inside });
        widget.handle_event(&Event::MouseLeave { pos: inside });
        assert_eq!(widget.hovered_axis(), None, "leaving clears the hover");
    }

    #[test]
    fn dragging_an_axis_changes_its_range_and_emits_the_signal() {
        use std::sync::{Arc, Mutex};

        let mut widget = ParasitePlot::new(Rect::new(0, 0, 300, 200));
        let left = widget.attach_axis_with_range(ParasiteEdge::Left, "y2", 0.0, 100.0);
        let bottom = widget.attach_axis_with_range(ParasiteEdge::Bottom, "x2", -10.0, 10.0);
        let reported = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&reported);
        widget.axis_range_changed.connect(move |value| {
            sink.lock().expect("reported lock").push(*value);
        });

        let layout = widget.model().layout();
        let left_rect = layout.axes.iter().find(|placed| placed.id == left).unwrap().rect;
        let press = Point::new(
            left_rect.x + left_rect.width as i32 / 2,
            left_rect.y + left_rect.height as i32 / 2,
        );
        widget.handle_event(&Event::MousePress { pos: press, button: 1, modifiers: 0 });
        assert!(widget.is_dragging_axis());
        assert_eq!(widget.hovered_axis(), Some(left));
        let moved = Point::new(press.x, press.y + 20);
        widget.handle_event(&Event::MouseMove { pos: moved });
        let axis = widget.model().axis(left).expect("left axis attached");
        assert!((axis.maximum - axis.minimum - 100.0).abs() < 1e-9, "the span is preserved");
        assert!(axis.minimum > 0.0, "dragging down shifts the vertical range upward");
        let events = reported.lock().expect("reported lock").clone();
        assert_eq!(events.last().copied(), Some((left, axis.minimum, axis.maximum)));

        widget.handle_event(&Event::MouseRelease { pos: moved, button: 1, modifiers: 0 });
        assert!(!widget.is_dragging_axis());
        let frozen = widget.model().axis(left).unwrap().clone();
        widget.handle_event(&Event::MouseMove { pos: Point::new(press.x, press.y - 40) });
        assert_eq!(widget.model().axis(left).unwrap(), &frozen, "moves after release do nothing");

        let bottom_rect = layout.axes.iter().find(|placed| placed.id == bottom).unwrap().rect;
        let bottom_press = Point::new(
            bottom_rect.x + bottom_rect.width as i32 / 2,
            bottom_rect.y + bottom_rect.height as i32 / 2,
        );
        let before = widget.model().axis(bottom).unwrap().clone();
        widget.handle_event(&Event::MousePress { pos: bottom_press, button: 1, modifiers: 0 });
        widget.handle_event(&Event::MouseMove {
            pos: Point::new(bottom_press.x + 30, bottom_press.y),
        });
        widget.handle_event(&Event::MouseRelease {
            pos: Point::new(bottom_press.x + 30, bottom_press.y),
            button: 1,
            modifiers: 0,
        });
        let after = widget.model().axis(bottom).expect("bottom axis attached");
        assert!((after.maximum - after.minimum - (before.maximum - before.minimum)).abs() < 1e-9);
        assert!(after.minimum < before.minimum, "dragging right shifts the horizontal range left");
        assert_eq!(reported.lock().expect("reported lock").len(), 2);
    }
}
