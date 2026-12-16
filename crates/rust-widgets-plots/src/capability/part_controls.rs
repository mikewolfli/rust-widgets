// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget adapters exposing the plain chart parts through the capability factory.
//!
//! [`PlotLegendItem`], [`ScaleWidget`] and [`ScaleDisplay`] are composition parts
//! rather than controls, so they have no geometry or widget contract of their own.
//! These adapters give each one a stable control surface (geometry, properties,
//! draw, event forwarding) without changing the part types themselves.

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::capability::coercion::expect_bool;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

#[cfg(feature = "figure")]
use crate::base::Interval;
use crate::engine::adapter::ChartContextAdapter;
use crate::engine::legend::{LegendModel, LegendPosition, PlotLegendItem};
#[cfg(feature = "figure")]
use crate::figure::scale_widget::{ScaleDisplay, ScaleSide, ScaleWidget};

/// Adapts an interactive [`PlotLegendItem`] to the control contract.
pub(crate) struct PlotLegendControl {
    base: BaseWidget,
    item: PlotLegendItem,
}

impl PlotLegendControl {
    /// Creates an empty interactive legend occupying `geometry`.
    pub(crate) fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Legend, geometry, "PlotLegend"),
            item: PlotLegendItem::new(LegendModel::new()),
        }
    }

    /// Fills the legend with representative entries for the verification snapshot.
    pub(crate) fn fill_sample(&mut self) {
        self.item.set_interactive(true);
        self.item.set_draggable(true);
        self.item.model_mut().set_entries(&[
            crate::engine::LegendEntry::new("Alpha", Color::rgb(33, 150, 243)),
            crate::engine::LegendEntry::new("Beta", Color::rgb(255, 152, 0)),
            crate::engine::LegendEntry::new("Gamma", Color::rgb(76, 175, 80)),
        ]);
    }
}

fn position_token(position: LegendPosition) -> &'static str {
    match position {
        LegendPosition::TopLeft => "top_left",
        LegendPosition::TopRight => "top_right",
        LegendPosition::BottomLeft => "bottom_left",
        LegendPosition::BottomRight => "bottom_right",
    }
}

fn position_from_token(token: &str) -> Option<LegendPosition> {
    match token {
        "top_left" => Some(LegendPosition::TopLeft),
        "top_right" => Some(LegendPosition::TopRight),
        "bottom_left" => Some(LegendPosition::BottomLeft),
        "bottom_right" => Some(LegendPosition::BottomRight),
        _ => None,
    }
}

impl Widget for PlotLegendControl {
    fn capability_name(&self) -> Option<&'static str> {
        Some("plot_legend")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> Size {
        Size::new(140, 60)
    }
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "entry_toggled" => {
                Some(EventSignalRef::mapped("entry_toggled", &self.item.entry_toggled, |index| {
                    CapabilityValue::UInt(*index as u64)
                }))
            }
            _ => None,
        }
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for PlotLegendControl {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "interactive" => Ok(CapabilityValue::Bool(self.item.is_interactive())),
            "draggable" => Ok(CapabilityValue::Bool(self.item.is_draggable())),
            "position" => Ok(CapabilityValue::String(position_token(self.item.position()).into())),
            "entry_count" => Ok(CapabilityValue::UInt(self.item.entries().len() as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "interactive" => {
                self.item.set_interactive(expect_bool(value)?);
                Ok(())
            }
            "draggable" => {
                self.item.set_draggable(expect_bool(value)?);
                Ok(())
            }
            "position" => {
                let CapabilityValue::String(token) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let position =
                    position_from_token(&token).ok_or(CapabilityAccessError::TypeMismatch)?;
                self.item.set_position(position);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["interactive", "draggable", "position", "entry_count"]
    }
}

impl EventHandler for PlotLegendControl {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if self.base.is_enabled() && self.item.handle_event(event) {
            self.base.request_redraw();
        }
    }
}

impl Draw for PlotLegendControl {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let mut adapter = ChartContextAdapter::new(context);
        self.item.draw_in_area(&mut adapter, rect, rect);
    }
}

#[cfg(feature = "figure")]
fn side_token(side: ScaleSide) -> &'static str {
    match side {
        ScaleSide::Left => "left",
        ScaleSide::Right => "right",
        ScaleSide::Top => "top",
        ScaleSide::Bottom => "bottom",
    }
}

#[cfg(feature = "figure")]
fn side_from_token(token: &str) -> Option<ScaleSide> {
    match token {
        "left" => Some(ScaleSide::Left),
        "right" => Some(ScaleSide::Right),
        "top" => Some(ScaleSide::Top),
        "bottom" => Some(ScaleSide::Bottom),
        _ => None,
    }
}

/// Adapts a [`ScaleWidget`] part to the control contract.
#[cfg(feature = "figure")]
pub(crate) struct ScaleWidgetControl {
    base: BaseWidget,
    scale: ScaleWidget,
}

#[cfg(feature = "figure")]
impl ScaleWidgetControl {
    /// Creates a standalone scale occupying `geometry`.
    pub(crate) fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Panel, geometry, "ScaleWidget"),
            scale: ScaleWidget::new("Scale", ScaleSide::Left, Interval::new(0.0, 1.0)),
        }
    }

    /// Fills the scale with a representative range for the verification snapshot.
    pub(crate) fn fill_sample(&mut self) {
        self.scale = ScaleWidget::new("Temperature", ScaleSide::Left, Interval::new(0.0, 100.0))
            .with_tick_count(4);
    }
}

#[cfg(feature = "figure")]
impl Widget for ScaleWidgetControl {
    fn capability_name(&self) -> Option<&'static str> {
        Some("scale_widget")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> Size {
        Size::new(120, 80)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

#[cfg(feature = "figure")]
impl WidgetProperties for ScaleWidgetControl {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        let interval = self.scale.interval();
        match name {
            "title" => Ok(CapabilityValue::String(self.scale.title().to_string())),
            "side" => Ok(CapabilityValue::String(side_token(self.scale.side()).into())),
            "minimum" => Ok(CapabilityValue::Float(interval.min)),
            "maximum" => Ok(CapabilityValue::Float(interval.max)),
            "tick_count" => Ok(CapabilityValue::UInt(self.scale.tick_count() as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "title" => {
                let CapabilityValue::String(title) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.scale.set_title(title);
                Ok(())
            }
            "side" => {
                let CapabilityValue::String(token) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let side = side_from_token(&token).ok_or(CapabilityAccessError::TypeMismatch)?;
                self.scale.set_side(side);
                Ok(())
            }
            "minimum" | "maximum" => {
                let CapabilityValue::Float(value) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                if !value.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                let interval = self.scale.interval();
                let next = if name == "minimum" {
                    Interval::new(value, interval.max)
                } else {
                    Interval::new(interval.min, value)
                };
                self.scale.set_interval(next);
                Ok(())
            }
            "tick_count" => {
                let CapabilityValue::UInt(count) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.scale = self.scale.clone().with_tick_count(count as usize);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["title", "side", "minimum", "maximum", "tick_count"]
    }
}

#[cfg(feature = "figure")]
impl EventHandler for ScaleWidgetControl {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}

#[cfg(feature = "figure")]
impl Draw for ScaleWidgetControl {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let mut adapter = ChartContextAdapter::new(context);
        self.scale.draw(&mut adapter, rect);
    }
}

/// Adapts a read-only [`ScaleDisplay`] part to the control contract.
#[cfg(feature = "figure")]
pub(crate) struct ScaleDisplayControl {
    base: BaseWidget,
    display: ScaleDisplay,
}

#[cfg(feature = "figure")]
impl ScaleDisplayControl {
    /// Creates a read-only scale display occupying `geometry`.
    pub(crate) fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Panel, geometry, "ScaleDisplay"),
            display: ScaleDisplay::new("Scale", ScaleSide::Left, Interval::new(0.0, 1.0)),
        }
    }

    /// Fills the display with a representative range for the verification snapshot.
    pub(crate) fn fill_sample(&mut self) {
        self.display = ScaleDisplay::new("Read only", ScaleSide::Bottom, Interval::new(0.0, 5.0));
    }
}

#[cfg(feature = "figure")]
impl Widget for ScaleDisplayControl {
    fn capability_name(&self) -> Option<&'static str> {
        Some("scale_display")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> Size {
        Size::new(120, 80)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

#[cfg(feature = "figure")]
impl WidgetProperties for ScaleDisplayControl {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        let interval = self.display.interval();
        match name {
            "title" => Ok(CapabilityValue::String(self.display.title().to_string())),
            "side" => Ok(CapabilityValue::String(side_token(self.display.side()).into())),
            "minimum" => Ok(CapabilityValue::Float(interval.min)),
            "maximum" => Ok(CapabilityValue::Float(interval.max)),
            "tick_count" => Ok(CapabilityValue::UInt(self.display.widget().tick_count() as u64)),
            "read_only" => Ok(CapabilityValue::Bool(self.display.is_read_only())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        base_property_set(self, name, value)
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["title", "side", "minimum", "maximum", "tick_count", "read_only"]
    }
}

#[cfg(feature = "figure")]
impl EventHandler for ScaleDisplayControl {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}

#[cfg(feature = "figure")]
impl Draw for ScaleDisplayControl {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let mut adapter = ChartContextAdapter::new(context);
        self.display.draw(&mut adapter, rect);
    }
}
