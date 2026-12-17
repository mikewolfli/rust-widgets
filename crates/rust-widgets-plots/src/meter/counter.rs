// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Counter — a numeric input with decrement/increment buttons.
//!
//! The control offers three ways to change its integer value: the painted `-` and `+` buttons, a
//! horizontal drag across the value area, and keyboard/wheel stepping. Every write is clamped into
//! the inclusive range.

use core::cell::RefCell;

use rust_widgets::compat::String;
use rust_widgets::core::{Color, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::key_codes;
use rust_widgets::event::{Event, EventHandler, WheelScroll};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::coercion::{
    confirm_stored_int, confirm_stored_uint, expect_i32_in_range, expect_string, expect_u32,
};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::numeric::ordered_clamp_i32;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// Pixels of horizontal drag needed for one step.
const DRAG_PIXELS_PER_STEP: f64 = 8.0;

/// A numeric counter with `-`/`+` buttons and bounded value.
pub struct Counter {
    base: BaseWidget,
    value: i32,
    minimum: i32,
    maximum: i32,
    step: i32,
    /// Optional per-button `(decrement, increment)` step overrides; `None` uses `step`.
    button_steps: Option<(usize, usize)>,
    label: String,
    dragging: bool,
    drag_origin_x: i32,
    drag_origin_value: i32,
    /// The readout text, keyed by the bits of the value it was formatted from.
    ///
    /// The displayed text depends only on the value, so a still counter reuses the string
    /// instead of formatting one per frame.
    readout_cache: RefCell<Option<(u32, String)>>,
    /// Emitted with the new value whenever it changes.
    pub value_changed: Signal1<i32>,
}

impl Counter {
    /// Creates a counter over `0 ..= 100` with value `0` and step `1`.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Counter, geometry, "Counter"),
            value: 0,
            minimum: 0,
            maximum: 100,
            step: 1,
            button_steps: None,
            label: String::new(),
            dragging: false,
            drag_origin_x: 0,
            drag_origin_value: 0,
            readout_cache: RefCell::new(None),
            value_changed: Signal1::new(),
        }
    }

    /// The current value.
    pub fn value(&self) -> i32 {
        self.value
    }

    /// The inclusive lower bound.
    pub fn minimum(&self) -> i32 {
        self.minimum
    }

    /// The inclusive upper bound.
    pub fn maximum(&self) -> i32 {
        self.maximum
    }

    /// The increment applied by one `+`/`-` activation.
    pub fn step(&self) -> i32 {
        self.step
    }

    /// Optional caption drawn beside the value.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Whether a drag over the value area is active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Updates the lower bound and re-clamps the value.
    pub fn set_minimum(&mut self, minimum: i32) {
        if self.minimum == minimum {
            return;
        }
        self.minimum = minimum;
        self.set_value(self.value);
        self.base.request_redraw();
    }

    /// Updates the upper bound and re-clamps the value.
    pub fn set_maximum(&mut self, maximum: i32) {
        if self.maximum == maximum {
            return;
        }
        self.maximum = maximum;
        self.set_value(self.value);
        self.base.request_redraw();
    }

    /// Replaces both bounds, ensuring `maximum >= minimum`, and re-clamps the value.
    pub fn set_range(&mut self, minimum: i32, maximum: i32) {
        let maximum = maximum.max(minimum);
        if self.minimum == minimum && self.maximum == maximum {
            return;
        }
        self.minimum = minimum;
        self.maximum = maximum;
        self.set_value(self.value);
        self.base.request_redraw();
    }

    /// Sets the value, clamped into the range.
    pub fn set_value(&mut self, value: i32) {
        let clamped = ordered_clamp_i32(value, self.minimum, self.maximum);
        if self.value == clamped {
            return;
        }
        self.value = clamped;
        self.value_changed.emit(clamped);
        super::slider_protocol::notify_value_changed(&self.base);
        self.base.request_redraw();
    }

    /// Sets the increment, floored at one so the value can always move.
    pub fn set_step(&mut self, step: i32) {
        let step = step.max(1);
        if self.step == step {
            return;
        }
        self.step = step;
        self.base.request_redraw();
    }

    /// Replaces the optional caption.
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label == label {
            return;
        }
        self.label = label;
        self.base.request_redraw();
    }

    /// The effective `(decrement, increment)` steps used by the two buttons and by
    /// keyboard/wheel stepping. Without an override both equal [`Self::step`].
    pub fn button_steps(&self) -> (usize, usize) {
        self.button_steps.unwrap_or_else(|| (self.step.max(1) as usize, self.step.max(1) as usize))
    }

    /// Sets separate steps for the decrement and increment buttons.
    ///
    /// Each step is floored at one so a click always moves the value. The same directional
    /// steps drive arrow keys and wheel notches; drag stepping keeps using [`Self::step`].
    pub fn set_button_steps(&mut self, decrement_step: usize, increment_step: usize) {
        let next = (decrement_step.max(1), increment_step.max(1));
        if self.button_steps == Some(next) {
            return;
        }
        self.button_steps = Some(next);
        self.base.request_redraw();
    }

    /// Converts a `usize` step into a saturating `i64` delta.
    fn step_delta(step: usize) -> i64 {
        i64::try_from(step).unwrap_or(i64::MAX)
    }

    /// Increments by the increment button step, clamped.
    pub fn increment(&mut self) {
        let (_, increment) = self.button_steps();
        let next = (self.value as i64)
            .saturating_add(Self::step_delta(increment))
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        self.set_value(next);
    }

    /// Decrements by the decrement button step, clamped.
    pub fn decrement(&mut self) {
        let (decrement, _) = self.button_steps();
        let next = (self.value as i64)
            .saturating_sub(Self::step_delta(decrement))
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        self.set_value(next);
    }

    /// The decrement button rectangle.
    pub fn decrement_button_rect(&self) -> Rect {
        let rect = self.geometry();
        let width = rect.width.min(rect.height).max(1);
        Rect::new(rect.x, rect.y, width, rect.height)
    }

    /// The increment button rectangle.
    pub fn increment_button_rect(&self) -> Rect {
        let rect = self.geometry();
        let width = rect.width.min(rect.height).max(1);
        Rect::new(rect.x + rect.width as i32 - width as i32, rect.y, width, rect.height)
    }

    /// The value display rectangle between the two buttons.
    pub fn value_rect(&self) -> Rect {
        let rect = self.geometry();
        let button = rect.width.min(rect.height);
        let inner = rect.width.saturating_sub(button.saturating_mul(2));
        Rect::new(rect.x + button as i32, rect.y, inner, rect.height)
    }
}

impl Widget for Counter {
    fn capability_name(&self) -> Option<&'static str> {
        Some("counter")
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
        Size::new(120, 32)
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Int(*v as i64)
                }))
            }
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for Counter {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "value" => Ok(CapabilityValue::Int(self.value() as i64)),
            "minimum" => Ok(CapabilityValue::Int(self.minimum() as i64)),
            "maximum" => Ok(CapabilityValue::Int(self.maximum() as i64)),
            "step" => Ok(CapabilityValue::Int(self.step() as i64)),
            "label" => Ok(CapabilityValue::String(self.label().into())),
            "decrement_step" => Ok(CapabilityValue::UInt(self.button_steps().0 as u64)),
            "increment_step" => Ok(CapabilityValue::UInt(self.button_steps().1 as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "value" => {
                let requested = expect_i32_in_range(value)?;
                self.set_value(requested);
                confirm_stored_int(self.get("value")?, requested)
            }
            "minimum" => {
                let requested = expect_i32_in_range(value)?;
                self.set_minimum(requested);
                confirm_stored_int(self.get("minimum")?, requested)
            }
            "maximum" => {
                let requested = expect_i32_in_range(value)?;
                self.set_maximum(requested);
                confirm_stored_int(self.get("maximum")?, requested)
            }
            "step" => {
                let requested = expect_i32_in_range(value)?;
                if requested < 1 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_step(requested);
                confirm_stored_int(self.get("step")?, requested)
            }
            "label" => {
                self.set_label(expect_string(value)?);
                Ok(())
            }
            "decrement_step" | "increment_step" => {
                let requested = expect_u32(value)? as usize;
                let (decrement, increment) = self.button_steps();
                if name == "decrement_step" {
                    self.set_button_steps(requested, increment);
                } else {
                    self.set_button_steps(decrement, requested);
                }
                confirm_stored_uint(self.get(name)?, requested.max(1) as u32)
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "value",
            "minimum",
            "maximum",
            "step",
            "label",
            "decrement_step",
            "increment_step",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for Counter {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            self.dragging = false;
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                if self.decrement_button_rect().contains_point(*pos) {
                    self.decrement();
                } else if self.increment_button_rect().contains_point(*pos) {
                    self.increment();
                } else if self.geometry().contains_point(*pos) {
                    self.dragging = true;
                    self.drag_origin_x = pos.x;
                    self.drag_origin_value = self.value;
                    self.base.set_mouse_pressed(true);
                }
            }
            Event::MouseMove { pos } => {
                if self.dragging {
                    let pixels = pos.x as f64 - self.drag_origin_x as f64;
                    let steps = (pixels / DRAG_PIXELS_PER_STEP).round() as i64;
                    let delta = steps.saturating_mul(self.step as i64);
                    let next = (self.drag_origin_value as i64).saturating_add(delta);
                    let next = next.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                    self.set_value(next);
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                if self.dragging {
                    self.dragging = false;
                    self.base.set_mouse_pressed(false);
                }
            }
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y > 0 {
                    self.decrement();
                } else if scroll.lines_y < 0 {
                    self.increment();
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => match *key {
                key_codes::LEFT | key_codes::DOWN => self.decrement(),
                key_codes::RIGHT | key_codes::UP => self.increment(),
                key_codes::PAGE_UP => {
                    let (decrement, _) = self.button_steps();
                    let delta = Self::step_delta(decrement).saturating_mul(10);
                    let next = (self.value as i64)
                        .saturating_sub(delta)
                        .clamp(i32::MIN as i64, i32::MAX as i64)
                        as i32;
                    self.set_value(next);
                }
                key_codes::PAGE_DOWN => {
                    let (_, increment) = self.button_steps();
                    let delta = Self::step_delta(increment).saturating_mul(10);
                    let next = (self.value as i64)
                        .saturating_add(delta)
                        .clamp(i32::MIN as i64, i32::MAX as i64)
                        as i32;
                    self.set_value(next);
                }
                key_codes::HOME => self.set_value(self.minimum),
                key_codes::END => self.set_value(self.maximum),
                _ => {}
            },
            _ => {}
        }
    }
}

impl Draw for Counter {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let style = self.base.style();
        let themed = rust_widgets::style::resolved_theme_style_shared("counter");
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
        context.draw_rect(rect, muted);

        let minus = self.decrement_button_rect();
        let plus = self.increment_button_rect();
        context.fill_rounded_rect(minus, 3, accent.with_alpha(40));
        context.fill_rounded_rect(plus, 3, accent.with_alpha(40));

        // Minus glyph.
        let minus_y = minus.y + minus.height as i32 / 2;
        let pad = (minus.width / 4) as i32;
        context.draw_line(
            Point::new(minus.x + pad, minus_y),
            Point::new(minus.x + minus.width as i32 - pad, minus_y),
            ink,
        );
        // Plus glyph.
        let plus_cx = plus.x + plus.width as i32 / 2;
        let plus_cy = plus.y + plus.height as i32 / 2;
        context.draw_line(
            Point::new(plus.x + pad, plus_cy),
            Point::new(plus.x + plus.width as i32 - pad, plus_cy),
            ink,
        );
        context.draw_line(
            Point::new(plus_cx, plus.y + pad),
            Point::new(plus_cx, plus.y + plus.height as i32 - pad),
            ink,
        );

        let mut cache = self.readout_cache.borrow_mut();
        let key = self.value as u32;
        if cache.as_ref().is_none_or(|(bits, _)| *bits != key) {
            *cache = Some((key, self.value.to_string()));
        }
        let text = cache.as_ref().map(|(_, text)| text.as_str()).unwrap_or("");
        let font = rust_widgets::widget::metrics::role_font(style, 12.0);
        let value_rect = self.value_rect();
        let text_rect = Rect::new(value_rect.x, value_rect.y, value_rect.width, value_rect.height);
        context.draw_text_line_ellipsis(text_rect, text, &font, ink, HorizontalAlignment::Center);
        if !self.label.is_empty() {
            let label_rect = Rect::new(
                value_rect.x,
                value_rect.y + value_rect.height as i32,
                value_rect.width,
                (rect.height / 2).max(1),
            );
            context.draw_text_line_ellipsis(
                label_rect,
                &self.label,
                &font,
                ink.with_alpha(180),
                HorizontalAlignment::Center,
            );
        }
        super::slider_protocol::paint_hover_halo(context, &self.base, rect, accent, 3);
        self.base.draw_focus_ring(context, rect, 3u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_clamps_buttons_keyboard_wheel_and_drag() {
        use rust_widgets::event::FocusReason;

        let mut counter = Counter::new(Rect::new(0, 0, 120, 32));
        counter.set_range(0, 10);
        counter.set_step(2);

        // Clicking the plus button increments, the minus button decrements.
        counter.handle_event(&Event::mouse_press(110, 16, 1));
        assert_eq!(counter.value(), 2);
        counter.handle_event(&Event::mouse_press(10, 16, 1));
        assert_eq!(counter.value(), 0);
        counter.handle_event(&Event::mouse_press(10, 16, 1));
        assert_eq!(counter.value(), 0, "clamped at the minimum");

        // Wheel.
        counter.handle_event(&Event::Wheel { delta: Point::new(0, -1), modifiers: 0 });
        assert_eq!(counter.value(), 2);
        counter.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(counter.value(), 0);

        // Keyboard.
        counter.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        counter.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(counter.value(), 2);
        counter.handle_event(&Event::KeyPress { key: key_codes::END, modifiers: 0 });
        assert_eq!(counter.value(), 10);
        counter.handle_event(&Event::KeyPress { key: key_codes::HOME, modifiers: 0 });
        assert_eq!(counter.value(), 0);

        // Drag across the value area: 2 * 8 px moves one step at step 2.
        counter.handle_event(&Event::mouse_press(50, 16, 1));
        assert!(counter.is_dragging());
        counter.handle_event(&Event::mouse_move(66, 16));
        assert_eq!(counter.value(), 4);
        counter.handle_event(&Event::mouse_move(1200, 16));
        assert_eq!(counter.value(), 10, "drag clamps at the maximum");
        counter.handle_event(&Event::mouse_release(1200, 16, 1, 0));
        assert!(!counter.is_dragging());
    }

    #[test]
    fn capability_properties_round_trip_and_validate() {
        let mut counter = Counter::new(Rect::new(0, 0, 120, 32));
        counter.set("value", CapabilityValue::Int(5)).unwrap();
        counter.set("minimum", CapabilityValue::Int(-10)).unwrap();
        counter.set("maximum", CapabilityValue::Int(10)).unwrap();
        counter.set("step", CapabilityValue::Int(2)).unwrap();
        counter.set("label", CapabilityValue::String("count".into())).unwrap();
        assert_eq!(counter.get("value"), Ok(CapabilityValue::Int(5)));
        assert_eq!(counter.get("minimum"), Ok(CapabilityValue::Int(-10)));
        assert_eq!(counter.get("maximum"), Ok(CapabilityValue::Int(10)));
        assert_eq!(counter.get("step"), Ok(CapabilityValue::Int(2)));
        assert_eq!(counter.get("label"), Ok(CapabilityValue::String("count".into())));
        assert!(counter.set("step", CapabilityValue::Int(0)).is_err());
        assert!(counter.set("value", CapabilityValue::Int(100)).is_err());
        for name in counter.property_names() {
            assert!(counter.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    #[test]
    fn draw_paints_buttons_and_value_without_panicking() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        for (w, h) in [(0u32, 0u32), (10, 10), (120, 32)] {
            let mut counter = Counter::new(Rect::new(0, 0, w, h));
            counter.set_value(7);
            counter.set_label("n");
            let svg = rust_widgets::widget::svg::render_to_svg(&mut counter);
            assert!(svg.starts_with("<svg"));
        }
    }

    #[test]
    fn readout_font_uses_the_theme_chain_instead_of_a_platform_hardcode() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let banned_family = concat!("ar", "ial");
        assert!(
            !include_str!("counter.rs").to_ascii_lowercase().contains(banned_family),
            "the counter must not hardcode a platform font fallback"
        );
        let mut counter = Counter::new(Rect::new(0, 0, 120, 32));
        counter.set_value(7);
        counter.set_label("n");
        let default_svg = rust_widgets::widget::svg::render_to_svg(&mut counter);
        let default_boxes = rust_widgets::widget::svg::text_ink_boxes(&default_svg);
        assert_eq!(default_boxes.len(), 2, "value and label are both painted");
        counter.set_font(Some(rust_widgets::core::Font::simple("ThemeProbe", 28.0)));
        let themed_svg = rust_widgets::widget::svg::render_to_svg(&mut counter);
        let themed_boxes = rust_widgets::widget::svg::text_ink_boxes(&themed_svg);
        assert_eq!(themed_boxes.len(), 2);
        let default_height = default_boxes[0].3 - default_boxes[0].1;
        let themed_height = themed_boxes[0].3 - themed_boxes[0].1;
        assert!(themed_height > default_height, "the style font reaches the readout");
    }

    #[test]
    fn button_steps_drive_buttons_wheel_and_keyboard_per_direction() {
        use rust_widgets::event::FocusReason;

        let mut counter = Counter::new(Rect::new(0, 0, 120, 32));
        counter.set_range(0, 100);
        counter.set_step(1);
        assert_eq!(counter.button_steps(), (1, 1), "default follows step");

        counter.set_button_steps(2, 5);
        assert_eq!(counter.button_steps(), (2, 5));

        // Plus button uses the increment step, minus button the decrement step.
        counter.handle_event(&Event::mouse_press(110, 16, 1));
        assert_eq!(counter.value(), 5);
        counter.handle_event(&Event::mouse_press(10, 16, 1));
        assert_eq!(counter.value(), 3);

        // Wheel up increments, wheel down decrements.
        counter.handle_event(&Event::Wheel { delta: Point::new(0, -1), modifiers: 0 });
        assert_eq!(counter.value(), 8);
        counter.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(counter.value(), 6);

        // Arrow keys use the directional step too, and Page keys scale that step by ten.
        counter.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        counter.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(counter.value(), 11);
        counter.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert_eq!(counter.value(), 9);
        counter.handle_event(&Event::KeyPress { key: key_codes::PAGE_DOWN, modifiers: 0 });
        assert_eq!(counter.value(), 59);
        counter.handle_event(&Event::KeyPress { key: key_codes::PAGE_UP, modifiers: 0 });
        assert_eq!(counter.value(), 39);

        // Drag keeps the general step rather than either button override.
        counter.set_value(0);
        counter.handle_event(&Event::mouse_press(50, 16, 1));
        counter.handle_event(&Event::mouse_move(58, 16));
        assert_eq!(counter.value(), 1);
        counter.handle_event(&Event::mouse_release(58, 16, 1, 0));

        // Zero is floored at one, matching set_step.
        counter.set_button_steps(0, 0);
        assert_eq!(counter.button_steps(), (1, 1));
    }
}
