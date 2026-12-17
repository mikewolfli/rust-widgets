// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Range gauge: a [`Gauge`] that additionally highlights a normal range and a
//! target marker.
//!
//! This is a thin control-layer wrapper (principle #49) around the existing
//! [`Gauge`]: all value/range/zone/needle behaviour and drawing stays in one
//! implementation, while the wrapper publishes a distinct name and the
//! range-specific accessors.

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::impl_widget_property_hooks;
use rust_widgets::render::RenderContext;
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget};

use super::gauge::{Gauge, GaugeNeedleStyle, GaugeZone};

/// A gauge with a highlighted normal-range band and an optional target marker.
pub struct RangeGauge {
    gauge: Gauge,
}

impl RangeGauge {
    /// Creates a range gauge reading `0` of `0..=100` occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let mut gauge = Gauge::new(geometry);
        let _ = gauge.set_range(20.0, 80.0);
        Self { gauge }
    }

    /// Access to the wrapped gauge.
    pub fn inner(&self) -> &Gauge {
        &self.gauge
    }

    /// Mutable access to the wrapped gauge.
    pub fn inner_mut(&mut self) -> &mut Gauge {
        &mut self.gauge
    }

    /// The current value.
    pub fn value(&self) -> f32 {
        self.gauge.value()
    }

    /// Sets the current value (clamped into the gauge range).
    pub fn set_value(&mut self, value: f32) {
        self.gauge.set_value(value);
    }

    /// The gauge lower bound.
    pub fn minimum(&self) -> f32 {
        self.gauge.minimum()
    }

    /// Sets the gauge lower bound.
    pub fn set_minimum(&mut self, minimum: f32) -> Result<(), CapabilityAccessError> {
        self.gauge.set_minimum(minimum)
    }

    /// The gauge upper bound.
    pub fn maximum(&self) -> f32 {
        self.gauge.maximum()
    }

    /// Sets the gauge upper bound.
    pub fn set_maximum(&mut self, maximum: f32) -> Result<(), CapabilityAccessError> {
        self.gauge.set_maximum(maximum)
    }

    /// The highlighted normal range, when set.
    pub fn range(&self) -> Option<(f32, f32)> {
        self.gauge.range()
    }

    /// Sets the normal range; bounds must be ordered and inside the gauge range.
    pub fn set_range(&mut self, low: f32, high: f32) -> Result<(), CapabilityAccessError> {
        self.gauge.set_range(low, high)
    }

    /// Clears the normal range band.
    pub fn clear_range(&mut self) {
        self.gauge.clear_range();
    }

    /// The normal range band colour.
    pub fn range_color(&self) -> Color {
        self.gauge.range_color()
    }

    /// Sets the normal range band colour.
    pub fn set_range_color(&mut self, color: Color) {
        self.gauge.set_range_color(color);
    }

    /// The target marker value, when set.
    pub fn target(&self) -> Option<f32> {
        self.gauge.target()
    }

    /// Sets or clears the target marker.
    pub fn set_target(&mut self, target: Option<f32>) -> Result<(), CapabilityAccessError> {
        self.gauge.set_target(target)
    }

    /// The target marker colour.
    pub fn target_color(&self) -> Color {
        self.gauge.target_color()
    }

    /// Sets the target marker colour.
    pub fn set_target_color(&mut self, color: Color) {
        self.gauge.set_target_color(color);
    }

    /// Replaces the threshold bands.
    pub fn set_zones(&mut self, zones: Vec<GaugeZone>) {
        self.gauge.set_zones(zones);
    }

    /// The threshold bands.
    pub fn zones(&self) -> &[GaugeZone] {
        self.gauge.zones()
    }

    /// Sets the needle style.
    pub fn set_needle_style(&mut self, style: GaugeNeedleStyle) {
        self.gauge.set_needle_style(style);
    }

    /// Sets the label caption.
    pub fn set_label(&mut self, label: String) {
        self.gauge.set_label(label);
    }

    /// Sets the unit suffix.
    pub fn set_unit(&mut self, unit: String) {
        self.gauge.set_unit(unit);
    }
}

impl Widget for RangeGauge {
    fn capability_name(&self) -> Option<&'static str> {
        Some("range_gauge")
    }

    fn base(&self) -> &BaseWidget {
        <Gauge as Widget>::base(&self.gauge)
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        <Gauge as Widget>::base_mut(&mut self.gauge)
    }

    fn size_hint(&self) -> Size {
        <Gauge as Widget>::size_hint(&self.gauge)
    }

    fn tick(&mut self, delta_ms: u32) -> bool {
        <Gauge as Widget>::tick(&mut self.gauge, delta_ms)
    }

    fn is_animating(&self) -> bool {
        <Gauge as Widget>::is_animating(&self.gauge)
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        <Gauge as Widget>::event_signal_dyn(&self.gauge, name)
    }

    fn set_state_theme_hook(&mut self) {
        <Gauge as Widget>::set_state_theme_hook(&mut self.gauge);
    }

    rust_widgets::impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for RangeGauge {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        self.gauge.get(name)
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        self.gauge.set(name, value)
    }

    fn property_names(&self) -> &'static [&'static str] {
        self.gauge.property_names()
    }
}

impl EventHandler for RangeGauge {
    fn handle_event(&mut self, event: &Event) {
        self.gauge.handle_event(event);
    }
}

impl Draw for RangeGauge {
    fn draw(&mut self, context: &mut RenderContext) {
        self.gauge.draw(context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_and_target_validate_bounds_and_stay_within_the_gauge() {
        let mut gauge = RangeGauge::new(Rect::new(0, 0, 160, 160));
        assert_eq!(gauge.capability_name(), Some("range_gauge"));
        assert_eq!(gauge.range(), Some((20.0, 80.0)));
        assert_eq!(gauge.minimum(), 0.0);
        assert_eq!(gauge.maximum(), 100.0);
        assert_eq!(gauge.inner().range(), Some((20.0, 80.0)));

        gauge.set_value(65.0);
        assert_eq!(gauge.value(), 65.0);
        gauge.set_range(10.0, 90.0).unwrap();
        assert_eq!(gauge.range(), Some((10.0, 90.0)));
        assert_eq!(gauge.set_range(80.0, 20.0), Err(CapabilityAccessError::OutOfRange));
        assert_eq!(gauge.set_range(-1.0, 20.0), Err(CapabilityAccessError::OutOfRange));
        assert_eq!(gauge.set_range(10.0, 120.0), Err(CapabilityAccessError::OutOfRange));
        assert_eq!(gauge.set_range(f32::NAN, 20.0), Err(CapabilityAccessError::OutOfRange));
        gauge.clear_range();
        assert_eq!(gauge.range(), None);

        gauge.set_target(Some(75.0)).unwrap();
        assert_eq!(gauge.target(), Some(75.0));
        assert_eq!(gauge.set_target(Some(120.0)), Err(CapabilityAccessError::OutOfRange));
        assert_eq!(gauge.set_target(Some(f32::NAN)), Err(CapabilityAccessError::OutOfRange));
        gauge.set_target(None).unwrap();
        assert_eq!(gauge.target(), None);
        assert!(gauge.set_maximum(50.0).is_ok());
        assert_eq!(gauge.maximum(), 50.0);
        assert!(matches!(gauge.get("target").unwrap(), CapabilityValue::Float(v) if v.is_nan()));
        assert!(matches!(gauge.get("range_low").unwrap(), CapabilityValue::Float(v) if v.is_nan()));
        assert!(
            matches!(gauge.get("range_high").unwrap(), CapabilityValue::Float(v) if v.is_nan())
        );
        assert!(gauge.get("range_color").is_ok());
        assert!(gauge.get("target_color").is_ok());

        let zones = vec![GaugeZone::new(0.0, 10.0, Color::RED)];
        gauge.set_zones(zones);
        assert_eq!(gauge.zones().len(), 1);
        gauge.set_needle_style(GaugeNeedleStyle::Line);
        gauge.set_label("load".into());
        gauge.set_unit("%".into());
        gauge.set_range_color(Color::BLUE);
        gauge.set_target_color(Color::GREEN);
        assert_eq!(gauge.range_color(), Color::BLUE);
        assert_eq!(gauge.target_color(), Color::GREEN);
        gauge.inner_mut().set_value(10.0);
        assert_eq!(gauge.value(), 10.0);
    }

    #[test]
    fn wheel_and_focused_keys_reach_the_wrapped_gauge() {
        use rust_widgets::core::Point;
        use rust_widgets::event::{key_codes, Event, FocusReason};

        let mut gauge = RangeGauge::new(Rect::new(0, 0, 160, 160));
        gauge.set_value(50.0);
        gauge.handle_event(&Event::KeyPress { key: key_codes::END, modifiers: 0 });
        assert_eq!(gauge.value(), 50.0, "an unfocused key does nothing");
        gauge.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(gauge.value(), 45.0);
        gauge.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        gauge.handle_event(&Event::KeyPress { key: key_codes::END, modifiers: 0 });
        assert_eq!(gauge.value(), 100.0);
        gauge.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert_eq!(gauge.value(), 95.0);
        gauge.handle_event(&Event::KeyPress { key: key_codes::HOME, modifiers: 0 });
        assert_eq!(gauge.value(), 0.0);
    }
}
