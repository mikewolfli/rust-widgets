// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `PlotFigure` container around the figure grid model.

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
use crate::figure::{plot_figure::PlotFigure as PlotFigureModel, FigureGrid};

/// Multi-plot figure control with a proportioned grid and title/footer bands.
pub struct PlotFigure {
    base: BaseWidget,
    model: PlotFigureModel,
    /// Emitted with the activated cell index when a subplot is clicked.
    pub subplot_activated: Signal1<usize>,
}

impl PlotFigure {
    /// Creates a single-cell figure occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let grid = FigureGrid::new(1, 1).expect("1x1 grid is valid");
        let model = PlotFigureModel::new(geometry, grid);
        Self {
            base: BaseWidget::new(WidgetKind::PlotFigure, geometry, "PlotFigure"),
            model,
            subplot_activated: Signal1::new(),
        }
    }

    /// Creates a figure with an explicit grid; falls back to 1x1 when the grid has zero size.
    pub fn with_grid(geometry: Rect, rows: usize, columns: usize) -> Self {
        let grid = FigureGrid::new(rows, columns)
            .unwrap_or_else(|_| FigureGrid::new(1, 1).expect("1x1 grid is valid"));
        let model = PlotFigureModel::new(geometry, grid);
        Self {
            base: BaseWidget::new(WidgetKind::PlotFigure, geometry, "PlotFigure"),
            model,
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

impl WidgetProperties for PlotFigure {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title().to_string())),
            "chart_count" => Ok(CapabilityValue::UInt(self.model.chart_count() as u64)),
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
        property_names_of!["title", "chart_count"]
    }
}

impl EventHandler for PlotFigure {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        if let Event::MousePress { pos, button: 1, .. } = event {
            self.model.set_rect(self.base.geometry());
            if let Some((index, _)) =
                self.model.placed_rects().into_iter().find(|(_, rect)| rect.contains_point(*pos))
            {
                self.subplot_activated.emit(index);
            }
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
        let mut adapter = ChartContextAdapter::new(context);
        self.model.draw(&mut adapter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plot_figure_widget_reports_kind_and_cells() {
        let widget = PlotFigure::with_grid(Rect::new(0, 0, 320, 240), 2, 2);
        assert_eq!(widget.kind(), WidgetKind::PlotFigure);
        assert_eq!(widget.model().cell_capacity(), 4);
        assert_eq!(widget.get("chart_count").unwrap(), CapabilityValue::UInt(0));
    }
}
