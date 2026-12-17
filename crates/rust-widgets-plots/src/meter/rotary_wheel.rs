// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Rotary wheel — an infinitely rotating wheel mapped onto a bounded value range.
//!
//! The wheel follows the pointer's angle around its centre on both mouse and touch input. In
//! wrapping mode the range repeats as the wheel turns; with wrapping disabled the value clamps to
//! the ends instead. A wheel notch or keyboard step moves by the protocol step.

use super::slider_protocol::{SliderProtocol, SliderRange, TickSpec};
use rust_widgets::core::{Color, Point, Rect, Size};
use rust_widgets::event::key_codes;
use rust_widgets::event::{Event, EventHandler, WheelScroll};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{GenericSignal, Signal1};
use rust_widgets::widget::capability::coercion::{confirm_stored_float, expect_bool, expect_f64};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// The angular sweep of a non-wrapping wheel.
const SWEEP: f64 = std::f64::consts::PI * 1.5;
/// The start angle of a non-wrapping wheel (lower-left, leaving the gap at the bottom).
const SWEEP_START: f64 = std::f64::consts::PI * 0.75;
/// Hub radius painted at the centre of the wheel.
const HUB_RADIUS: u32 = 4;
/// Inertia mass used by default: zero leaves the existing immediate-stop drag behaviour.
const DEFAULT_MASS: f32 = 0.0;
/// Largest accepted inertia mass, keeping the time constant finite.
const MAX_MASS: f32 = 100.0;
/// Assumed interval between pointer-move samples when deriving a coast velocity.
const DRAG_SAMPLE_MS: f64 = 16.0;
/// Decay time constant in milliseconds per unit of mass.
const INERTIA_DECAY_MS_PER_MASS: f64 = 400.0;
/// Velocity below which the coast is considered settled (value units per millisecond).
const INERTIA_MIN_VELOCITY: f64 = 0.001;

/// An infinitely rotatable wheel control with optional wrapping.
pub struct RotaryWheel {
    base: BaseWidget,
    range: SliderRange,
    step: f64,
    value: f64,
    wrapping: bool,
    total_angle: f64,
    mass: f32,
    /// Angular coast velocity in value units per millisecond, zero when settled.
    inertia_velocity: f64,
    dragging: bool,
    active_touch: Option<u64>,
    /// Emitted with the new value whenever it changes.
    pub value_changed: Signal1<f64>,
    /// Emitted when an interaction starts on the wheel.
    pub wheel_pressed: GenericSignal,
    /// Emitted when an interaction ends.
    pub wheel_released: GenericSignal,
}

impl RotaryWheel {
    /// Creates a wrapping wheel over `0.0 ..= 100.0` with value `0.0` and step `1.0`.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::RotaryWheel, geometry, "RotaryWheel"),
            range: SliderRange::new(0.0, 100.0),
            step: 1.0,
            value: 0.0,
            wrapping: true,
            total_angle: SWEEP,
            mass: DEFAULT_MASS,
            inertia_velocity: 0.0,
            dragging: false,
            active_touch: None,
            value_changed: Signal1::new(),
            wheel_pressed: GenericSignal::new(),
            wheel_released: GenericSignal::new(),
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

    /// The current value.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The step applied by wheel and keyboard input.
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Whether the value wraps around the range.
    pub fn wrapping(&self) -> bool {
        self.wrapping
    }

    /// Whether a pointer or touch drag is active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// The visual sweep angle of a non-wrapping wheel in radians. Defaults to 270 degrees.
    pub fn total_angle(&self) -> f64 {
        self.total_angle
    }

    /// Sets the visual sweep angle in radians for non-wrapping layout.
    ///
    /// Non-finite, non-positive and larger-than-full-turn values are ignored. The indicator and
    /// the pointer hit test share this span so the needle and the hit target stay in phase.
    pub fn set_total_angle(&mut self, angle: f64) {
        if !angle.is_finite()
            || angle <= 0.0
            || angle > 2.0 * std::f64::consts::PI
            || self.total_angle == angle
        {
            return;
        }
        self.total_angle = angle;
        self.base.request_redraw();
    }

    /// The inertia mass applied after a drag release. Zero disables inertia.
    pub fn mass(&self) -> f32 {
        self.mass
    }

    /// Sets the inertia mass. Heavier values coast longer after release; zero stops inertia and
    /// restores the immediate-stop drag behaviour.
    pub fn set_mass(&mut self, mass: f32) {
        if !mass.is_finite() || mass < 0.0 {
            return;
        }
        let mass = mass.min(MAX_MASS);
        if self.mass == mass {
            return;
        }
        self.mass = mass;
        if mass <= 0.0 {
            self.inertia_velocity = 0.0;
        }
        self.base.request_redraw();
    }

    /// Updates the lower bound and re-maps the current value.
    pub fn set_minimum(&mut self, minimum: f64) {
        if !minimum.is_finite() || minimum == self.range.minimum {
            return;
        }
        self.range = SliderRange::new(minimum, self.range.maximum);
        let next = self.normalize(self.value);
        self.commit(next);
        self.base.request_redraw();
    }

    /// Updates the upper bound and re-maps the current value.
    pub fn set_maximum(&mut self, maximum: f64) {
        if !maximum.is_finite() || maximum == self.range.maximum {
            return;
        }
        self.range = SliderRange::new(self.range.minimum, maximum);
        let next = self.normalize(self.value);
        self.commit(next);
        self.base.request_redraw();
    }

    /// Replaces both bounds and re-maps the current value.
    pub fn set_range(&mut self, minimum: f64, maximum: f64) {
        let range = SliderRange::new(minimum, maximum);
        if range == self.range {
            return;
        }
        self.range = range;
        let next = self.normalize(self.value);
        self.commit(next);
        self.base.request_redraw();
    }

    /// Sets the value, wrapping or clamping according to [`Self::wrapping`].
    pub fn set_value(&mut self, value: f64) {
        let next = self.normalize(value);
        self.commit(next);
    }

    /// Sets the wheel/keyboard step. Negative, non-finite or zero values are ignored.
    pub fn set_step(&mut self, step: f64) {
        if !step.is_finite() || step <= 0.0 || self.step == step {
            return;
        }
        self.step = step;
        self.base.request_redraw();
    }

    /// Enables or disables wrap-around behaviour.
    pub fn set_wrapping(&mut self, wrapping: bool) {
        if self.wrapping == wrapping {
            return;
        }
        self.wrapping = wrapping;
        self.base.request_redraw();
    }

    /// The wheel's centre point.
    pub fn center(&self) -> Point {
        let rect = self.geometry();
        Point::new(
            rect.x.saturating_add(rect.width as i32 / 2),
            rect.y.saturating_add(rect.height as i32 / 2),
        )
    }

    /// The wheel's radius.
    pub fn radius(&self) -> u32 {
        let rect = self.geometry();
        (rect.width.min(rect.height) / 2).saturating_sub(4)
    }

    /// Maps `value` through wrapping or clamping.
    fn normalize(&self, value: f64) -> f64 {
        if !value.is_finite() {
            if value == f64::INFINITY {
                return self.range.high();
            }
            if value == f64::NEG_INFINITY {
                return self.range.low();
            }
            return self.range.low();
        }
        if self.wrapping {
            let span = self.range.span();
            if span <= 0.0 {
                self.range.low()
            } else {
                self.range.low() + (value - self.range.low()).rem_euclid(span)
            }
        } else {
            self.range.clamp(value)
        }
    }

    /// The value a pointer position names on the wheel's scale.
    pub fn value_at_point(&self, pos: Point) -> f64 {
        let center = self.center();
        let dx = pos.x as f64 - center.x as f64;
        let dy = pos.y as f64 - center.y as f64;
        if dx == 0.0 && dy == 0.0 {
            return self.value;
        }
        let angle = dy.atan2(dx);
        let fraction = if self.wrapping {
            ((angle + std::f64::consts::PI) / (2.0 * std::f64::consts::PI)).rem_euclid(1.0)
        } else {
            let sweep = self.total_angle;
            if sweep <= 0.0 {
                return self.value;
            }
            let progress = (angle - SWEEP_START).rem_euclid(2.0 * std::f64::consts::PI);
            if progress <= sweep {
                progress / sweep
            } else {
                let to_end = progress - sweep;
                let to_start = 2.0 * std::f64::consts::PI - progress;
                if to_start < to_end {
                    0.0
                } else {
                    1.0
                }
            }
        };
        let raw = self.range.low() + fraction * self.range.span();
        self.range.clamp(
            self.range.low()
                + ((raw - self.range.low()) / self.step.max(f64::EPSILON)).round()
                    * self.step.max(f64::EPSILON),
        )
    }

    /// The shortest signed value delta between two positions, unwrapping when wrapping is on.
    fn signed_delta(&self, from: f64, to: f64) -> f64 {
        if self.wrapping {
            let span = self.range.span();
            if span > 0.0 {
                let delta = to - from;
                return ((delta + span / 2.0).rem_euclid(span)) - span / 2.0;
            }
        }
        to - from
    }

    /// Advances the inertia coast by `delta_ms`; returns whether more frames are owed.
    fn advance_inertia(&mut self, delta_ms: u32) -> bool {
        if self.mass <= 0.0
            || delta_ms == 0
            || self.range.is_degenerate()
            || self.inertia_velocity.abs() < INERTIA_MIN_VELOCITY
        {
            self.inertia_velocity = 0.0;
            return false;
        }
        let dt = f64::from(delta_ms);
        let step = self.inertia_velocity * dt;
        if !step.is_finite() || step == 0.0 {
            self.inertia_velocity = 0.0;
            return false;
        }
        let before = self.value;
        let next = self.normalize(self.value + step);
        self.commit(next);
        if !self.wrapping && self.value == before {
            // The value reached a bound; no motion is left to integrate.
            self.inertia_velocity = 0.0;
            return false;
        }
        let tau = f64::from(self.mass) * INERTIA_DECAY_MS_PER_MASS;
        let decay = if tau > 0.0 { (-dt / tau).exp() } else { 0.0 };
        self.inertia_velocity *= decay;
        if !self.inertia_velocity.is_finite() || self.inertia_velocity.abs() < INERTIA_MIN_VELOCITY
        {
            self.inertia_velocity = 0.0;
            return false;
        }
        true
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

    fn handle_pointer_press(&mut self, pos: Point) -> bool {
        if !self.geometry().contains_point(pos) {
            return false;
        }
        self.wheel_pressed.emit();
        self.inertia_velocity = 0.0;
        self.dragging = true;
        let next = self.value_at_point(pos);
        self.commit(next);
        true
    }

    fn handle_pointer_move(&mut self, pos: Point) {
        if self.dragging {
            let next = self.value_at_point(pos);
            let delta = self.signed_delta(self.value, next);
            if delta != 0.0 && delta.is_finite() {
                self.inertia_velocity = delta / DRAG_SAMPLE_MS;
            }
            self.commit(next);
        }
    }

    fn end_drag(&mut self) {
        if self.dragging {
            self.dragging = false;
            self.active_touch = None;
            if self.mass <= 0.0 || self.inertia_velocity.abs() < INERTIA_MIN_VELOCITY {
                self.inertia_velocity = 0.0;
            } else {
                self.base.request_redraw();
            }
            self.wheel_released.emit();
        }
    }
}

impl SliderProtocol for RotaryWheel {
    fn range(&self) -> SliderRange {
        self.range
    }

    fn step(&self) -> f64 {
        self.step
    }

    fn inverted(&self) -> bool {
        false
    }

    fn ticks(&self) -> TickSpec {
        TickSpec::new((self.range.span() / 10.0).max(f64::EPSILON))
    }
}

impl Widget for RotaryWheel {
    fn capability_name(&self) -> Option<&'static str> {
        Some("rotary_wheel")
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
        Size::new(96, 96)
    }

    /// Advances the inertia coast after a drag release.
    fn tick(&mut self, delta_ms: u32) -> bool {
        self.advance_inertia(delta_ms)
    }

    fn is_animating(&self) -> bool {
        self.mass > 0.0
            && self.inertia_velocity.abs() >= INERTIA_MIN_VELOCITY
            && !self.range.is_degenerate()
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            "wheel_pressed" => Some(EventSignalRef::unit("wheel_pressed", &self.wheel_pressed)),
            "wheel_released" => Some(EventSignalRef::unit("wheel_released", &self.wheel_released)),
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for RotaryWheel {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "minimum" => Ok(CapabilityValue::Float(self.minimum())),
            "maximum" => Ok(CapabilityValue::Float(self.maximum())),
            "value" => Ok(CapabilityValue::Float(self.value())),
            "step" => Ok(CapabilityValue::Float(self.step())),
            "wrapping" => Ok(CapabilityValue::Bool(self.wrapping())),
            "total_angle" => Ok(CapabilityValue::Float(self.total_angle())),
            "mass" => Ok(CapabilityValue::Float(f64::from(self.mass()))),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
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
            "value" => {
                let requested = expect_f64(value)?;
                if requested.is_nan() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_value(requested);
                confirm_stored_float(self.get("value")?, requested)
            }
            "step" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested <= 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_step(requested);
                confirm_stored_float(self.get("step")?, requested)
            }
            "wrapping" => {
                self.set_wrapping(expect_bool(value)?);
                Ok(())
            }
            "total_angle" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_total_angle(requested);
                confirm_stored_float(self.get("total_angle")?, requested)
            }
            "mass" => {
                let requested = expect_f64(value)? as f32;
                if !requested.is_finite() || requested < 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_mass(requested);
                confirm_stored_float(self.get("mass")?, f64::from(requested))
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "minimum",
            "maximum",
            "value",
            "step",
            "wrapping",
            "total_angle",
            "mass",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for RotaryWheel {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            self.inertia_velocity = 0.0;
            self.end_drag();
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                self.handle_pointer_press(*pos);
            }
            Event::MouseMove { pos } => self.handle_pointer_move(*pos),
            Event::MouseRelease { button, .. } if *button == 1 => self.end_drag(),
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y != 0 {
                    self.inertia_velocity = 0.0;
                    let delta_value = -scroll.lines_y as f64 * self.step;
                    let next = self.normalize(self.value + delta_value);
                    self.commit(next);
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                self.inertia_velocity = 0.0;
                match *key {
                    key_codes::LEFT | key_codes::DOWN => {
                        let next = self.normalize(self.value - self.step);
                        self.commit(next);
                    }
                    key_codes::RIGHT | key_codes::UP => {
                        let next = self.normalize(self.value + self.step);
                        self.commit(next);
                    }
                    key_codes::PAGE_UP => {
                        let next = self.normalize(self.value - self.step * 10.0);
                        self.commit(next);
                    }
                    key_codes::PAGE_DOWN => {
                        let next = self.normalize(self.value + self.step * 10.0);
                        self.commit(next);
                    }
                    key_codes::HOME => self.commit(self.range.low()),
                    key_codes::END => self.commit(self.range.high()),
                    _ => {}
                }
            }
            // Touch input is compiled whenever the full widget profile is active (meter is gated
            // on the device profile, and every device profile enables parent touch support).
            Event::TouchBegin { pos, touch_id } => {
                if self.handle_pointer_press(*pos) {
                    self.active_touch = Some(*touch_id);
                }
            }
            Event::TouchMove { pos, touch_id } => {
                if self.active_touch == Some(*touch_id) {
                    self.handle_pointer_move(*pos);
                }
            }
            Event::TouchEnd { touch_id, .. } if self.active_touch == Some(*touch_id) => {
                self.end_drag();
            }
            _ => {}
        }
    }
}

impl Draw for RotaryWheel {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let radius = self.radius();
        if radius == 0 {
            return;
        }
        let center = self.center();
        let style = self.base.style();
        let themed = rust_widgets::style::resolved_theme_style_shared("rotary_wheel");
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
        context.fill_circle(center, radius, surface.blend(&muted, 0.25));
        context.draw_circle(center, radius, ink);
        context.draw_circle(center, radius.saturating_sub(3), muted);

        // Spokes around the wheel make the rotation visible.
        let spoke_count = 12usize;
        let outer = radius.saturating_sub(2) as f32;
        let inner = (radius as f32 * 0.62).max(1.0);
        for index in 0..spoke_count {
            let angle = index as f32 / spoke_count as f32 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            context.draw_line(
                Point::new(
                    center.x + (cos * inner).round() as i32,
                    center.y + (sin * inner).round() as i32,
                ),
                Point::new(
                    center.x + (cos * outer).round() as i32,
                    center.y + (sin * outer).round() as i32,
                ),
                ink,
            );
        }

        let fraction = self.value_to_fraction(self.value).clamp(0.0, 1.0);
        let angle = if self.wrapping {
            fraction as f32 * std::f32::consts::TAU - std::f32::consts::PI
        } else {
            SWEEP_START as f32 + fraction as f32 * self.total_angle as f32
        };
        let indicator_radius = (radius as f32 * 0.82).max(1.0);
        let indicator = Point::new(
            center.x + (angle.cos() * indicator_radius).round() as i32,
            center.y + (angle.sin() * indicator_radius).round() as i32,
        );
        context.draw_line_stroke(center, indicator, accent, 2);
        context.fill_circle(indicator, 3, accent);
        context.fill_circle(center, HUB_RADIUS, ink);
        super::slider_protocol::paint_hover_halo(context, &self.base, rect, accent, 4);
        self.base.draw_focus_ring(context, rect, 4u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_maps_values_around_the_ring_and_clamps_when_disabled() {
        let mut wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
        wheel.set_range(0.0, 100.0);
        assert!(wheel.wrapping());
        wheel.set_value(105.0);
        assert_eq!(wheel.value(), 5.0);
        wheel.set_value(-5.0);
        assert_eq!(wheel.value(), 95.0);
        wheel.set_wrapping(false);
        wheel.set_value(150.0);
        assert_eq!(wheel.value(), 100.0);
        wheel.set_value(-20.0);
        assert_eq!(wheel.value(), 0.0);
    }

    #[test]
    fn mouse_drag_rotates_and_release_ends_drag() {
        let mut wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
        wheel.set_range(0.0, 100.0);
        wheel.handle_event(&Event::mouse_press(50, 5, 1));
        assert!(wheel.is_dragging());
        let first = wheel.value();
        assert!(first > 0.0);
        wheel.handle_event(&Event::mouse_move(95, 50));
        assert!(wheel.is_dragging());
        wheel.handle_event(&Event::mouse_release(95, 50, 1, 0));
        assert!(!wheel.is_dragging());
        let after_release = wheel.value();
        wheel.handle_event(&Event::mouse_move(50, 95));
        assert_eq!(wheel.value(), after_release);
    }

    #[test]
    fn touch_drag_is_tracked_per_touch_id() {
        let mut wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
        wheel.set_range(0.0, 100.0);
        wheel.handle_event(&Event::TouchBegin { pos: Point::new(50, 5), touch_id: 7 });
        assert!(wheel.is_dragging());
        let before = wheel.value();
        wheel.handle_event(&Event::TouchMove { pos: Point::new(95, 50), touch_id: 7 });
        assert_ne!(wheel.value(), before);
        // A different finger must not move this drag.
        let moved = wheel.value();
        wheel.handle_event(&Event::TouchMove { pos: Point::new(5, 50), touch_id: 9 });
        assert_eq!(wheel.value(), moved);
        wheel.handle_event(&Event::TouchEnd { pos: Point::new(95, 50), touch_id: 7 });
        assert!(!wheel.is_dragging());
    }

    #[test]
    fn keyboard_and_wheel_step_and_clamp_or_wrap() {
        use rust_widgets::event::FocusReason;

        let mut wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
        wheel.set_range(0.0, 100.0);
        wheel.set_step(5.0);
        wheel.set_value(0.0);
        wheel.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        wheel.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(wheel.value(), 5.0);
        wheel.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert_eq!(wheel.value(), 0.0);
        wheel.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert_eq!(wheel.value(), 95.0, "wrapping steps below the minimum around the range");
        wheel.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(wheel.value(), 90.0);
        wheel.set_wrapping(false);
        wheel.set_value(0.0);
        wheel.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert_eq!(wheel.value(), 0.0, "clamping holds the minimum when wrapping is off");
    }

    #[test]
    fn capability_properties_round_trip() {
        let mut wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
        wheel.set("value", CapabilityValue::Float(25.0)).unwrap();
        wheel.set("step", CapabilityValue::Float(2.5)).unwrap();
        wheel.set("wrapping", CapabilityValue::Bool(false)).unwrap();
        assert_eq!(wheel.get("value"), Ok(CapabilityValue::Float(25.0)));
        assert_eq!(wheel.get("step"), Ok(CapabilityValue::Float(2.5)));
        assert_eq!(wheel.get("wrapping"), Ok(CapabilityValue::Bool(false)));
        assert!(wheel.set("step", CapabilityValue::Float(0.0)).is_err());
        for name in wheel.property_names() {
            assert!(wheel.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    #[test]
    fn draw_paints_without_panicking_at_degenerate_sizes() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        for side in [0u32, 1, 8, 100] {
            let mut wheel = RotaryWheel::new(Rect::new(0, 0, side, side));
            wheel.set_value(25.0);
            let svg = rust_widgets::widget::svg::render_to_svg(&mut wheel);
            assert!(svg.starts_with("<svg"));
        }
    }

    #[test]
    fn total_angle_steers_the_non_wrapping_indicator_and_hit_test() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
        wheel.set_range(0.0, 100.0);
        wheel.set_wrapping(false);
        assert!((wheel.total_angle() - SWEEP).abs() < 1e-9);
        wheel.set_value(50.0);
        let default_svg = rust_widgets::widget::svg::render_to_svg(&mut wheel);
        let top_default = wheel.value_at_point(Point::new(50, 5));
        assert!((top_default - 50.0).abs() <= 1.0, "top is the midpoint of the default sweep");

        wheel.set_total_angle(SWEEP / 2.0);
        assert!((wheel.total_angle() - SWEEP / 2.0).abs() < 1e-9);
        let narrowed_svg = rust_widgets::widget::svg::render_to_svg(&mut wheel);
        assert_ne!(default_svg, narrowed_svg, "the indicator follows the narrower sweep");
        let top_narrow = wheel.value_at_point(Point::new(50, 5));
        assert!(top_narrow >= 99.0, "top is now the end of the sweep: {top_narrow}");

        wheel.set_total_angle(0.0);
        wheel.set_total_angle(-1.0);
        wheel.set_total_angle(f64::NAN);
        wheel.set_total_angle(2.0 * std::f64::consts::PI + 0.1);
        assert!((wheel.total_angle() - SWEEP / 2.0).abs() < 1e-9);
    }

    #[test]
    fn inertia_mass_coasts_after_release_and_heavier_settles_later() {
        fn released(mass: f32) -> RotaryWheel {
            let mut wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
            wheel.set_range(0.0, 1000.0);
            wheel.set_mass(mass);
            wheel.handle_event(&Event::mouse_press(50, 5, 1));
            wheel.handle_event(&Event::mouse_move(51, 5));
            wheel.handle_event(&Event::mouse_release(51, 5, 1, 0));
            assert!(!wheel.is_dragging());
            wheel
        }
        fn settle(mut wheel: RotaryWheel) -> (u32, f64) {
            let start = wheel.value();
            let mut ticks = 0u32;
            loop {
                let moving = <RotaryWheel as Widget>::tick(&mut wheel, 16);
                ticks += 1;
                if !moving {
                    break;
                }
                assert!(ticks < 5000, "inertia must settle in a bounded number of ticks");
            }
            assert!(!wheel.is_animating(), "settled wheel reports no animation");
            (ticks, wheel.value() - start)
        }

        // The default mass is zero: the historical immediate-stop behaviour is unchanged.
        let default_wheel = RotaryWheel::new(Rect::new(0, 0, 100, 100));
        assert_eq!(default_wheel.mass(), 0.0);
        assert!(!default_wheel.is_animating());
        let mut off = released(0.0);
        let settled = off.value();
        assert!(!off.is_animating());
        assert!(!<RotaryWheel as Widget>::tick(&mut off, 16));
        assert_eq!(off.value(), settled, "mass 0 must not coast");

        // A positive mass coasts past the release value and heavier masses settle later.
        let light = released(0.5);
        let heavy = released(2.0);
        assert!(light.is_animating());
        assert!(heavy.is_animating());
        let (light_ticks, light_travel) = settle(light);
        let (heavy_ticks, heavy_travel) = settle(heavy);
        assert!(light_travel.abs() > 0.0, "the light wheel keeps moving after release");
        assert!(heavy_travel.abs() > light_travel.abs(), "heavier mass coasts further");
        assert!(heavy_ticks > light_ticks, "heavier mass takes longer to settle");

        // Setting mass back to zero stops an active coast immediately.
        let mut stopped = released(1.0);
        assert!(stopped.is_animating());
        stopped.set_mass(0.0);
        assert!(!stopped.is_animating());
        let held = stopped.value();
        assert!(!<RotaryWheel as Widget>::tick(&mut stopped, 16));
        assert_eq!(stopped.value(), held);

        // Invalid masses are ignored.
        stopped.set_mass(1.0);
        stopped.set_mass(-1.0);
        stopped.set_mass(f32::NAN);
        stopped.set_mass(f32::INFINITY);
        assert_eq!(stopped.mass(), 1.0);
        stopped.set_mass(f32::MAX);
        assert_eq!(stopped.mass(), 100.0, "the mass is capped to keep the time constant finite");
    }
}
