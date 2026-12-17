// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Knob — a rotary control with a face, an indicator pointer and a tick ring.

use super::slider_protocol::{SliderProtocol, SliderRange, TickSpec};
use rust_widgets::core::{Color, Point, Rect, Size};
use rust_widgets::event::key_codes;
use rust_widgets::event::{Event, EventHandler, WheelScroll};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{GenericSignal, Signal1};
use rust_widgets::widget::capability::coercion::{
    confirm_stored_float, expect_bool, expect_f64, expect_u32, normalize_key,
};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// The start of the knob's sweep in radians: lower-left, leaving the gap at the bottom.
const SWEEP_START: f64 = std::f64::consts::PI * 0.75;
/// The angular sweep of the knob's scale (270 degrees).
const SWEEP: f64 = std::f64::consts::PI * 1.5;
/// Radius of the centre hub painted over the pointer pivot.
const HUB_RADIUS: u32 = 4;

/// How a [`Knob`] paints its pointer marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KnobMarkerStyle {
    /// A thin radial line ending in a small dot (the historical pointer).
    #[default]
    Tick,
    /// A filled triangle tapering toward the reading.
    Triangle,
    /// A filled dot at the pointer tip.
    Dot,
    /// A short, thick radial bar near the rim.
    Nub,
}

impl KnobMarkerStyle {
    /// The token published by the `marker_style` property.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tick => "tick",
            Self::Triangle => "triangle",
            Self::Dot => "dot",
            Self::Nub => "nub",
        }
    }

    /// Parses a published token.
    pub fn from_token(token: &str) -> Option<Self> {
        match normalize_key(token).as_str() {
            "tick" => Some(Self::Tick),
            "triangle" => Some(Self::Triangle),
            "dot" => Some(Self::Dot),
            "nub" => Some(Self::Nub),
            _ => None,
        }
    }
}

/// A rotary knob with a face, pointer indicator and optional tick ring.
pub struct Knob {
    base: BaseWidget,
    range: SliderRange,
    step: f64,
    value: f64,
    inverted: bool,
    ticks: TickSpec,
    ticks_visible: bool,
    total_angle: f64,
    marker_style: KnobMarkerStyle,
    dragging: bool,
    /// Emitted with the new value whenever it changes.
    pub value_changed: Signal1<f64>,
    /// Emitted when a primary press starts a drag on the knob face.
    pub knob_pressed: GenericSignal,
    /// Emitted when a drag ends.
    pub knob_released: GenericSignal,
}

impl Knob {
    /// Creates a knob over `0.0 ..= 100.0` with value `0.0`, step `1.0` and a visible tick ring.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Knob, geometry, "Knob"),
            range: SliderRange::new(0.0, 100.0),
            step: 1.0,
            value: 0.0,
            inverted: false,
            ticks: TickSpec::default(),
            ticks_visible: true,
            total_angle: SWEEP,
            marker_style: KnobMarkerStyle::Tick,
            dragging: false,
            value_changed: Signal1::new(),
            knob_pressed: GenericSignal::new(),
            knob_released: GenericSignal::new(),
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

    /// The protocol step.
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Whether the visual scale is reversed.
    pub fn inverted(&self) -> bool {
        self.inverted
    }

    /// The tick specification.
    pub fn ticks(&self) -> TickSpec {
        self.ticks
    }

    /// Whether the tick ring is drawn.
    pub fn ticks_visible(&self) -> bool {
        self.ticks_visible
    }

    /// Whether a pointer drag is active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// The angular span of the knob's scale in radians. Defaults to 270 degrees.
    pub fn total_angle(&self) -> f64 {
        self.total_angle
    }

    /// Sets the angular span of the knob's scale in radians.
    ///
    /// Non-finite, non-positive and larger-than-full-turn values are ignored. The pointer, the
    /// tick ring and the pointer hit test all read this span.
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

    /// How the pointer marker is painted.
    pub fn marker_style(&self) -> KnobMarkerStyle {
        self.marker_style
    }

    /// Sets the pointer marker style.
    pub fn set_marker_style(&mut self, style: KnobMarkerStyle) {
        if self.marker_style == style {
            return;
        }
        self.marker_style = style;
        self.base.request_redraw();
    }

    /// Updates the lower bound and re-clamps the value.
    pub fn set_minimum(&mut self, minimum: f64) {
        if !minimum.is_finite() || minimum == self.range.minimum {
            return;
        }
        self.range = SliderRange::new(minimum, self.range.maximum);
        let next = self.quantize(self.range.clamp(self.value));
        self.commit(next);
        self.base.request_redraw();
    }

    /// Updates the upper bound and re-clamps the value.
    pub fn set_maximum(&mut self, maximum: f64) {
        if !maximum.is_finite() || maximum == self.range.maximum {
            return;
        }
        self.range = SliderRange::new(self.range.minimum, maximum);
        let next = self.quantize(self.range.clamp(self.value));
        self.commit(next);
        self.base.request_redraw();
    }

    /// Replaces both bounds and re-clamps the value.
    pub fn set_range(&mut self, minimum: f64, maximum: f64) {
        let range = SliderRange::new(minimum, maximum);
        if range == self.range {
            return;
        }
        self.range = range;
        let next = self.quantize(self.range.clamp(self.value));
        self.commit(next);
        self.base.request_redraw();
    }

    /// Sets the value, clamping into the range.
    pub fn set_value(&mut self, value: f64) {
        let next = self.range.clamp(value);
        self.commit(next);
    }

    /// Sets the step used for stepping and pointer quantisation. Zero or negative is ignored.
    pub fn set_step(&mut self, step: f64) {
        if !step.is_finite() || step <= 0.0 || self.step == step {
            return;
        }
        self.step = step;
        self.base.request_redraw();
    }

    /// Enables or disables the inverted visual direction.
    pub fn set_inverted(&mut self, inverted: bool) {
        if self.inverted == inverted {
            return;
        }
        self.inverted = inverted;
        self.base.request_redraw();
    }

    /// Replaces the tick specification.
    pub fn set_ticks(&mut self, ticks: TickSpec) {
        if self.ticks == ticks {
            return;
        }
        self.ticks = ticks;
        self.base.request_redraw();
    }

    /// Sets the major tick spacing.
    pub fn set_tick_spacing(&mut self, spacing: f64) {
        if !spacing.is_finite() || spacing <= 0.0 {
            return;
        }
        let mut ticks = self.ticks;
        ticks.spacing = spacing;
        self.set_ticks(ticks);
    }

    /// Sets the number of minor intervals per major tick.
    pub fn set_minor_per_major(&mut self, count: u32) {
        let mut ticks = self.ticks;
        ticks.minor_per_major = count.max(1);
        self.set_ticks(ticks);
    }

    /// Shows or hides the tick ring.
    pub fn set_ticks_visible(&mut self, visible: bool) {
        if self.ticks_visible == visible {
            return;
        }
        self.ticks_visible = visible;
        self.base.request_redraw();
    }

    /// The knob centre.
    pub fn center(&self) -> Point {
        let rect = self.geometry();
        Point::new(
            rect.x.saturating_add(rect.width as i32 / 2),
            rect.y.saturating_add(rect.height as i32 / 2),
        )
    }

    /// The outer radius of the knob face.
    pub fn radius(&self) -> u32 {
        let rect = self.geometry();
        (rect.width.min(rect.height) / 2).saturating_sub(4)
    }

    /// The visual fraction occupied by the pointer.
    pub fn visual_fraction(&self) -> f64 {
        if self.range.is_degenerate() {
            return 0.0;
        }
        self.value_to_fraction(self.value).clamp(0.0, 1.0)
    }

    /// The pointer tip for a `0.0 ..= 1.0` visual fraction.
    fn pointer_for(&self, fraction: f64) -> Point {
        let center = self.center();
        let radius = self.radius() as f32;
        let angle = (SWEEP_START as f32 + fraction as f32 * self.total_angle as f32)
            .rem_euclid(std::f32::consts::TAU);
        let length = (radius * 0.72).max(1.0);
        Point::new(
            center.x + (angle.cos() * length).round() as i32,
            center.y + (angle.sin() * length).round() as i32,
        )
    }

    /// The current pointer tip.
    pub fn pointer_tip(&self) -> Point {
        self.pointer_for(self.visual_fraction())
    }

    /// Maps a pointer position to a value on the knob's scale.
    pub fn value_at_point(&self, pos: Point) -> f64 {
        let center = self.center();
        let dx = pos.x as f64 - center.x as f64;
        let dy = pos.y as f64 - center.y as f64;
        if dx == 0.0 && dy == 0.0 {
            return self.value;
        }
        let angle = dy.atan2(dx);
        let sweep = self.total_angle;
        if sweep <= 0.0 {
            return self.value;
        }
        let progress = (angle - SWEEP_START).rem_euclid(2.0 * std::f64::consts::PI);
        let fraction = if progress <= sweep {
            progress / sweep
        } else {
            let to_end = progress - sweep;
            let to_start = 2.0 * std::f64::consts::PI - progress;
            if to_start < to_end {
                0.0
            } else {
                1.0
            }
        };
        self.fraction_to_value(fraction)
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
}

impl SliderProtocol for Knob {
    fn range(&self) -> SliderRange {
        self.range
    }

    fn step(&self) -> f64 {
        self.step
    }

    fn inverted(&self) -> bool {
        self.inverted
    }

    fn ticks(&self) -> TickSpec {
        self.ticks
    }
}

impl Widget for Knob {
    fn capability_name(&self) -> Option<&'static str> {
        Some("knob")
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
        Size::new(72, 72)
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            "knob_pressed" => Some(EventSignalRef::unit("knob_pressed", &self.knob_pressed)),
            "knob_released" => Some(EventSignalRef::unit("knob_released", &self.knob_released)),
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for Knob {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "minimum" => Ok(CapabilityValue::Float(self.minimum())),
            "maximum" => Ok(CapabilityValue::Float(self.maximum())),
            "value" => Ok(CapabilityValue::Float(self.value())),
            "step" => Ok(CapabilityValue::Float(self.step())),
            "inverted" => Ok(CapabilityValue::Bool(self.inverted())),
            "tick_spacing" => Ok(CapabilityValue::Float(self.ticks.spacing)),
            "minor_per_major" => Ok(CapabilityValue::UInt(u64::from(self.ticks.minor_per_major))),
            "ticks_visible" => Ok(CapabilityValue::Bool(self.ticks_visible())),
            "total_angle" => Ok(CapabilityValue::Float(self.total_angle())),
            "marker_style" => Ok(CapabilityValue::String(self.marker_style().as_str().into())),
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
            "inverted" => {
                self.set_inverted(expect_bool(value)?);
                Ok(())
            }
            "tick_spacing" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested <= 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_tick_spacing(requested);
                confirm_stored_float(self.get("tick_spacing")?, requested)
            }
            "minor_per_major" => {
                let requested = expect_u32(value)?;
                self.set_minor_per_major(requested);
                Ok(())
            }
            "ticks_visible" => {
                self.set_ticks_visible(expect_bool(value)?);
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
            "marker_style" => {
                let CapabilityValue::String(token) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let Some(style) = KnobMarkerStyle::from_token(&token) else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_marker_style(style);
                Ok(())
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
            "inverted",
            "tick_spacing",
            "minor_per_major",
            "ticks_visible",
            "total_angle",
            "marker_style",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for Knob {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            if self.dragging {
                self.dragging = false;
                self.base.request_redraw();
            }
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                let center = self.center();
                let dx = pos.x as f64 - center.x as f64;
                let dy = pos.y as f64 - center.y as f64;
                let radius = self.radius() as f64;
                if dx * dx + dy * dy <= radius * radius {
                    self.knob_pressed.emit();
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
                if self.dragging {
                    self.dragging = false;
                    self.knob_released.emit();
                }
            }
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y != 0 {
                    let next = self.quantize(self.value - scroll.lines_y as f64 * self.step);
                    let clamped = self.range.clamp(next);
                    self.commit(clamped);
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                let page = self.step * 10.0;
                let next = match *key {
                    key_codes::LEFT | key_codes::DOWN => self.quantize(self.value - self.step),
                    key_codes::RIGHT | key_codes::UP => self.quantize(self.value + self.step),
                    key_codes::PAGE_UP => self.quantize(self.value - page),
                    key_codes::PAGE_DOWN => self.quantize(self.value + page),
                    key_codes::HOME => self.range.low(),
                    key_codes::END => self.range.high(),
                    _ => return,
                };
                let clamped = self.range.clamp(next);
                self.commit(clamped);
            }
            _ => {}
        }
    }
}

impl Draw for Knob {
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
        let themed = rust_widgets::style::resolved_theme_style_shared("knob");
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

        // Tick ring sits between the face and the control rim.
        if self.ticks_visible {
            let ring_outer = radius as f64;
            let ring_inner = (ring_outer * 0.86).max(1.0);
            let tick_len = (ring_outer - ring_inner).max(1.0);
            let draw_tick = |context: &mut RenderContext, value: f64, length: f64| {
                let fraction = self.value_to_fraction(value).clamp(0.0, 1.0);
                let angle = (SWEEP_START + fraction * self.total_angle) as f32;
                let (sin, cos) = angle.sin_cos();
                let outer = Point::new(
                    center.x + (cos * ring_outer as f32).round() as i32,
                    center.y + (sin * ring_outer as f32).round() as i32,
                );
                let inner = Point::new(
                    center.x + (cos * (ring_outer - length) as f32).round() as i32,
                    center.y + (sin * (ring_outer - length) as f32).round() as i32,
                );
                context.draw_line(outer, inner, ink);
            };
            for value in self.ticks.major_ticks(self.range) {
                draw_tick(context, value, tick_len);
            }
            for value in self.ticks.minor_ticks(self.range) {
                draw_tick(context, value, (tick_len * 0.5).max(1.0));
            }
        }

        let face_radius = (radius as f64 * 0.78).max(1.0) as u32;
        let face_color = surface.blend(&muted, 0.18);
        context.fill_circle(center, face_radius, face_color);
        context.draw_circle(center, face_radius, ink);

        let tip = self.pointer_tip();
        let dx = (tip.x - center.x) as f32;
        let dy = (tip.y - center.y) as f32;
        let length = (dx * dx + dy * dy).sqrt();
        let (ux, uy) = if length > 0.0 { (dx / length, dy / length) } else { (1.0, 0.0) };
        match self.marker_style {
            KnobMarkerStyle::Tick => {
                context.draw_line_stroke(center, tip, accent, 2);
                context.fill_circle(tip, 2, accent);
            }
            KnobMarkerStyle::Triangle => {
                let base_x = center.x as f32 + ux * (radius as f32 * 0.45);
                let base_y = center.y as f32 + uy * (radius as f32 * 0.45);
                let half = (radius as f32 * 0.12).max(2.0);
                let left = Point::new(
                    (base_x - uy * half).round() as i32,
                    (base_y + ux * half).round() as i32,
                );
                let right = Point::new(
                    (base_x + uy * half).round() as i32,
                    (base_y - ux * half).round() as i32,
                );
                context.draw_path(&[tip, left, right], true, accent, true, 1);
            }
            KnobMarkerStyle::Dot => {
                let dot_radius = (radius / 10).clamp(2, 6);
                context.fill_circle(tip, dot_radius, accent);
            }
            KnobMarkerStyle::Nub => {
                let inner_x = center.x as f32 + ux * (radius as f32 * 0.52);
                let inner_y = center.y as f32 + uy * (radius as f32 * 0.52);
                let inner = Point::new(inner_x.round() as i32, inner_y.round() as i32);
                let width = (radius / 14).clamp(2, 6);
                context.draw_line_stroke(inner, tip, accent, width);
            }
        }
        context.fill_circle(center, HUB_RADIUS, ink);
        super::slider_protocol::paint_hover_halo(context, &self.base, rect, accent, 4);
        self.base.draw_focus_ring(context, rect, 4u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_clamps_and_quantises_through_the_protocol() {
        let mut knob = Knob::new(Rect::new(0, 0, 80, 80));
        knob.set_range(0.0, 100.0);
        knob.set_step(10.0);
        knob.set_value(150.0);
        assert_eq!(knob.value(), 100.0);
        knob.set_value(-5.0);
        assert_eq!(knob.value(), 0.0);
        assert_eq!(knob.quantize(27.0), 30.0);
        assert_eq!(knob.clamp_value(250.0), 100.0);
    }

    #[test]
    fn drag_keyboard_and_wheel_interact_with_the_knob() {
        use rust_widgets::core::Point;
        use rust_widgets::event::FocusReason;

        let mut knob = Knob::new(Rect::new(0, 0, 80, 80));
        knob.set_range(0.0, 100.0);
        knob.set_step(5.0);
        // Press at the top of the face: the middle of the 270-degree sweep.
        knob.handle_event(&Event::mouse_press(40, 10, 1));
        assert!(knob.is_dragging());
        assert!((45.0..=55.0).contains(&knob.value()));
        let pressed = knob.value();
        knob.handle_event(&Event::mouse_move(14, 66));
        assert!(knob.value() < pressed);
        knob.handle_event(&Event::mouse_release(14, 66, 1, 0));
        assert!(!knob.is_dragging());

        knob.set_value(50.0);
        knob.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        knob.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(knob.value(), 55.0);
        knob.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert_eq!(knob.value(), 50.0);
        knob.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(knob.value(), 45.0);

        // A click in the corner is outside the painted face and must not grab.
        knob.handle_event(&Event::mouse_press(1, 1, 1));
        assert!(!knob.is_dragging());
    }

    #[test]
    fn capability_properties_round_trip() {
        let mut knob = Knob::new(Rect::new(0, 0, 80, 80));
        knob.set("value", CapabilityValue::Float(30.0)).unwrap();
        knob.set("step", CapabilityValue::Float(5.0)).unwrap();
        knob.set("inverted", CapabilityValue::Bool(true)).unwrap();
        knob.set("tick_spacing", CapabilityValue::Float(25.0)).unwrap();
        knob.set("ticks_visible", CapabilityValue::Bool(false)).unwrap();
        assert_eq!(knob.get("value"), Ok(CapabilityValue::Float(30.0)));
        assert_eq!(knob.get("step"), Ok(CapabilityValue::Float(5.0)));
        assert_eq!(knob.get("inverted"), Ok(CapabilityValue::Bool(true)));
        assert_eq!(knob.get("tick_spacing"), Ok(CapabilityValue::Float(25.0)));
        assert_eq!(knob.get("ticks_visible"), Ok(CapabilityValue::Bool(false)));
        assert!(knob.set("value", CapabilityValue::Float(200.0)).is_err());
        for name in knob.property_names() {
            assert!(knob.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    #[test]
    fn draw_paints_face_pointer_and_tick_ring() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut knob = Knob::new(Rect::new(0, 0, 120, 120));
        knob.set_range(0.0, 100.0);
        knob.set_tick_spacing(20.0);
        knob.set_value(40.0);
        let svg = rust_widgets::widget::svg::render_to_svg(&mut knob);
        assert!(svg.contains("<line"), "ticks and pointer produce lines: {svg}");
        knob.set_ticks_visible(false);
        let bare = rust_widgets::widget::svg::render_to_svg(&mut knob);
        assert!(bare.matches("<line").count() < svg.matches("<line").count());
    }

    #[test]
    fn marker_style_defaults_to_tick_and_round_trips_tokens() {
        let mut knob = Knob::new(Rect::new(0, 0, 80, 80));
        assert_eq!(knob.marker_style(), KnobMarkerStyle::Tick);
        assert_eq!(KnobMarkerStyle::Tick.as_str(), "tick");
        assert_eq!(KnobMarkerStyle::from_token("triangle"), Some(KnobMarkerStyle::Triangle));
        assert_eq!(KnobMarkerStyle::from_token("dot"), Some(KnobMarkerStyle::Dot));
        assert_eq!(KnobMarkerStyle::from_token("nub"), Some(KnobMarkerStyle::Nub));
        assert_eq!(KnobMarkerStyle::from_token("bogus"), None);
        knob.set_marker_style(KnobMarkerStyle::Nub);
        assert_eq!(knob.marker_style(), KnobMarkerStyle::Nub);
    }

    #[test]
    fn total_angle_steers_the_pointer_ticks_and_hit_test() {
        let mut knob = Knob::new(Rect::new(0, 0, 100, 100));
        knob.set_range(0.0, 100.0);
        assert!((knob.total_angle() - SWEEP).abs() < 1e-9);
        knob.set_value(0.0);
        let start_tip = knob.pointer_tip();
        knob.set_value(50.0);
        let default_mid = knob.pointer_tip();

        knob.set_total_angle(SWEEP / 2.0);
        assert!((knob.total_angle() - SWEEP / 2.0).abs() < 1e-9);
        knob.set_value(0.0);
        assert_eq!(knob.pointer_tip(), start_tip, "the origin angle is unchanged");
        knob.set_value(50.0);
        let narrowed_mid = knob.pointer_tip();
        assert_ne!(default_mid, narrowed_mid, "the pointer follows the narrower scale");
        let round_trip = knob.value_at_point(narrowed_mid);
        assert!((round_trip - 50.0).abs() <= 1.0, "hit test agrees with the pointer: {round_trip}");

        // Invalid spans are refused.
        knob.set_total_angle(0.0);
        knob.set_total_angle(-1.0);
        knob.set_total_angle(f64::NAN);
        knob.set_total_angle(2.0 * std::f64::consts::PI + 0.1);
        assert!((knob.total_angle() - SWEEP / 2.0).abs() < 1e-9);
    }

    #[test]
    fn marker_styles_paint_distinct_markers() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let styles = [
            KnobMarkerStyle::Tick,
            KnobMarkerStyle::Triangle,
            KnobMarkerStyle::Dot,
            KnobMarkerStyle::Nub,
        ];
        let mut rendered = rust_widgets::compat::Vec::new();
        for style in styles {
            let mut knob = Knob::new(Rect::new(0, 0, 120, 120));
            knob.set_range(0.0, 100.0);
            knob.set_value(40.0);
            knob.set_ticks_visible(false);
            knob.set_marker_style(style);
            let svg = rust_widgets::widget::svg::render_to_svg(&mut knob);
            if style == KnobMarkerStyle::Triangle {
                assert!(svg.contains("<path"), "triangle marker is filled as a path: {svg}");
            }
            if style == KnobMarkerStyle::Dot {
                assert!(!svg.contains("<line"), "dot marker draws no radial line: {svg}");
            }
            rendered.push(svg);
        }
        for i in 0..rendered.len() {
            for j in (i + 1)..rendered.len() {
                assert_ne!(rendered[i], rendered[j], "markers {i} and {j} must differ");
            }
        }
    }
}
