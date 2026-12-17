// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Thermometer — a vertical liquid column with a bulb, scale ticks and a warning zone.

use core::cell::RefCell;

use super::slider_protocol::SliderRange;
use rust_widgets::compat::String;
use rust_widgets::core::{Color, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::key_codes;
use rust_widgets::event::{Event, EventHandler, WheelScroll};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::coercion::{
    confirm_stored_float, confirm_stored_uint, expect_f64, expect_string, expect_u32,
};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// Margin between the control edge and the tube's top/bottom.
const EDGE_PADDING: i32 = 8;
/// Default warning threshold.
const DEFAULT_WARNING: f64 = 80.0;
/// Default number of tick intervals.
const DEFAULT_TICKS: u32 = 5;
/// Default outline stroke width in pixels.
const DEFAULT_BORDER_WIDTH: u32 = 1;

/// A vertical thermometer with a liquid column and warning threshold.
pub struct Thermometer {
    base: BaseWidget,
    range: SliderRange,
    value: f64,
    warning_level: f64,
    unit: String,
    tick_count: u32,
    /// Explicit tube width in pixels; zero keeps the width derived from the bulb.
    pipe_width: u32,
    /// Outline stroke width in pixels; zero hides the outline.
    border_width: u32,
    /// Optional alarm colour replacing the default warning/error colours.
    alarm_color: Option<Color>,
    dragging: bool,
    /// The readout text, keyed by the bits of the value it was formatted from.
    ///
    /// The unit is part of the text, so [`Self::set_unit`] clears the cache; the key keeps
    /// still repaints allocation-free.
    readout_cache: RefCell<Option<(u64, String)>>,
    /// Emitted with the new value whenever it changes.
    pub value_changed: Signal1<f64>,
}

impl Thermometer {
    /// Creates a thermometer over `0.0 ..= 100.0` reading `0.0` with its warning level at `80.0`.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Thermometer, geometry, "Thermometer"),
            range: SliderRange::new(0.0, 100.0),
            value: 0.0,
            warning_level: DEFAULT_WARNING,
            unit: String::new(),
            tick_count: DEFAULT_TICKS,
            pipe_width: 0,
            border_width: DEFAULT_BORDER_WIDTH,
            alarm_color: None,
            dragging: false,
            readout_cache: RefCell::new(None),
            value_changed: Signal1::new(),
        }
    }

    /// The inclusive lower bound.
    pub fn minimum(&self) -> f64 {
        self.range.minimum
    }

    /// The inclusive upper bound.
    pub fn maximum(&self) -> f64 {
        self.range.maximum
    }

    /// The current temperature reading.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The warning threshold.
    pub fn warning_level(&self) -> f64 {
        self.warning_level
    }

    /// Whether the warning zone is currently active for the reading.
    pub fn is_warning(&self) -> bool {
        self.value >= self.warning_level
    }

    /// The unit suffix printed beside the readout.
    pub fn unit(&self) -> &str {
        &self.unit
    }

    /// Number of tick intervals along the tube.
    pub fn tick_count(&self) -> u32 {
        self.tick_count
    }

    /// Whether a pointer drag is active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// The explicit tube width in pixels, or `0` when it is derived from the bulb.
    pub fn pipe_width(&self) -> u32 {
        self.pipe_width
    }

    /// Sets the tube width in pixels; `0` restores the bulb-derived width.
    pub fn set_pipe_width(&mut self, width: u32) {
        if self.pipe_width == width {
            return;
        }
        self.pipe_width = width;
        self.base.request_redraw();
    }

    /// The outline stroke width in pixels; `0` hides the outline.
    pub fn border_width(&self) -> u32 {
        self.border_width
    }

    /// Sets the outline stroke width in pixels.
    pub fn set_border_width(&mut self, width: u32) {
        if self.border_width == width {
            return;
        }
        self.border_width = width;
        self.base.request_redraw();
    }

    /// The optional alarm colour used when the reading reaches the warning level.
    pub fn alarm_color(&self) -> Option<Color> {
        self.alarm_color
    }

    /// Sets the alarm colour; `None` restores the default warning and error colours.
    pub fn set_alarm_color(&mut self, color: Option<Color>) {
        if self.alarm_color == color {
            return;
        }
        self.alarm_color = color;
        self.base.request_redraw();
    }

    /// Updates the lower bound and re-clamps value and warning level.
    pub fn set_minimum(&mut self, minimum: f64) {
        if !minimum.is_finite() || minimum == self.range.minimum {
            return;
        }
        self.range = SliderRange::new(minimum, self.range.maximum);
        self.reapply_bounds();
    }

    /// Updates the upper bound and re-clamps value and warning level.
    pub fn set_maximum(&mut self, maximum: f64) {
        if !maximum.is_finite() || maximum == self.range.maximum {
            return;
        }
        self.range = SliderRange::new(self.range.minimum, maximum);
        self.reapply_bounds();
    }

    /// Replaces both bounds and re-clamps value and warning level.
    pub fn set_range(&mut self, minimum: f64, maximum: f64) {
        let range = SliderRange::new(minimum, maximum);
        if range == self.range {
            return;
        }
        self.range = range;
        self.reapply_bounds();
    }

    fn reapply_bounds(&mut self) {
        self.warning_level = self.range.clamp(self.warning_level);
        let next = self.range.clamp(self.value);
        self.commit(next);
        self.base.request_redraw();
    }

    /// Sets the value, clamped into the range.
    pub fn set_value(&mut self, value: f64) {
        let next = self.range.clamp(value);
        self.commit(next);
    }

    /// Sets the warning threshold, clamped into the range.
    pub fn set_warning_level(&mut self, level: f64) {
        let level = if level.is_nan() { self.range.low() } else { self.range.clamp(level) };
        if self.warning_level == level {
            return;
        }
        self.warning_level = level;
        self.base.request_redraw();
    }

    /// Sets the unit suffix.
    pub fn set_unit(&mut self, unit: impl Into<String>) {
        let unit = unit.into();
        if self.unit == unit {
            return;
        }
        self.unit = unit;
        *self.readout_cache.borrow_mut() = None;
        self.base.request_redraw();
    }

    /// Sets the number of tick intervals, raised to at least one.
    pub fn set_tick_count(&mut self, count: u32) {
        let count = count.max(1);
        if self.tick_count == count {
            return;
        }
        self.tick_count = count;
        self.base.request_redraw();
    }

    /// The reading as a `0.0 ..= 1.0` fraction of the range.
    pub fn fraction(&self) -> f64 {
        self.range.fraction_of(self.value)
    }

    /// The fraction at which the warning zone starts.
    pub fn warning_fraction(&self) -> f64 {
        self.range.fraction_of(self.warning_level)
    }

    /// The tube rectangle (excluding the bulb).
    pub fn tube_rect(&self) -> Rect {
        let rect = self.geometry();
        let bulb = self.bulb_radius();
        let center_x = rect.x + rect.width as i32 / 2;
        let tube_width = if self.pipe_width > 0 {
            self.pipe_width.min(rect.width.max(1)).max(1)
        } else {
            (bulb as i32 * 2 / 3).max(4) as u32
        };
        let top = rect.y + EDGE_PADDING;
        let bottom = rect.y + rect.height as i32 - EDGE_PADDING - bulb as i32;
        let height = (bottom - top).max(1) as u32;
        Rect::new(center_x - tube_width as i32 / 2, top, tube_width, height)
    }

    /// The bulb radius in pixels.
    pub fn bulb_radius(&self) -> u32 {
        let rect = self.geometry();
        let by_width = rect.width / 5;
        let by_height = rect.height / 6;
        by_width.min(by_height).max(3)
    }

    /// The bulb centre point.
    pub fn bulb_center(&self) -> Point {
        let rect = self.geometry();
        let radius = self.bulb_radius();
        Point::new(
            rect.x + rect.width as i32 / 2,
            rect.y + rect.height as i32 - EDGE_PADDING - radius as i32,
        )
    }

    /// The y coordinate of the liquid's top surface for the current reading.
    pub fn liquid_top_y(&self) -> i32 {
        let tube = self.tube_rect();
        let fraction = self.fraction();
        let span = (tube.height as f64 * fraction).round() as i32;
        tube.y + tube.height as i32 - span
    }

    /// Maps a pointer position to a temperature reading.
    pub fn value_at_point(&self, pos: Point) -> f64 {
        let tube = self.tube_rect();
        let top = tube.y as f64;
        let bottom = (tube.y + tube.height as i32) as f64;
        let span = (bottom - top).max(1.0);
        let fraction = ((bottom - pos.y as f64) / span).clamp(0.0, 1.0);
        self.range.value_at(fraction)
    }

    /// Stores `value` and emits only when it changed.
    fn commit(&mut self, value: f64) {
        if self.value == value {
            return;
        }
        self.value = value;
        self.value_changed.emit(self.value);
        super::slider_protocol::notify_value_changed(&self.base);
        self.base.request_redraw();
    }

    /// The step applied by keyboard and wheel input.
    fn input_step(&self) -> f64 {
        let span = self.range.span();
        if span > 0.0 && span.is_finite() {
            span / 20.0
        } else {
            1.0
        }
    }
}

impl Widget for Thermometer {
    fn capability_name(&self) -> Option<&'static str> {
        Some("thermometer")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(48, 160)
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for Thermometer {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "value" => Ok(CapabilityValue::Float(self.value())),
            "minimum" => Ok(CapabilityValue::Float(self.minimum())),
            "maximum" => Ok(CapabilityValue::Float(self.maximum())),
            "warning_level" => Ok(CapabilityValue::Float(self.warning_level())),
            "unit" => Ok(CapabilityValue::String(self.unit().into())),
            "tick_count" => Ok(CapabilityValue::UInt(u64::from(self.tick_count()))),
            "pipe_width" => Ok(CapabilityValue::UInt(u64::from(self.pipe_width()))),
            "border_width" => Ok(CapabilityValue::UInt(u64::from(self.border_width()))),
            "alarm_color" => Ok(match self.alarm_color() {
                Some(color) => CapabilityValue::Color(color),
                None => CapabilityValue::Null,
            }),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "value" => {
                let requested = expect_f64(value)?;
                if requested.is_nan() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_value(requested);
                confirm_stored_float(self.get("value")?, requested)
            }
            "minimum" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_minimum(requested);
                confirm_stored_float(self.get("minimum")?, requested)
            }
            "maximum" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_maximum(requested);
                confirm_stored_float(self.get("maximum")?, requested)
            }
            "warning_level" => {
                let requested = expect_f64(value)?;
                if requested.is_nan() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_warning_level(requested);
                confirm_stored_float(self.get("warning_level")?, self.range.clamp(requested))
            }
            "unit" => {
                self.set_unit(expect_string(value)?);
                Ok(())
            }
            "tick_count" => {
                let requested = expect_u32(value)?;
                self.set_tick_count(requested);
                Ok(())
            }
            "pipe_width" => {
                let requested = expect_u32(value)?;
                self.set_pipe_width(requested);
                confirm_stored_uint(self.get("pipe_width")?, requested)
            }
            "border_width" => {
                let requested = expect_u32(value)?;
                self.set_border_width(requested);
                confirm_stored_uint(self.get("border_width")?, requested)
            }
            "alarm_color" => {
                match value {
                    CapabilityValue::Null => self.set_alarm_color(None),
                    CapabilityValue::Color(color) => self.set_alarm_color(Some(color)),
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                }
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "value",
            "minimum",
            "maximum",
            "warning_level",
            "unit",
            "tick_count",
            "pipe_width",
            "border_width",
            "alarm_color",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for Thermometer {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            self.dragging = false;
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                if self.geometry().contains_point(*pos) {
                    self.dragging = true;
                    let next = self.value_at_point(*pos);
                    self.commit(next);
                }
            }
            Event::MouseMove { pos } => {
                if self.dragging {
                    let next = self.value_at_point(*pos);
                    self.commit(next);
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                self.dragging = false;
            }
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y != 0 {
                    let step = self.input_step();
                    let next = self.range.clamp(self.value - scroll.lines_y as f64 * step);
                    self.commit(next);
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                let step = self.input_step();
                let next = match *key {
                    key_codes::LEFT | key_codes::DOWN => self.value - step,
                    key_codes::RIGHT | key_codes::UP => self.value + step,
                    key_codes::PAGE_UP => self.value - step * 5.0,
                    key_codes::PAGE_DOWN => self.value + step * 5.0,
                    key_codes::HOME => self.range.low(),
                    key_codes::END => self.range.high(),
                    _ => return,
                };
                let next = self.range.clamp(next);
                self.commit(next);
            }
            _ => {}
        }
    }
}

impl Draw for Thermometer {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let style = self.base.style();
        let themed = rust_widgets::style::resolved_theme_style_shared("thermometer");
        let (window_background, foreground, accent, muted) =
            match rust_widgets::style::palette_shared() {
                Some(colors) => {
                    (colors.background, colors.foreground, colors.primary, colors.secondary)
                }
                None => (Color::WHITE, Color::BLACK, Color::PRIMARY, Color::rgb(158, 158, 158)),
            };
        let surface = style
            .background_color
            .or_else(|| themed.as_ref().and_then(|resolved| resolved.background_color))
            .unwrap_or(window_background);
        let ink = style
            .text_color
            .or_else(|| themed.as_ref().and_then(|resolved| resolved.text_color))
            .unwrap_or(foreground);
        let accent = themed.as_ref().and_then(|resolved| resolved.border_color).unwrap_or(accent);
        let ink = self.base.disabled_ink_on(ink, surface);
        let accent = self.base.disabled_ink_on(accent, surface);
        let accent = super::slider_protocol::lift_color(
            accent,
            super::slider_protocol::hover_strength(&self.base),
        );

        context.fill_rect(rect, surface);

        let tube = self.tube_rect();
        let bulb_radius = self.bulb_radius();
        let bulb_center = self.bulb_center();

        // Tube background and outline.
        context.fill_rounded_rect(tube, (tube.width / 2).max(1), surface.blend(&muted, 0.2));
        if self.border_width > 0 {
            context.draw_rounded_rect_stroke(tube, (tube.width / 2).max(1), ink, self.border_width);
        }

        // Warning zone: the upper part of the tube from the warning level to the top.
        let warning_fraction = self.warning_fraction().clamp(0.0, 1.0);
        let warning_top = tube.y;
        let warning_bottom =
            tube.y + ((1.0 - warning_fraction) * tube.height as f64).round() as i32;
        if warning_bottom > warning_top {
            context.fill_rect(
                Rect::new(
                    tube.x + 1,
                    warning_top + 1,
                    tube.width.saturating_sub(2),
                    (warning_bottom - warning_top - 1).max(0) as u32,
                ),
                self.alarm_color.unwrap_or(Color::WARNING).with_alpha(70),
            );
        }

        // Liquid column and bulb.
        let liquid_color =
            if self.is_warning() { self.alarm_color.unwrap_or(Color::ERROR) } else { accent };
        let liquid_top = self.liquid_top_y();
        let liquid_height = (tube.y + tube.height as i32 - liquid_top).max(0) as u32;
        if liquid_height > 0 && tube.width > 2 {
            context.fill_rounded_rect(
                Rect::new(tube.x + 1, liquid_top, tube.width - 2, liquid_height),
                ((tube.width - 2) / 2).max(1),
                liquid_color,
            );
        }
        context.fill_circle(bulb_center, bulb_radius, surface.blend(&muted, 0.2));
        context.fill_circle(bulb_center, bulb_radius.saturating_sub(2), liquid_color);
        match self.border_width {
            0 => {}
            1 => context.draw_circle(bulb_center, bulb_radius, ink),
            width => context.draw_circle_stroke(bulb_center, bulb_radius, ink, width),
        }
        // Join the column to the bulb.
        let join_top = bulb_center.y - bulb_radius as i32;
        if liquid_top < join_top && tube.width > 2 {
            context.fill_rect(
                Rect::new(
                    tube.x + 1,
                    liquid_top.max(join_top),
                    tube.width - 2,
                    (join_top - liquid_top.max(join_top)).max(0) as u32,
                ),
                liquid_color,
            );
        }

        // Tick marks on the right side of the tube.
        let tick_out = 6i32.min((rect.width as i32 - tube.width as i32) / 4).max(2);
        let tick_x = (tube.x + tube.width as i32).min(rect.x + rect.width as i32 - 2);
        for index in 0..=self.tick_count {
            let fraction = index as f64 / self.tick_count as f64;
            let y = tube.y + ((1.0 - fraction) * tube.height as f64).round() as i32;
            let len = if index % 2 == 0 { tick_out } else { tick_out / 2 };
            context.draw_line(Point::new(tick_x, y), Point::new(tick_x + len, y), ink);
        }

        // Readout text beside the tube when there is room.
        let font = rust_widgets::widget::metrics::role_font(style, 11.0);
        let mut cache = self.readout_cache.borrow_mut();
        if cache.as_ref().is_none_or(|(bits, _)| *bits != self.value.to_bits()) {
            let readout = if self.unit.is_empty() {
                format!("{:.1}", self.value)
            } else {
                format!("{:.1}{}", self.value, self.unit)
            };
            *cache = Some((self.value.to_bits(), readout));
        }
        let readout = cache.as_ref().map(|(_, text)| text.as_str()).unwrap_or("");
        let label_rect = Rect::new(
            rect.x + 2,
            rect.y + rect.height as i32 - EDGE_PADDING - 12,
            rect.width.saturating_sub(4),
            12,
        );
        if rect.width >= 40 {
            let _ = context.draw_text_line(
                label_rect,
                readout,
                &font,
                ink,
                HorizontalAlignment::Center,
            );
        }
        super::slider_protocol::paint_hover_halo(context, &self.base, rect, accent, 4);
        self.base.draw_focus_ring(context, rect, 4u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermometer_clamps_and_tracks_warning_zone() {
        let mut thermometer = Thermometer::new(Rect::new(0, 0, 48, 200));
        thermometer.set_range(0.0, 100.0);
        thermometer.set_warning_level(80.0);
        thermometer.set_value(150.0);
        assert_eq!(thermometer.value(), 100.0);
        assert!(thermometer.is_warning());
        thermometer.set_value(-5.0);
        assert_eq!(thermometer.value(), 0.0);
        assert!(!thermometer.is_warning());
        thermometer.set_warning_level(200.0);
        assert_eq!(thermometer.warning_level(), 100.0, "warning level clamps into range");
    }

    #[test]
    fn drag_keyboard_and_wheel_change_the_reading() {
        use rust_widgets::core::Point;
        use rust_widgets::event::FocusReason;

        let mut thermometer = Thermometer::new(Rect::new(0, 0, 48, 200));
        thermometer.set_range(0.0, 100.0);
        let top = thermometer.tube_rect().y;
        let bottom = thermometer.tube_rect().y + thermometer.tube_rect().height as i32;
        thermometer.handle_event(&Event::mouse_press(24, top, 1));
        assert!(thermometer.is_dragging());
        assert!(thermometer.value() >= 95.0);
        thermometer.handle_event(&Event::mouse_move(24, bottom));
        assert!(thermometer.value() <= 5.0);
        thermometer.handle_event(&Event::mouse_release(24, bottom, 1, 0));
        assert!(!thermometer.is_dragging());

        thermometer.set_value(50.0);
        thermometer.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        thermometer.handle_event(&Event::KeyPress { key: key_codes::UP, modifiers: 0 });
        assert!(thermometer.value() > 50.0);
        let after_up = thermometer.value();
        thermometer.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert!(thermometer.value() < after_up);
        thermometer.handle_event(&Event::KeyPress { key: key_codes::HOME, modifiers: 0 });
        assert_eq!(thermometer.value(), 0.0);
    }

    #[test]
    fn geometry_keeps_liquid_inside_the_tube() {
        let mut thermometer = Thermometer::new(Rect::new(0, 0, 48, 200));
        thermometer.set_value(0.0);
        let empty_top = thermometer.liquid_top_y();
        thermometer.set_value(100.0);
        let full_top = thermometer.liquid_top_y();
        assert!(full_top <= empty_top);
        assert!(full_top >= thermometer.tube_rect().y);
        assert!(empty_top <= thermometer.tube_rect().y + thermometer.tube_rect().height as i32);
    }

    #[test]
    fn capability_properties_round_trip() {
        let mut thermometer = Thermometer::new(Rect::new(0, 0, 48, 200));
        thermometer.set("value", CapabilityValue::Float(40.0)).unwrap();
        thermometer.set("warning_level", CapabilityValue::Float(70.0)).unwrap();
        thermometer.set("unit", CapabilityValue::String("C".into())).unwrap();
        thermometer.set("tick_count", CapabilityValue::UInt(4)).unwrap();
        assert_eq!(thermometer.get("value"), Ok(CapabilityValue::Float(40.0)));
        assert_eq!(thermometer.get("warning_level"), Ok(CapabilityValue::Float(70.0)));
        assert_eq!(thermometer.get("unit"), Ok(CapabilityValue::String("C".into())));
        assert_eq!(thermometer.get("tick_count"), Ok(CapabilityValue::UInt(4)));
        assert!(thermometer.set("value", CapabilityValue::Float(500.0)).is_err());
        for name in thermometer.property_names() {
            assert!(thermometer.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    #[test]
    fn readout_font_uses_the_theme_chain_instead_of_a_platform_hardcode() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let banned_family = concat!("ar", "ial");
        assert!(
            !include_str!("thermometer.rs").to_ascii_lowercase().contains(banned_family),
            "the thermometer must not hardcode a platform font fallback"
        );
        let mut thermometer = Thermometer::new(Rect::new(0, 0, 48, 200));
        thermometer.set_value(40.0);
        let default_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        let default_boxes = rust_widgets::widget::svg::text_ink_boxes(&default_svg);
        assert_eq!(default_boxes.len(), 1);
        thermometer.set_font(Some(rust_widgets::core::Font::simple("ThemeProbe", 24.0)));
        let themed_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        let themed_boxes = rust_widgets::widget::svg::text_ink_boxes(&themed_svg);
        assert_eq!(themed_boxes.len(), 1);
        assert!(
            themed_boxes[0].3 - themed_boxes[0].1 > default_boxes[0].3 - default_boxes[0].1,
            "the style font reaches the readout"
        );
    }

    #[test]
    fn draw_paints_tube_liquid_and_warning_zone() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        for (w, h) in [(0u32, 0u32), (8, 40), (48, 200), (120, 240)] {
            let mut thermometer = Thermometer::new(Rect::new(0, 0, w, h));
            thermometer.set_value(90.0);
            thermometer.set_unit("C");
            let svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
            assert!(svg.starts_with("<svg"));
        }
    }

    #[test]
    fn pipe_width_and_border_width_change_the_drawn_tube() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut thermometer = Thermometer::new(Rect::new(0, 0, 48, 200));
        assert_eq!(thermometer.pipe_width(), 0, "zero derives the width from the bulb");
        assert_eq!(thermometer.border_width(), 1);
        let auto_width = thermometer.tube_rect().width;
        let default_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        assert!(default_svg.contains("stroke-width=\"1\""));

        thermometer.set_pipe_width(14);
        assert_eq!(thermometer.tube_rect().width, 14);
        assert_ne!(auto_width, 14);
        let wide_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        assert_ne!(default_svg, wide_svg, "the tube width reaches the drawing");

        thermometer.set_border_width(4);
        assert_eq!(thermometer.border_width(), 4);
        let thick_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        assert!(thick_svg.contains("stroke-width=\"4\""), "the outline uses the new width");
        assert_ne!(wide_svg, thick_svg);

        thermometer.set_border_width(0);
        let bare_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        assert!(!bare_svg.contains("stroke-width=\"4\""), "zero hides the outline");
        assert_ne!(thick_svg, bare_svg);

        thermometer.set_pipe_width(0);
        assert_eq!(thermometer.tube_rect().width, auto_width, "zero restores the derived width");
    }

    #[test]
    fn alarm_color_recolours_the_warning_zone_and_liquid() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut thermometer = Thermometer::new(Rect::new(0, 0, 48, 200));
        thermometer.set_value(90.0);
        assert_eq!(thermometer.alarm_color(), None);
        let default_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        assert!(!default_svg.contains("rgba(12,34,56,"));

        thermometer.set_alarm_color(Some(Color::rgb(12, 34, 56)));
        assert_eq!(thermometer.alarm_color(), Some(Color::rgb(12, 34, 56)));
        let alarm_svg = rust_widgets::widget::svg::render_to_svg(&mut thermometer);
        assert!(
            alarm_svg.contains("rgba(12,34,56,1.00)"),
            "the alarm liquid uses the configured colour: {alarm_svg}"
        );
        assert!(
            alarm_svg.contains("rgba(12,34,56,0.27)"),
            "the warning zone is tinted with the alarm colour"
        );

        thermometer.set_alarm_color(None);
        assert!(
            !rust_widgets::widget::svg::render_to_svg(&mut thermometer).contains("rgba(12,34,56,")
        );
    }
}
