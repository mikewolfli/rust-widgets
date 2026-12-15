// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `Plot2D` — the widget-layer container for the composable 2D plot model.

use rust_widgets::core::{Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::engine::adapter::ChartContextAdapter;
use crate::engine::plot2d::{Plot2D as Plot2DModel, PlotAxis};

/// A 2D plot control composing items, axes, grid and a legend.
pub struct Plot2D {
    base: BaseWidget,
    model: Plot2DModel,
}

impl Plot2D {
    /// Creates a `Plot2D` control occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let mut model = Plot2DModel::new();
        model.set_title("Plot2D");
        Self { base: BaseWidget::new(WidgetKind::Plot2D, geometry, "Plot2D"), model }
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
    }

    /// Sets the y axis definition.
    pub fn set_y_axis(&mut self, axis: PlotAxis) {
        self.model.set_y_axis(axis);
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

    impl_draw_bridge!();
    impl_widget_property_hooks!();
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
        self.base.handle_event(event);
    }
}

impl Draw for Plot2D {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let mut adapter = ChartContextAdapter::new(context);
        self.model.draw(&mut adapter, rect);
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
}
