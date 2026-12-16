// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `PolarChart` container around the polar plot model.

use rust_widgets::core::{Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::engine::adapter::ChartContextAdapter;
use crate::polar::chart::PolarChart as PolarChartModel;

/// Polar plot control with radial/angular scaling and item registration.
pub struct PolarChart {
    base: BaseWidget,
    model: PolarChartModel,
}

impl PolarChart {
    /// Creates a polar chart occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let model = PolarChartModel::from_rect("PolarChart", geometry);
        Self { base: BaseWidget::new(WidgetKind::PolarChart, geometry, "PolarChart"), model }
    }

    /// Access to the polar model.
    pub fn model(&self) -> &PolarChartModel {
        &self.model
    }

    /// Mutable access to the polar model.
    pub fn model_mut(&mut self) -> &mut PolarChartModel {
        &mut self.model
    }

    /// The chart title.
    pub fn title(&self) -> &str {
        self.model.title()
    }

    /// Sets the chart title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.model.set_title(title);
    }
}

impl Widget for PolarChart {
    fn capability_name(&self) -> Option<&'static str> {
        Some("polar_chart")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(320, 240)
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

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for PolarChart {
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

impl EventHandler for PolarChart {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}

impl Draw for PolarChart {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        self.model.set_canvas(rect);
        let mut adapter = ChartContextAdapter::new(context);
        self.model.draw(&mut adapter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polar_chart_widget_reports_kind_and_title() {
        let mut widget = PolarChart::new(Rect::new(0, 0, 240, 240));
        widget.set_title("Polar");
        assert_eq!(widget.kind(), WidgetKind::PolarChart);
        assert_eq!(widget.title(), "Polar");
        assert_eq!(widget.get("title").unwrap(), CapabilityValue::String("Polar".into()));
    }
}
