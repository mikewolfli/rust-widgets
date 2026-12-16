// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `ParasitePlot` container around the shared-canvas parasite model.

use rust_widgets::core::{Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::engine::adapter::ChartContextAdapter;
use crate::figure::parasite_plot::ParasitePlot as ParasitePlotModel;

/// Shared-canvas parasite plot control with attachable extra axes.
pub struct ParasitePlot {
    base: BaseWidget,
    model: ParasitePlotModel,
}

impl ParasitePlot {
    /// Creates a parasite plot occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let model = ParasitePlotModel::new(geometry);
        Self { base: BaseWidget::new(WidgetKind::ParasitePlot, geometry, "ParasitePlot"), model }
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

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for ParasitePlot {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "axis_count" => Ok(CapabilityValue::UInt(self.model.axis_count() as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        base_property_set(self, name, value)
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["axis_count"]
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
