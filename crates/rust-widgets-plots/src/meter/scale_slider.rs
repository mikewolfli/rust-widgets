// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Scale slider — a slider with a shared slider protocol and a drawn tick scale.
//!
//! Unlike the parent crate's plain [`Slider`](rust_widgets::widget::WidgetKind::Slider), this
//! control exposes the range/step/invert/tick contract from
//! [`super::slider_protocol`] and paints those ticks beside the groove. It supports both
//! horizontal and vertical layouts, pointer dragging, wheel scrolling and keyboard stepping.

use super::slider_protocol::{SliderProtocol, SliderRange, TickSpec};
use rust_widgets::core::{Color, Orientation, Point, Rect, Size};
use rust_widgets::event::key_codes;
use rust_widgets::event::{Event, EventHandler, WheelScroll};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{GenericSignal, Signal1};
use rust_widgets::widget::capability::coercion::{
    confirm_stored_float, confirm_stored_uint, expect_bool, expect_f64, expect_orientation,
    expect_u32,
};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// Padding from the control edge to the groove's travel span.
const TRACK_PADDING: i32 = 9;
/// Diameter of the draggable handle.
const HANDLE_RADIUS: u32 = 7;
/// Half-thickness of the groove.
const GROOVE_HALF: u32 = 3;
/// Length of a major tick mark.
const MAJOR_TICK_LEN: i32 = 8;
/// Length of a minor tick mark.
const MINOR_TICK_LEN: i32 = 4;

/// A slider with an explicit scale and shared value protocol.
///
/// `value` is clamped into the configured range on every write. Pointer positions and wheel
/// notches are quantised through [`SliderProtocol::quantize`], so a stepped slider only lands
/// on reachable values. Inversion flips the visual direction without changing the underlying
/// numeric range.
pub struct ScaleSlider {
    base: BaseWidget,
    range: SliderRange,
    step: f64,
    value: f64,
    inverted: bool,
    ticks: TickSpec,
    orientation: Orientation,
    /// Whether the groove track and its filled portion are painted.
    groove: bool,
    dragging: bool,
    /// Emitted with the new value whenever it actually changes.
    pub value_changed: Signal1<f64>,
    /// Emitted when a primary press lands on the control and begins a drag.
    pub slider_pressed: GenericSignal,
    /// Emitted when a drag or press ends.
    pub slider_released: GenericSignal,
}

impl ScaleSlider {
    /// Creates a horizontal slider over `0.0 ..= 100.0` with value `0.0` and step `1.0`.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::ScaleSlider, geometry, "ScaleSlider"),
            range: SliderRange::new(0.0, 100.0),
            step: 1.0,
            value: 0.0,
            inverted: false,
            ticks: TickSpec::default(),
            orientation: Orientation::Horizontal,
            groove: true,
            dragging: false,
            value_changed: Signal1::new(),
            slider_pressed: GenericSignal::new(),
            slider_released: GenericSignal::new(),
        }
    }

    /// The inclusive lower bound of the range.
    pub fn minimum(&self) -> f64 {
        self.range.minimum
    }

    /// The inclusive upper bound of the range.
    pub fn maximum(&self) -> f64 {
        self.range.maximum
    }

    /// The current value.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The protocol step used by stepping and quantisation.
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Whether the visual direction is reversed.
    pub fn inverted(&self) -> bool {
        self.inverted
    }

    /// The tick specification for the scale.
    pub fn ticks(&self) -> TickSpec {
        self.ticks
    }

    /// The current layout orientation.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Whether the layout is vertical.
    pub fn is_vertical(&self) -> bool {
        self.orientation == Orientation::Vertical
    }

    /// Whether a primary pointer drag is currently active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Whether the groove track is painted. Defaults to `true`.
    pub fn groove(&self) -> bool {
        self.groove
    }

    /// Shows or hides the groove track (and its filled portion). The handle, ticks and pointer
    /// mapping keep working when the groove is hidden.
    pub fn set_groove(&mut self, groove: bool) {
        if self.groove == groove {
            return;
        }
        self.groove = groove;
        self.base.request_redraw();
    }

    /// Updates the lower bound and re-clamps the current value.
    pub fn set_minimum(&mut self, minimum: f64) {
        if !minimum.is_finite() || minimum == self.range.minimum {
            return;
        }
        self.range = SliderRange::new(minimum, self.range.maximum);
        let clamped = self.quantize(self.range.clamp(self.value));
        self.commit(clamped);
        self.base.request_redraw();
    }

    /// Updates the upper bound and re-clamps the current value.
    pub fn set_maximum(&mut self, maximum: f64) {
        if !maximum.is_finite() || maximum == self.range.maximum {
            return;
        }
        self.range = SliderRange::new(self.range.minimum, maximum);
        let clamped = self.quantize(self.range.clamp(self.value));
        self.commit(clamped);
        self.base.request_redraw();
    }

    /// Replaces both bounds and re-clamps the current value.
    pub fn set_range(&mut self, minimum: f64, maximum: f64) {
        let range = SliderRange::new(minimum, maximum);
        if range == self.range {
            return;
        }
        self.range = range;
        let clamped = self.quantize(self.range.clamp(self.value));
        self.commit(clamped);
        self.base.request_redraw();
    }

    /// Sets the value, clamping it into the current range.
    ///
    /// A no-op when the clamped value equals the current one.
    pub fn set_value(&mut self, value: f64) {
        let clamped = self.range.clamp(value);
        self.commit(clamped);
    }

    /// Sets the protocol step. A non-finite or negative value is ignored; zero disables
    /// quantisation.
    pub fn set_step(&mut self, step: f64) {
        if !step.is_finite() || step < 0.0 || self.step == step {
            return;
        }
        self.step = step;
        self.base.request_redraw();
    }

    /// Enables or disables the reversed visual direction.
    pub fn set_inverted(&mut self, inverted: bool) {
        if self.inverted == inverted {
            return;
        }
        self.inverted = inverted;
        self.base.request_redraw();
    }

    /// Replaces the complete tick specification.
    pub fn set_ticks(&mut self, ticks: TickSpec) {
        if self.ticks == ticks {
            return;
        }
        self.ticks = ticks;
        self.base.request_redraw();
    }

    /// Sets the spacing between major ticks.
    pub fn set_tick_spacing(&mut self, spacing: f64) {
        if !spacing.is_finite() || spacing <= 0.0 {
            return;
        }
        let mut ticks = self.ticks;
        ticks.spacing = spacing;
        self.set_ticks(ticks);
    }

    /// Sets the number of minor intervals between major ticks.
    pub fn set_minor_per_major(&mut self, count: u32) {
        let mut ticks = self.ticks;
        ticks.minor_per_major = count.max(1);
        self.set_ticks(ticks);
    }

    /// Enables or disables minor tick drawing.
    pub fn set_show_minor(&mut self, show: bool) {
        let mut ticks = self.ticks;
        ticks.show_minor = show;
        self.set_ticks(ticks);
    }

    /// Sets the layout orientation.
    pub fn set_orientation(&mut self, orientation: Orientation) {
        if self.orientation == orientation {
            return;
        }
        self.orientation = orientation;
        self.base.request_redraw();
    }

    /// Convenience setter for [`Orientation::Vertical`].
    pub fn set_vertical(&mut self, vertical: bool) {
        self.set_orientation(if vertical {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        });
    }

    /// The fraction of the visual track occupied by the handle, including inversion.
    pub fn visual_fraction(&self) -> f64 {
        if self.range.is_degenerate() {
            return 0.0;
        }
        self.value_to_fraction(self.value).clamp(0.0, 1.0)
    }

    /// The groove rectangle the handle travels along.
    pub fn groove_rect(&self) -> Rect {
        let rect = self.geometry();
        let (x, y, width, height) = if self.is_vertical() {
            let x = rect.x + rect.width as i32 / 2;
            let span = (rect.height as i32 - TRACK_PADDING * 2).max(0);
            (x - GROOVE_HALF as i32, rect.y + TRACK_PADDING, GROOVE_HALF * 2, span as u32)
        } else {
            let y = rect.y + rect.height as i32 / 2;
            let span = (rect.width as i32 - TRACK_PADDING * 2).max(0);
            (rect.x + TRACK_PADDING, y - GROOVE_HALF as i32, span as u32, GROOVE_HALF * 2)
        };
        Rect::new(x, y, width, height)
    }

    /// The handle's centre for a `0.0 ..= 1.0` visual fraction.
    fn handle_center_for(&self, fraction: f64) -> Point {
        let rect = self.geometry();
        let fraction = fraction.clamp(0.0, 1.0);
        if self.is_vertical() {
            let top = rect.y + TRACK_PADDING;
            let span = (rect.height as i32 - TRACK_PADDING * 2).max(0) as f64;
            // The value increases upward in a vertical layout.
            let y = top + (span * (1.0 - fraction)).round() as i32;
            Point::new(rect.x + rect.width as i32 / 2, y)
        } else {
            let left = rect.x + TRACK_PADDING;
            let span = (rect.width as i32 - TRACK_PADDING * 2).max(0) as f64;
            let x = left + (span * fraction).round() as i32;
            Point::new(x, rect.y + rect.height as i32 / 2)
        }
    }

    /// The handle centre for the current value.
    pub fn handle_center(&self) -> Point {
        self.handle_center_for(self.visual_fraction())
    }

    /// Maps a pointer position to a value on the slider's scale.
    pub fn value_at_point(&self, pos: Point) -> f64 {
        let rect = self.geometry();
        if self.is_vertical() {
            let top = (rect.y + TRACK_PADDING) as f64;
            let span = ((rect.height as i32 - TRACK_PADDING * 2).max(1)) as f64;
            let fraction = ((top + span - pos.y as f64) / span).clamp(0.0, 1.0);
            self.fraction_to_value(fraction)
        } else {
            let left = (rect.x + TRACK_PADDING) as f64;
            let span = ((rect.width as i32 - TRACK_PADDING * 2).max(1)) as f64;
            let fraction = ((pos.x as f64 - left) / span).clamp(0.0, 1.0);
            self.fraction_to_value(fraction)
        }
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

impl SliderProtocol for ScaleSlider {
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

impl Widget for ScaleSlider {
    fn capability_name(&self) -> Option<&'static str> {
        Some("scale_slider")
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
        if self.is_vertical() {
            Size::new(32, 160)
        } else {
            Size::new(160, 32)
        }
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            "slider_pressed" => Some(EventSignalRef::unit("slider_pressed", &self.slider_pressed)),
            "slider_released" => {
                Some(EventSignalRef::unit("slider_released", &self.slider_released))
            }
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for ScaleSlider {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "minimum" => Ok(CapabilityValue::Float(self.minimum())),
            "maximum" => Ok(CapabilityValue::Float(self.maximum())),
            "value" => Ok(CapabilityValue::Float(self.value())),
            "step" => Ok(CapabilityValue::Float(self.step())),
            "inverted" => Ok(CapabilityValue::Bool(self.inverted())),
            "tick_spacing" => Ok(CapabilityValue::Float(self.ticks.spacing)),
            "minor_per_major" => Ok(CapabilityValue::UInt(u64::from(self.ticks.minor_per_major))),
            "show_minor" => Ok(CapabilityValue::Bool(self.ticks.show_minor)),
            "orientation" => Ok(CapabilityValue::String(
                match self.orientation {
                    Orientation::Horizontal => "horizontal",
                    Orientation::Vertical => "vertical",
                }
                .into(),
            )),
            "groove" => Ok(CapabilityValue::Bool(self.groove())),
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
                if !requested.is_finite() || requested < 0.0 {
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
                confirm_stored_uint(self.get("minor_per_major")?, requested.max(1))
            }
            "show_minor" => {
                self.set_show_minor(expect_bool(value)?);
                Ok(())
            }
            "orientation" => {
                let orientation = expect_orientation(value)?;
                self.set_orientation(orientation);
                Ok(())
            }
            "groove" => {
                self.set_groove(expect_bool(value)?);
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
            "show_minor",
            "orientation",
            "groove",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for ScaleSlider {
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
                if self.geometry().contains_point(*pos) {
                    self.slider_pressed.emit();
                    self.dragging = true;
                    let value = self.value_at_point(*pos);
                    self.commit(value);
                }
            }
            Event::MouseMove { pos } => {
                if self.dragging {
                    let value = self.value_at_point(*pos);
                    self.commit(value);
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                if self.dragging {
                    self.dragging = false;
                    self.slider_released.emit();
                }
            }
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y != 0 {
                    let step = if self.step > 0.0 { self.step } else { 1.0 };
                    let delta_value = -scroll.lines_y as f64 * step;
                    let next = self.quantize(self.range.clamp(self.value + delta_value));
                    self.commit(next);
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                let step = if self.step > 0.0 { self.step } else { 1.0 };
                let page = step * 10.0;
                let next = match *key {
                    key_codes::LEFT | key_codes::DOWN => self.quantize(self.value - step),
                    key_codes::RIGHT | key_codes::UP => self.quantize(self.value + step),
                    key_codes::PAGE_UP => self.quantize(self.value - page),
                    key_codes::PAGE_DOWN => self.quantize(self.value + page),
                    key_codes::HOME => self.range.low(),
                    key_codes::END => self.range.high(),
                    _ => return,
                };
                self.commit(self.range.clamp(next));
            }
            _ => {}
        }
    }
}

impl Draw for ScaleSlider {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let style = self.base.style();
        let themed = rust_widgets::style::resolved_theme_style_shared("scale_slider");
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
        let groove = self.groove_rect();

        context.fill_rect(rect, surface);
        let handle = self.handle_center();
        if self.groove {
            context.fill_rounded_rect(groove, GROOVE_HALF, muted);
            // Filled portion from the low end to the handle.
            let mut fill = groove;
            if self.is_vertical() {
                fill.y = handle.y;
                fill.height = (groove.y + groove.height as i32 - handle.y).max(0) as u32;
            } else {
                fill.width = (handle.x - groove.x).max(0) as u32;
            }
            if fill.width > 0 && fill.height > 0 {
                context.fill_rounded_rect(fill, GROOVE_HALF.min(fill.width / 2), accent);
            }
        }

        // Ticks are placed with the same fraction-to-position mapping as the handle.
        let span = if self.is_vertical() {
            (rect.height as i32 - TRACK_PADDING * 2).max(0) as f64
        } else {
            (rect.width as i32 - TRACK_PADDING * 2).max(0) as f64
        };
        let tick_len = MAJOR_TICK_LEN.min((rect.width.min(rect.height) as i32 / 2).max(0));
        if span > 0.0 && tick_len > 0 {
            let major_origin = Point::new(
                if self.is_vertical() {
                    rect.x + rect.width as i32 - tick_len
                } else {
                    rect.x + TRACK_PADDING
                },
                if self.is_vertical() {
                    rect.y + TRACK_PADDING
                } else {
                    rect.y + rect.height as i32 - MAJOR_TICK_LEN.min(rect.height as i32 / 4)
                },
            );
            let draw_tick = |context: &mut RenderContext, value: f64, len: i32| {
                let fraction = self.value_to_fraction(value).clamp(0.0, 1.0);
                if self.is_vertical() {
                    let y = rect.y + TRACK_PADDING + (span * (1.0 - fraction)).round() as i32;
                    context.draw_line(
                        Point::new(major_origin.x, y),
                        Point::new(major_origin.x + len, y),
                        ink,
                    );
                } else {
                    let x = rect.x + TRACK_PADDING + (span * fraction).round() as i32;
                    context.draw_line(
                        Point::new(x, major_origin.y),
                        Point::new(x, major_origin.y + len),
                        ink,
                    );
                }
            };
            for value in self.ticks.major_ticks(self.range) {
                draw_tick(context, value, tick_len);
            }
            for value in self.ticks.minor_ticks(self.range) {
                draw_tick(context, value, MINOR_TICK_LEN.min(tick_len));
            }
        }

        context.fill_circle(handle, HANDLE_RADIUS, accent);
        context.draw_circle(handle, HANDLE_RADIUS, ink);
        super::slider_protocol::paint_hover_halo(context, &self.base, rect, accent, 4);
        self.base.draw_focus_ring(context, rect, 4u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_slider_clamps_to_range() {
        let mut slider = ScaleSlider::new(Rect::new(0, 0, 200, 40));
        slider.set_range(0.0, 100.0);
        slider.set_value(150.0);
        assert_eq!(slider.value(), 100.0);
        slider.set_value(-10.0);
        assert_eq!(slider.value(), 0.0);
        slider.set_value(42.0);
        assert_eq!(slider.value(), 42.0);
    }

    #[test]
    fn pointer_press_drag_and_quantisation_update_the_value() {
        let mut slider = ScaleSlider::new(Rect::new(0, 0, 200, 40));
        slider.set_step(10.0);
        slider.handle_event(&Event::mouse_press(105, 20, 1));
        assert!(slider.is_dragging());
        assert!((slider.value() - 50.0).abs() <= 10.0);
        slider.handle_event(&Event::mouse_move(190, 20));
        assert_eq!(slider.value(), 100.0);
        slider.handle_event(&Event::mouse_release(190, 20, 1, 0));
        assert!(!slider.is_dragging());
    }

    #[test]
    fn vertical_layout_maps_bottom_to_minimum_and_inversion_flips_the_visual() {
        let mut slider = ScaleSlider::new(Rect::new(0, 0, 40, 200));
        slider.set_orientation(Orientation::Vertical);
        slider.set_range(0.0, 100.0);
        assert!(slider.value_at_point(Point::new(20, 190)) <= 5.0);
        assert!(slider.value_at_point(Point::new(20, 10)) >= 95.0);

        let mut normal = ScaleSlider::new(Rect::new(0, 0, 200, 40));
        normal.set_range(0.0, 100.0);
        normal.set_value(25.0);
        normal.set_inverted(true);
        assert_eq!(normal.visual_fraction(), 0.75);
        normal.set_inverted(false);
        assert_eq!(normal.visual_fraction(), 0.25);
    }

    #[test]
    fn keyboard_and_wheel_step_the_value_when_focused() {
        use rust_widgets::event::FocusReason;

        let mut slider = ScaleSlider::new(Rect::new(0, 0, 200, 40));
        slider.set_range(0.0, 100.0);
        slider.set_step(5.0);
        slider.set_value(50.0);
        slider.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(slider.value(), 50.0, "unfocused input is ignored");
        slider.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        slider.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(slider.value(), 55.0);
        slider.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert_eq!(slider.value(), 50.0);
        slider.handle_event(&Event::KeyPress { key: key_codes::HOME, modifiers: 0 });
        assert_eq!(slider.value(), 0.0);
        slider.handle_event(&Event::KeyPress { key: key_codes::END, modifiers: 0 });
        assert_eq!(slider.value(), 100.0);
        slider.set_value(50.0);
        slider.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(slider.value(), 45.0);
    }

    #[test]
    fn capability_properties_round_trip_and_reject_bad_writes() {
        let mut slider = ScaleSlider::new(Rect::new(0, 0, 200, 40));
        slider.set("value", CapabilityValue::Float(25.0)).unwrap();
        slider.set("step", CapabilityValue::Float(5.0)).unwrap();
        slider.set("inverted", CapabilityValue::Bool(true)).unwrap();
        slider.set("tick_spacing", CapabilityValue::Float(20.0)).unwrap();
        slider.set("minor_per_major", CapabilityValue::UInt(2)).unwrap();
        slider.set("orientation", CapabilityValue::String("vertical".into())).unwrap();
        assert_eq!(slider.get("value"), Ok(CapabilityValue::Float(25.0)));
        assert_eq!(slider.get("step"), Ok(CapabilityValue::Float(5.0)));
        assert_eq!(slider.get("inverted"), Ok(CapabilityValue::Bool(true)));
        assert_eq!(slider.get("tick_spacing"), Ok(CapabilityValue::Float(20.0)));
        assert_eq!(slider.get("minor_per_major"), Ok(CapabilityValue::UInt(2)));
        assert_eq!(slider.get("orientation"), Ok(CapabilityValue::String("vertical".into())));
        assert!(slider.set("step", CapabilityValue::Float(-1.0)).is_err());
        assert!(slider.set("tick_spacing", CapabilityValue::Float(0.0)).is_err());
        for name in slider.property_names() {
            assert!(slider.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    #[test]
    fn draw_paints_groove_ticks_and_handle_without_panicking() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        for (w, h, vertical) in
            [(0u32, 0u32, false), (4, 4, false), (200, 40, false), (40, 200, true)]
        {
            let mut slider = ScaleSlider::new(Rect::new(0, 0, w, h));
            slider.set_vertical(vertical);
            slider.set_tick_spacing(20.0);
            let svg = rust_widgets::widget::svg::render_to_svg(&mut slider);
            assert!(svg.starts_with("<svg"));
        }
    }

    #[test]
    fn groove_toggle_hides_the_track_but_keeps_the_handle_and_mapping() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut slider = ScaleSlider::new(Rect::new(0, 0, 200, 40));
        slider.set_range(0.0, 100.0);
        slider.set_value(40.0);
        assert!(slider.groove(), "the groove is drawn by default");
        let groove_rect = slider.groove_rect();
        let handle = slider.handle_center();
        let with_groove = rust_widgets::widget::svg::render_to_svg(&mut slider);

        slider.set_groove(false);
        assert!(!slider.groove());
        assert_eq!(slider.groove_rect(), groove_rect, "the travel geometry is unchanged");
        assert_eq!(slider.handle_center(), handle, "the handle position is unchanged");
        let without_groove = rust_widgets::widget::svg::render_to_svg(&mut slider);
        assert_ne!(with_groove, without_groove);
        assert!(
            without_groove.len() < with_groove.len(),
            "hiding the groove removes its painted commands"
        );
        assert!(without_groove.contains("<circle"), "the handle is still painted");

        // Pointer input still maps through the same geometry.
        slider.set_value(0.0);
        slider.handle_event(&Event::mouse_press(199, 20, 1));
        assert_eq!(slider.value(), 100.0);

        slider.set_groove(true);
        assert!(slider.groove());
        let restored = rust_widgets::widget::svg::render_to_svg(&mut slider);
        assert!(restored.len() > without_groove.len());
    }
}
