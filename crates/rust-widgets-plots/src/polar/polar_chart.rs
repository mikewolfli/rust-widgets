// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `PolarChart` container around the polar plot model.

use rust_widgets::core::{Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::base::Interval;
use crate::engine::adapter::ChartContextAdapter;
use crate::polar::chart::PolarChart as PolarChartModel;
use crate::polar::item::PolarItem;

/// Pixel radius within which a pointer selects a polar sample point.
const PICK_RADIUS: f32 = 12.0;

/// Polar plot control with radial/angular scaling and item registration.
pub struct PolarChart {
    base: BaseWidget,
    model: PolarChartModel,
    /// Emitted with `(radial_min, radial_max, angular_min, angular_max)` after a view change.
    pub view_changed: Signal1<(f64, f64, f64, f64)>,
    /// Emitted with the owning item index when the pointer enters a pickable point.
    pub item_hovered: Signal1<usize>,
    /// Emitted with the owning item index when a pickable point is clicked.
    pub item_clicked: Signal1<usize>,
    /// Most recent hovered item index, used to suppress duplicate hover events.
    last_hovered_item: Option<usize>,
}

impl PolarChart {
    /// Creates a polar chart occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let model = PolarChartModel::from_rect("PolarChart", geometry);
        Self {
            base: BaseWidget::new(WidgetKind::PolarChart, geometry, "PolarChart"),
            model,
            view_changed: Signal1::new(),
            item_hovered: Signal1::new(),
            item_clicked: Signal1::new(),
            last_hovered_item: None,
        }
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
        self.base.request_redraw();
    }

    /// The plot margin between the control rectangle and the square plot area.
    pub fn margin(&self) -> f32 {
        self.model.margin()
    }

    /// Sets the plot margin; negative or non-finite values clamp to `0.0`.
    pub fn set_margin(&mut self, margin: f32) {
        self.model.set_margin(margin);
        self.base.request_redraw();
    }

    /// The radial data scale.
    pub fn radial_scale(&self) -> Interval {
        self.model.radial_scale()
    }

    /// Sets the radial data scale, accepting only finite, non-degenerate intervals.
    pub fn set_radial_scale(&mut self, scale: Interval) {
        if !scale.min.is_finite() || !scale.max.is_finite() || scale.min == scale.max {
            return;
        }
        self.model.set_radial_scale(scale);
        self.emit_view_changed();
        self.base.request_redraw();
    }

    /// The angular data scale in radians.
    pub fn angular_scale(&self) -> Interval {
        self.model.angular_scale()
    }

    /// Sets the angular data scale, accepting only finite, non-degenerate intervals.
    pub fn set_angular_scale(&mut self, scale: Interval) {
        if !scale.min.is_finite() || !scale.max.is_finite() || scale.min == scale.max {
            return;
        }
        self.model.set_angular_scale(scale);
        self.emit_view_changed();
        self.base.request_redraw();
    }

    /// Radial and angular tick counts.
    pub fn tick_counts(&self) -> (usize, usize) {
        self.model.tick_counts()
    }

    /// Sets the radial and angular tick counts.
    pub fn set_tick_counts(&mut self, radial: usize, angular: usize) {
        self.model.set_tick_counts(radial, angular);
        self.base.request_redraw();
    }

    /// Registers an item on top of the existing z order and returns its index.
    pub fn add_item(&mut self, item: Box<dyn PolarItem>) -> usize {
        let index = self.model.add_item(item);
        self.base.request_redraw();
        index
    }

    /// Removes all registered items.
    pub fn clear_items(&mut self) {
        self.model.clear_items();
        self.last_hovered_item = None;
        self.base.request_redraw();
    }

    /// Number of registered items.
    pub fn item_count(&self) -> usize {
        self.model.item_count()
    }

    /// Whether no items are registered.
    pub fn is_empty(&self) -> bool {
        self.model.is_empty()
    }

    fn emit_view_changed(&self) {
        let radial = self.model.radial_scale();
        let angular = self.model.angular_scale();
        self.view_changed.emit((radial.min, radial.max, angular.min, angular.max));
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

impl WidgetProperties for PolarChart {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        let radial = self.model.radial_scale();
        let angular = self.model.angular_scale();
        let (radial_ticks, angular_ticks) = self.model.tick_counts();
        match name {
            "title" => Ok(CapabilityValue::String(self.title().to_string())),
            "item_count" => Ok(CapabilityValue::UInt(self.model.item_count() as u64)),
            "radial_min" => Ok(CapabilityValue::Float(radial.min)),
            "radial_max" => Ok(CapabilityValue::Float(radial.max)),
            "angular_min" => Ok(CapabilityValue::Float(angular.min)),
            "angular_max" => Ok(CapabilityValue::Float(angular.max)),
            "radial_ticks" => Ok(CapabilityValue::UInt(radial_ticks as u64)),
            "angular_ticks" => Ok(CapabilityValue::UInt(angular_ticks as u64)),
            "margin" => Ok(CapabilityValue::Float(self.model.margin() as f64)),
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
            "radial_min" => {
                let CapabilityValue::Float(min) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let current = self.model.radial_scale();
                if !min.is_finite() || min >= current.max {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_radial_scale(Interval::new(min, current.max));
                Ok(())
            }
            "radial_max" => {
                let CapabilityValue::Float(max) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let current = self.model.radial_scale();
                if !max.is_finite() || max <= current.min {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_radial_scale(Interval::new(current.min, max));
                Ok(())
            }
            "angular_min" => {
                let CapabilityValue::Float(min) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let current = self.model.angular_scale();
                if !min.is_finite() || min >= current.max {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_angular_scale(Interval::new(min, current.max));
                Ok(())
            }
            "angular_max" => {
                let CapabilityValue::Float(max) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let current = self.model.angular_scale();
                if !max.is_finite() || max <= current.min {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_angular_scale(Interval::new(current.min, max));
                Ok(())
            }
            "radial_ticks" => {
                let CapabilityValue::UInt(ticks) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let (_, angular) = self.model.tick_counts();
                self.set_tick_counts(ticks as usize, angular);
                Ok(())
            }
            "angular_ticks" => {
                let CapabilityValue::UInt(ticks) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let (radial, _) = self.model.tick_counts();
                self.set_tick_counts(radial, ticks as usize);
                Ok(())
            }
            "margin" => {
                let CapabilityValue::Float(margin) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                if !margin.is_finite() || margin < 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_margin(margin as f32);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "title",
            "item_count",
            "radial_min",
            "radial_max",
            "angular_min",
            "angular_max",
            "radial_ticks",
            "angular_ticks",
            "margin",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for PolarChart {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() || !self.model.is_visible() {
            self.last_hovered_item = None;
            return;
        }
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        self.model.set_canvas(rect);
        let pick_at = |point: rust_widgets::core::Point| {
            self.model
                .pick_nearest((point.x as f32, point.y as f32), PICK_RADIUS)
                .map(|pick| pick.item_index)
        };
        match event {
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                let hovered = if rect.contains_point(*pos) { pick_at(*pos) } else { None };
                if hovered != self.last_hovered_item {
                    self.last_hovered_item = hovered;
                    if let Some(index) = hovered {
                        self.item_hovered.emit(index);
                    }
                    self.base.request_redraw();
                }
            }
            Event::MousePress { pos, button: 1, .. } => {
                if rect.contains_point(*pos) {
                    if let Some(index) = pick_at(*pos) {
                        self.item_clicked.emit(index);
                    }
                }
            }
            Event::MouseLeave { .. } if self.last_hovered_item.take().is_some() => {
                self.base.request_redraw();
            }
            Event::MouseLeave { .. } => {}
            _ => {}
        }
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

    #[test]
    fn polar_chart_widget_emits_view_hover_and_click_events() {
        use crate::base::PolarPoint;
        use crate::polar::PolarCurve;
        use rust_widgets::core::Point;

        let mut widget = PolarChart::new(Rect::new(0, 0, 200, 200));
        widget.set_margin(0.0);
        widget.set_radial_scale(Interval::new(0.0, 10.0));
        widget.set_tick_counts(0, 0);
        widget.add_item(Box::new(PolarCurve::new("curve", vec![PolarPoint::new(5.0, 0.0)])));
        let views = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hovered = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let clicked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let v = std::sync::Arc::clone(&views);
        widget.view_changed.connect(move |_| {
            v.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let h = std::sync::Arc::clone(&hovered);
        widget.item_hovered.connect(move |index| {
            assert_eq!(*index, 0);
            h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let c = std::sync::Arc::clone(&clicked);
        widget.item_clicked.connect(move |index| {
            assert_eq!(*index, 0);
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        widget.handle_event(&Event::MouseMove { pos: Point::new(150, 100) });
        widget.handle_event(&Event::MousePress {
            pos: Point::new(150, 100),
            button: 1,
            modifiers: 0,
        });
        widget.set_radial_scale(Interval::new(0.0, 20.0));
        assert_eq!(hovered.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(clicked.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(views.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn polar_chart_widget_resolves_published_events() {
        let widget = PolarChart::new(Rect::new(0, 0, 200, 200));
        for name in ["view_changed", "item_hovered", "item_clicked"] {
            assert!(widget.event_signal_dyn(name).is_some(), "{name} must resolve");
        }
        assert!(widget.event_signal_dyn("no_such_event").is_none());
    }
}
