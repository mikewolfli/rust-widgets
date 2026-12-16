// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `ParasitePlot` container around the shared-canvas parasite model.

use rust_widgets::core::{Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::engine::adapter::ChartContextAdapter;
use crate::figure::parasite_plot::ParasitePlot as ParasitePlotModel;
use crate::figure::ParasiteEdge;

/// Shared-canvas parasite plot control with attachable extra axes.
pub struct ParasitePlot {
    base: BaseWidget,
    model: ParasitePlotModel,
    title: String,
    /// Emitted with the new axis id when an axis is attached.
    pub axis_attached: Signal1<usize>,
    /// Emitted with the removed axis id when an axis is removed.
    pub axis_removed: Signal1<usize>,
}

impl ParasitePlot {
    /// Creates a parasite plot occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let model = ParasitePlotModel::new(geometry);
        Self {
            base: BaseWidget::new(WidgetKind::ParasitePlot, geometry, "ParasitePlot"),
            model,
            title: String::new(),
            axis_attached: Signal1::new(),
            axis_removed: Signal1::new(),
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
            self.axis_removed.emit(id);
            self.base.request_redraw();
        }
        removed
    }

    /// Detaches every axis, emitting `axis_removed` for each.
    pub fn clear_axes(&mut self) {
        let ids: Vec<usize> = self.model.axes().iter().map(|axis| axis.id).collect();
        self.model.clear_axes();
        for id in ids {
            self.axis_removed.emit(id);
        }
        self.base.request_redraw();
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
            _ => None,
        }
    }
}

impl WidgetProperties for ParasitePlot {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title.clone())),
            "axis_count" => Ok(CapabilityValue::UInt(self.model.axis_count() as u64)),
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
        property_names_of!["title", "axis_count"]
    }
}

impl EventHandler for ParasitePlot {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}

impl Draw for ParasitePlot {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        self.model.set_host_rect(rect);
        let mut adapter = ChartContextAdapter::new(context);
        self.model.draw(&mut adapter);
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
}
