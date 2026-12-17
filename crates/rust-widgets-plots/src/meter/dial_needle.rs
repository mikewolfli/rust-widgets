// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Dial needle — reusable needle component with simple, rotating and metallic styles.
//!
//! The component owns a `0.0 ..= 1.0` reading fraction and draws a needle in one of three
//! styles. It is useful both standalone and as a visual building block for dial-like controls.

use rust_widgets::core::{Color, Point, Rect, Size};
use rust_widgets::event::key_codes;
use rust_widgets::event::{Event, EventHandler, WheelScroll};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::coercion::{
    confirm_stored_float, expect_f64, expect_string, normalize_key,
};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// Start of the needle's sweep (lower-left, radians).
const SWEEP_START: f64 = std::f64::consts::PI * 0.75;
/// Sweep occupied by the needle scale (270 degrees).
const SWEEP: f64 = std::f64::consts::PI * 1.5;
/// Default needle length as a fraction of the control's radius.
const DEFAULT_LENGTH: f64 = 0.72;
/// Default needle stroke width in pixels.
const DEFAULT_WIDTH: u32 = 2;
/// Default hub radius in pixels.
const DEFAULT_HUB: u32 = 4;

/// The visual style of a [`DialNeedle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NeedleStyle {
    /// A single straight needle from the hub to the tip.
    #[default]
    Simple,
    /// A needle with a short counterweight tail opposite the tip.
    Rotating,
    /// A two-tone needle with a metallic highlight and shadow stroke.
    Metallic,
}

impl NeedleStyle {
    /// The token published by the `style` property.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Rotating => "rotating",
            Self::Metallic => "metallic",
        }
    }

    /// Parses a published token.
    pub fn from_token(token: &str) -> Option<Self> {
        match normalize_key(token).as_str() {
            "simple" => Some(Self::Simple),
            "rotating" => Some(Self::Rotating),
            "metallic" => Some(Self::Metallic),
            _ => None,
        }
    }
}

/// A needle component with selectable style and a bounded reading fraction.
pub struct DialNeedle {
    base: BaseWidget,
    style: NeedleStyle,
    fraction: f64,
    step: f64,
    length_ratio: f64,
    width: u32,
    hub_radius: u32,
    dragging: bool,
    /// Emitted with the new fraction whenever it changes.
    pub fraction_changed: Signal1<f64>,
}

impl DialNeedle {
    /// Creates a simple needle at fraction `0.0`.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Dial, geometry, "DialNeedle"),
            style: NeedleStyle::Simple,
            fraction: 0.0,
            step: 0.05,
            length_ratio: DEFAULT_LENGTH,
            width: DEFAULT_WIDTH,
            hub_radius: DEFAULT_HUB,
            dragging: false,
            fraction_changed: Signal1::new(),
        }
    }

    /// Creates a needle with a specific style.
    pub fn with_style(geometry: Rect, style: NeedleStyle) -> Self {
        let mut needle = Self::new(geometry);
        needle.style = style;
        needle
    }

    /// The needle's visual style.
    pub fn needle_style(&self) -> NeedleStyle {
        self.style
    }

    /// The current fraction in `0.0 ..= 1.0`.
    pub fn fraction(&self) -> f64 {
        self.fraction
    }

    /// The needle angle in radians on its 270-degree sweep.
    pub fn angle(&self) -> f64 {
        SWEEP_START + self.fraction * SWEEP
    }

    /// The interval used by keyboard and wheel input.
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Needle length as a fraction of the radius.
    pub fn length_ratio(&self) -> f64 {
        self.length_ratio
    }

    /// Needle stroke width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Hub radius in pixels.
    pub fn hub_radius(&self) -> u32 {
        self.hub_radius
    }

    /// Whether a drag is active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Sets the style.
    pub fn set_needle_style(&mut self, style: NeedleStyle) {
        if self.style == style {
            return;
        }
        self.style = style;
        self.base.request_redraw();
    }

    /// Sets the reading fraction, clamped to `0.0 ..= 1.0`.
    pub fn set_fraction(&mut self, fraction: f64) {
        let clamped = if fraction.is_nan() { 0.0 } else { fraction.clamp(0.0, 1.0) };
        if self.fraction == clamped {
            return;
        }
        self.fraction = clamped;
        self.fraction_changed.emit(clamped);
        super::slider_protocol::notify_value_changed(&self.base);
        self.base.request_redraw();
    }

    /// Sets the keyboard/wheel step, clamped to a positive finite value.
    pub fn set_step(&mut self, step: f64) {
        if !step.is_finite() || step <= 0.0 {
            return;
        }
        self.step = step;
    }

    /// Sets the needle length as a fraction of the radius in `0.0 ..= 1.0`.
    pub fn set_length_ratio(&mut self, ratio: f64) {
        if !ratio.is_finite() || ratio <= 0.0 {
            return;
        }
        let ratio = ratio.min(1.0);
        if self.length_ratio == ratio {
            return;
        }
        self.length_ratio = ratio;
        self.base.request_redraw();
    }

    /// Sets the needle stroke width in pixels, raised to at least one.
    pub fn set_width(&mut self, width: u32) {
        let width = width.max(1);
        if self.width == width {
            return;
        }
        self.width = width;
        self.base.request_redraw();
    }

    /// Sets the hub radius in pixels.
    pub fn set_hub_radius(&mut self, radius: u32) {
        if self.hub_radius == radius {
            return;
        }
        self.hub_radius = radius;
        self.base.request_redraw();
    }

    /// The needle's centre.
    pub fn center(&self) -> Point {
        let rect = self.geometry();
        Point::new(
            rect.x.saturating_add(rect.width as i32 / 2),
            rect.y.saturating_add(rect.height as i32 / 2),
        )
    }

    /// The control's usable radius.
    pub fn radius(&self) -> u32 {
        let rect = self.geometry();
        (rect.width.min(rect.height) / 2).saturating_sub(4)
    }

    /// The needle tip for the current fraction.
    pub fn needle_tip(&self) -> Point {
        let center = self.center();
        let length = (self.radius() as f64 * self.length_ratio).max(1.0);
        let angle = self.angle();
        Point::new(
            center.x + (angle.cos() * length).round() as i32,
            center.y + (angle.sin() * length).round() as i32,
        )
    }

    /// The counterweight tail used by the rotating style.
    pub fn tail(&self) -> Point {
        let center = self.center();
        let length = (self.radius() as f64 * self.length_ratio * 0.28).max(1.0);
        let angle = self.angle() + std::f64::consts::PI;
        Point::new(
            center.x + (angle.cos() * length).round() as i32,
            center.y + (angle.sin() * length).round() as i32,
        )
    }

    /// Maps a pointer position to a fraction on the needle sweep.
    pub fn fraction_at_point(&self, pos: Point) -> f64 {
        let center = self.center();
        let dx = pos.x as f64 - center.x as f64;
        let dy = pos.y as f64 - center.y as f64;
        if dx == 0.0 && dy == 0.0 {
            return self.fraction;
        }
        let angle = dy.atan2(dx);
        let progress = (angle - SWEEP_START).rem_euclid(2.0 * std::f64::consts::PI);
        if progress <= SWEEP {
            (progress / SWEEP).clamp(0.0, 1.0)
        } else {
            let to_end = progress - SWEEP;
            let to_start = 2.0 * std::f64::consts::PI - progress;
            if to_start < to_end {
                0.0
            } else {
                1.0
            }
        }
    }
}

impl Widget for DialNeedle {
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
        Size::new(64, 64)
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "fraction_changed" => {
                Some(EventSignalRef::mapped("fraction_changed", &self.fraction_changed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for DialNeedle {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "style" => Ok(CapabilityValue::String(self.style.as_str().into())),
            "fraction" => Ok(CapabilityValue::Float(self.fraction())),
            "step" => Ok(CapabilityValue::Float(self.step())),
            "length" => Ok(CapabilityValue::Float(self.length_ratio())),
            "width" => Ok(CapabilityValue::UInt(u64::from(self.width()))),
            "hub_radius" => Ok(CapabilityValue::UInt(u64::from(self.hub_radius()))),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "style" => {
                let token = expect_string(value)?;
                let style =
                    NeedleStyle::from_token(&token).ok_or(CapabilityAccessError::TypeMismatch)?;
                self.set_needle_style(style);
                Ok(())
            }
            "fraction" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_fraction(requested);
                confirm_stored_float(self.get("fraction")?, requested.clamp(0.0, 1.0))
            }
            "step" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested <= 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_step(requested);
                confirm_stored_float(self.get("step")?, requested)
            }
            "length" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested <= 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_length_ratio(requested);
                confirm_stored_float(self.get("length")?, requested.min(1.0))
            }
            "width" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested < 1.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_width(requested.round() as u32);
                Ok(())
            }
            "hub_radius" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested < 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_hub_radius(requested.round() as u32);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "style",
            "fraction",
            "step",
            "length",
            "width",
            "hub_radius",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for DialNeedle {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            self.dragging = false;
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                let center = self.center();
                let dx = pos.x as f64 - center.x as f64;
                let dy = pos.y as f64 - center.y as f64;
                let radius = self.radius() as f64;
                if dx * dx + dy * dy <= radius * radius {
                    self.dragging = true;
                    let fraction = self.fraction_at_point(*pos);
                    self.set_fraction(fraction);
                }
            }
            Event::MouseMove { pos } => {
                if self.dragging {
                    let fraction = self.fraction_at_point(*pos);
                    self.set_fraction(fraction);
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                self.dragging = false;
            }
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y != 0 {
                    let next = self.fraction - scroll.lines_y as f64 * self.step;
                    self.set_fraction(next);
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => match *key {
                key_codes::LEFT | key_codes::DOWN => self.set_fraction(self.fraction - self.step),
                key_codes::RIGHT | key_codes::UP => self.set_fraction(self.fraction + self.step),
                key_codes::HOME => self.set_fraction(0.0),
                key_codes::END => self.set_fraction(1.0),
                _ => {}
            },
            _ => {}
        }
    }
}

impl Draw for DialNeedle {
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
        let themed = rust_widgets::style::resolved_theme_style_shared("dial_needle");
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
        let tip = self.needle_tip();
        match self.style {
            NeedleStyle::Simple => {
                context.draw_line_stroke(center, tip, accent, self.width);
            }
            NeedleStyle::Rotating => {
                let tail = self.tail();
                context.draw_line_stroke(tail, tip, accent, self.width);
            }
            NeedleStyle::Metallic => {
                // Metallic needles carry a dark base stroke and a lighter highlight offset by
                // one pixel so they read as a bevel in both light and dark appearances.
                let shadow = ink.blend(&muted, 0.45);
                let highlight = accent.blend(&Color::WHITE, 0.45);
                context.draw_line_stroke(center, tip, shadow, self.width + 1);
                context.draw_line_stroke(
                    Point::new(center.x - 1, center.y),
                    Point::new(tip.x - 1, tip.y),
                    highlight,
                    self.width.max(1),
                );
            }
        }
        if self.hub_radius > 0 {
            context.fill_circle(center, self.hub_radius, ink);
        }
        super::slider_protocol::paint_hover_halo(context, &self.base, rect, accent, 4);
        self.base.draw_focus_ring(context, rect, 4u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_parse_and_publish_their_tokens() {
        assert_eq!(NeedleStyle::from_token("simple"), Some(NeedleStyle::Simple));
        assert_eq!(NeedleStyle::from_token("rotating"), Some(NeedleStyle::Rotating));
        assert_eq!(NeedleStyle::from_token("metallic"), Some(NeedleStyle::Metallic));
        assert_eq!(NeedleStyle::from_token("unknown"), None);
        assert_eq!(NeedleStyle::Metallic.as_str(), "metallic");
    }

    #[test]
    fn fraction_is_clamped_and_geometry_follows_it() {
        let mut needle = DialNeedle::new(Rect::new(0, 0, 100, 100));
        needle.set_fraction(0.5);
        assert_eq!(needle.fraction(), 0.5);
        needle.set_fraction(2.0);
        assert_eq!(needle.fraction(), 1.0);
        needle.set_fraction(-1.0);
        assert_eq!(needle.fraction(), 0.0);
        needle.set_fraction(f64::NAN);
        assert_eq!(needle.fraction(), 0.0);

        needle.set_fraction(0.5);
        let center = needle.center();
        let top = Point::new(center.x, 10);
        assert!((needle.fraction_at_point(top) - 0.5).abs() < 0.05);

        needle.set_fraction(1.0);
        let tip = needle.needle_tip();
        assert!(tip.x > center.x, "the end of the sweep points lower-right");
    }

    #[test]
    fn pointer_keyboard_and_wheel_interactions_update_the_component() {
        use rust_widgets::event::FocusReason;

        let mut needle = DialNeedle::new(Rect::new(0, 0, 80, 80));
        needle.set_fraction(0.5);
        needle.handle_event(&Event::mouse_press(40, 10, 1));
        assert!(needle.is_dragging());
        needle.handle_event(&Event::mouse_move(14, 66));
        assert!(needle.fraction() < 0.5);
        needle.handle_event(&Event::mouse_release(14, 66, 1, 0));
        assert!(!needle.is_dragging());

        needle.set_fraction(0.5);
        needle.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        needle.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert!((needle.fraction() - 0.55).abs() < 1e-9);
        needle.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert!((needle.fraction() - 0.5).abs() < 1e-9);
        needle.handle_event(&Event::KeyPress { key: key_codes::END, modifiers: 0 });
        assert_eq!(needle.fraction(), 1.0);
    }

    #[test]
    fn capability_properties_round_trip() {
        let mut needle = DialNeedle::new(Rect::new(0, 0, 80, 80));
        needle.set("style", CapabilityValue::String("metallic".into())).unwrap();
        needle.set("fraction", CapabilityValue::Float(0.25)).unwrap();
        needle.set("length", CapabilityValue::Float(0.8)).unwrap();
        needle.set("width", CapabilityValue::Float(3.0)).unwrap();
        needle.set("hub_radius", CapabilityValue::Float(5.0)).unwrap();
        assert_eq!(needle.get("style"), Ok(CapabilityValue::String("metallic".into())));
        assert_eq!(needle.get("fraction"), Ok(CapabilityValue::Float(0.25)));
        assert_eq!(needle.get("length"), Ok(CapabilityValue::Float(0.8)));
        assert_eq!(needle.get("width"), Ok(CapabilityValue::UInt(3)));
        assert_eq!(needle.get("hub_radius"), Ok(CapabilityValue::UInt(5)));
        assert!(needle.set("style", CapabilityValue::String("bogus".into())).is_err());
        for name in needle.property_names() {
            assert!(needle.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    #[test]
    fn every_style_draws_at_small_and_normal_sizes() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        for style in [NeedleStyle::Simple, NeedleStyle::Rotating, NeedleStyle::Metallic] {
            for side in [0u32, 8, 96] {
                let mut needle = DialNeedle::with_style(Rect::new(0, 0, side, side), style);
                needle.set_fraction(0.75);
                let svg = rust_widgets::widget::svg::render_to_svg(&mut needle);
                assert!(svg.starts_with("<svg"));
            }
        }
    }

    #[test]
    fn fraction_changes_report_the_value_to_accessibility() {
        use rust_widgets::core::ObjectId;
        use rust_widgets::platform::accessibility::AccessibilityBridge;
        use rust_widgets::widget::capability::coercion::widget_as_mut;
        use rust_widgets::widget::{a11y_submit, runtime};
        use std::sync::{Arc, Mutex};

        struct Recording {
            values: Arc<Mutex<Vec<ObjectId>>>,
        }

        impl AccessibilityBridge for Recording {
            fn set_accessibility_name(&self, _id: ObjectId, _name: &str) {}
            fn accessibility_name(&self, _id: ObjectId) -> Option<String> {
                None
            }
            fn notify_name_changed(&self, _id: ObjectId) {}
            fn notify_value_changed(&self, id: ObjectId) {
                self.values.lock().expect("values lock").push(id);
            }
            fn notify_state_changed(&self, _id: ObjectId) {}
            fn notify_focus_changed(&self, _id: ObjectId) {}
        }

        let values = Arc::new(Mutex::new(Vec::new()));
        let bridge: &'static Recording =
            Box::leak(Box::new(Recording { values: Arc::clone(&values) }));
        a11y_submit::install_bridge(bridge);
        let id = runtime::register(Box::new(DialNeedle::new(Rect::new(0, 0, 80, 80))))
            .expect("test thread has a widget registry");
        runtime::with_widget_mut(id, |widget| {
            let needle = widget_as_mut::<DialNeedle>(widget).expect("registered needle");
            needle.set_fraction(0.5);
            needle.set_fraction(0.5);
        })
        .expect("widget is mounted");
        assert_eq!(values.lock().expect("values lock").as_slice(), &[id]);
        assert!(runtime::unregister(id));
        assert!(a11y_submit::uninstall_bridge());
    }
}
