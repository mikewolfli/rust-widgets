// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Compass rose — decorative compass rose component with circular and fan geometries.
//!
//! A full circular rose spans 360 degrees; a fan rose spans 180 degrees. Both are pure
//! geometry derived from the heading and ray count, so the same vertex list drives drawing and
//! tests. The component can also be dragged or stepped to change its heading.

use rust_widgets::core::{Color, HorizontalAlignment, Point, Rect, Size};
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

/// The default number of principal rays on the rose.
const DEFAULT_RAYS: u32 = 8;
/// Ratio of the valley radius to the tip radius.
const INNER_RATIO: f64 = 0.42;
/// Ratio of the rose radius to the control's usable radius.
const DEFAULT_SIZE_RATIO: f64 = 0.85;

/// The geometry a [`CompassRose`] draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoseStyle {
    /// A full 360-degree rose inside a circle.
    #[default]
    Circle,
    /// A 180-degree half rose arranged as a fan.
    Fan,
}

impl RoseStyle {
    /// The token published by the `style` property.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Fan => "fan",
        }
    }

    /// Parses a published token.
    pub fn from_token(token: &str) -> Option<Self> {
        match normalize_key(token).as_str() {
            "circle" => Some(Self::Circle),
            "fan" => Some(Self::Fan),
            _ => None,
        }
    }
}

/// A decorative compass rose with a bounded ray count and rotatable heading.
pub struct CompassRose {
    base: BaseWidget,
    heading: f64,
    style: RoseStyle,
    rays: u32,
    size_ratio: f64,
    step: f64,
    dragging: bool,
    /// Emitted with the new heading in degrees whenever it changes.
    pub heading_changed: Signal1<f64>,
}

impl CompassRose {
    /// Creates a circular eight-ray rose pointing north (`0` degrees).
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Compass, geometry, "CompassRose"),
            heading: 0.0,
            style: RoseStyle::Circle,
            rays: DEFAULT_RAYS,
            size_ratio: DEFAULT_SIZE_RATIO,
            step: 5.0,
            dragging: false,
            heading_changed: Signal1::new(),
        }
    }

    /// The current heading in degrees, normalised to `0.0 .. 360.0`.
    pub fn heading(&self) -> f64 {
        self.heading
    }

    /// The rose geometry style.
    pub fn rose_style(&self) -> RoseStyle {
        self.style
    }

    /// The number of principal rays.
    pub fn rays(&self) -> u32 {
        self.rays
    }

    /// The rose radius as a fraction of the usable radius.
    pub fn size_ratio(&self) -> f64 {
        self.size_ratio
    }

    /// The keyboard/wheel heading step in degrees.
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Whether a drag is active.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Sets the heading in degrees, normalising it into `0.0 .. 360.0`.
    pub fn set_heading(&mut self, degrees: f64) {
        let normalized = if degrees.is_finite() { degrees.rem_euclid(360.0) } else { 0.0 };
        if self.heading == normalized {
            return;
        }
        self.heading = normalized;
        self.heading_changed.emit(normalized);
        super::slider_protocol::notify_value_changed(&self.base);
        self.base.request_redraw();
    }

    /// Sets the rose geometry style.
    pub fn set_rose_style(&mut self, style: RoseStyle) {
        if self.style == style {
            return;
        }
        self.style = style;
        self.base.request_redraw();
    }

    /// Sets the number of principal rays, raised to at least one.
    pub fn set_rays(&mut self, rays: u32) {
        let rays = rays.max(1);
        if self.rays == rays {
            return;
        }
        self.rays = rays;
        self.base.request_redraw();
    }

    /// Sets the rose radius ratio, clamped to `0.0 ..= 1.0`.
    pub fn set_size_ratio(&mut self, ratio: f64) {
        if !ratio.is_finite() {
            return;
        }
        let ratio = ratio.clamp(0.0, 1.0);
        if self.size_ratio == ratio {
            return;
        }
        self.size_ratio = ratio;
        self.base.request_redraw();
    }

    /// Sets the keyboard/wheel heading step in degrees.
    pub fn set_step(&mut self, step: f64) {
        if !step.is_finite() || step <= 0.0 || self.step == step {
            return;
        }
        self.step = step;
    }

    /// The control centre.
    pub fn center(&self) -> Point {
        let rect = self.geometry();
        Point::new(
            rect.x.saturating_add(rect.width as i32 / 2),
            rect.y.saturating_add(rect.height as i32 / 2),
        )
    }

    /// The usable radius before applying [`Self::size_ratio`].
    pub fn radius(&self) -> u32 {
        let rect = self.geometry();
        (rect.width.min(rect.height) / 2).saturating_sub(4)
    }

    /// The rose tip radius after applying the size ratio.
    pub fn rose_radius(&self) -> f64 {
        self.radius() as f64 * self.size_ratio
    }

    /// The rose's polygon vertices in control coordinates.
    ///
    /// A [`RoseStyle::Circle`] polygon is a closed star over the full turn. A
    /// [`RoseStyle::Fan`] polygon alternates between the tips and valleys across a half turn,
    /// with its baseline along the heading's perpendicular.
    pub fn rose_points(&self) -> Vec<Point> {
        let center = self.center();
        let outer = self.rose_radius();
        if outer <= 0.0 {
            return Vec::new();
        }
        let inner = (outer * INNER_RATIO).max(0.0);
        let rays = self.rays.max(1) as usize;
        let heading_rad = self.heading.to_radians();
        // Screen angle: 0 degrees heading points up (-pi/2 in screen space).
        let north = -std::f64::consts::FRAC_PI_2 + heading_rad;
        let mut points = Vec::with_capacity(rays * 2 + 1);
        match self.style {
            RoseStyle::Circle => {
                let count = rays * 2;
                for index in 0..count {
                    let angle = north + index as f64 * std::f64::consts::TAU / count as f64;
                    let radius = if index % 2 == 0 { outer } else { inner };
                    points.push(Point::new(
                        center.x + (angle.cos() * radius).round() as i32,
                        center.y + (angle.sin() * radius).round() as i32,
                    ));
                }
            }
            RoseStyle::Fan => {
                let count = rays * 2;
                for index in 0..=count {
                    let t = index as f64 / count as f64;
                    // Half turn centred on the heading.
                    let angle = north - std::f64::consts::FRAC_PI_2 + t * std::f64::consts::PI;
                    let radius = if index % 2 == 0 { outer } else { inner };
                    let radius = if index == 0 || index == count { outer } else { radius };
                    points.push(Point::new(
                        center.x + (angle.cos() * radius).round() as i32,
                        center.y + (angle.sin() * radius).round() as i32,
                    ));
                }
            }
        }
        points
    }

    /// The heading a pointer position names, in degrees.
    pub fn heading_at_point(&self, pos: Point) -> f64 {
        let center = self.center();
        let dx = pos.x as f64 - center.x as f64;
        let dy = pos.y as f64 - center.y as f64;
        if dx == 0.0 && dy == 0.0 {
            return self.heading;
        }
        (dy.atan2(dx).to_degrees() + 90.0).rem_euclid(360.0)
    }
}

impl Widget for CompassRose {
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    rust_widgets::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(96, 96)
    }

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "heading_changed" => {
                Some(EventSignalRef::mapped("heading_changed", &self.heading_changed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for CompassRose {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "heading" => Ok(CapabilityValue::Float(self.heading())),
            "style" => Ok(CapabilityValue::String(self.style.as_str().into())),
            "rays" => Ok(CapabilityValue::UInt(u64::from(self.rays()))),
            "size_ratio" => Ok(CapabilityValue::Float(self.size_ratio())),
            "step" => Ok(CapabilityValue::Float(self.step())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "heading" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_heading(requested);
                confirm_stored_float(self.get("heading")?, requested.rem_euclid(360.0))
            }
            "style" => {
                let token = expect_string(value)?;
                let style =
                    RoseStyle::from_token(&token).ok_or(CapabilityAccessError::TypeMismatch)?;
                self.set_rose_style(style);
                Ok(())
            }
            "rays" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested < 1.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_rays(requested.round() as u32);
                Ok(())
            }
            "size_ratio" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_size_ratio(requested);
                confirm_stored_float(self.get("size_ratio")?, requested.clamp(0.0, 1.0))
            }
            "step" => {
                let requested = expect_f64(value)?;
                if !requested.is_finite() || requested <= 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_step(requested);
                confirm_stored_float(self.get("step")?, requested)
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["heading", "style", "rays", "size_ratio", "step", BASE_PROPERTY_NAMES]
    }
}

impl EventHandler for CompassRose {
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
                    let heading = self.heading_at_point(*pos);
                    self.set_heading(heading);
                }
            }
            Event::MouseMove { pos } => {
                if self.dragging {
                    let heading = self.heading_at_point(*pos);
                    self.set_heading(heading);
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                self.dragging = false;
            }
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y != 0 {
                    self.set_heading(self.heading - scroll.lines_y as f64 * self.step);
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => match *key {
                key_codes::LEFT | key_codes::DOWN => self.set_heading(self.heading - self.step),
                key_codes::RIGHT | key_codes::UP => self.set_heading(self.heading + self.step),
                key_codes::HOME => self.set_heading(0.0),
                key_codes::END => self.set_heading(180.0),
                _ => {}
            },
            _ => {}
        }
    }
}

impl Draw for CompassRose {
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
        let themed = rust_widgets::style::resolved_theme_style_shared("compass_rose");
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

        // ── Compass card and bezel ────────────────────────────
        //
        // The old draw was a single star polygon with two circles, which read as a crude
        // multi-pointed shape rather than an instrument. The card below is built from the same
        // public geometry (`rose_points`/`rose_radius`) plus the decorative layers a compass rose
        // actually has: a recessed face, a bezel ring, degree ticks on the card, two-tone kite
        // points (long cardinals, shorter intercardinals), a hub and cardinal letters that rotate
        // with the heading.
        let usable = self.radius() as f64;
        let bezel = usable.round().max(1.0) as u32;
        let rim = ink.blend(&surface, 0.35);
        let face = surface.blend(&muted, 0.06);
        let bezel_fill = rim.blend(&Color::WHITE, 0.62);
        // Classic instrument bezel: a light outer ring around a slightly recessed face.
        context.fill_circle(center, bezel, bezel_fill);
        let face_radius = (usable * 0.94).round().max(1.0) as u32;
        if usable >= 8.0 {
            context.fill_circle(center, face_radius, face);
            context.draw_circle(center, face_radius, rim.with_alpha(180));
        } else {
            context.fill_circle(center, bezel, face);
        }
        context.draw_circle(center, bezel, rim);

        let north = -std::f64::consts::FRAC_PI_2 + self.heading.to_radians();
        let polar = |angle: f64, radius: f64| {
            Point::new(
                center.x + (angle.cos() * radius).round() as i32,
                center.y + (angle.sin() * radius).round() as i32,
            )
        };
        let outer = self.rose_radius();
        let hub = (usable * 0.065).round().clamp(3.0, 9.0) as u32;
        let star_dark = ink.blend(&face, 0.52);
        let star_light = ink.blend(&face, 0.78);
        let dim_dark = ink.blend(&face, 0.70);
        let dim_light = ink.blend(&face, 0.88);
        let outline = ink.blend(&face, 0.28);
        let label_r = usable * 0.77;
        if outer > 0.5 {
            // Degree ticks around the card, kept short and close to the bezel so they read as a
            // scale rather than spokes.
            let tick_count = 36usize;
            for index in 0..tick_count {
                let angle = north + index as f64 * std::f64::consts::TAU / tick_count as f64;
                let cardinal = index % 9 == 0;
                let major = index % 3 == 0;
                let outer_r = usable * 0.91;
                let inner_r = if cardinal {
                    usable * 0.82
                } else if major {
                    usable * 0.86
                } else {
                    usable * 0.88
                };
                let color = if cardinal {
                    outline
                } else if major {
                    rim.with_alpha(150)
                } else {
                    muted.with_alpha(120)
                };
                context.draw_line(polar(angle, inner_r), polar(angle, outer_r), color);
            }
            match self.style {
                RoseStyle::Circle => {
                    let rays = self.rays.max(1) as usize;
                    let step = std::f64::consts::TAU / rays as f64;
                    // Thin minor points between the principal rays give a classic 16-point card.
                    if rays >= 8 {
                        let minor_tip = outer * 0.46;
                        let side = step * 0.18;
                        for index in 0..rays {
                            let angle = north + (index as f64 + 0.5) * step;
                            let tip = polar(angle, minor_tip);
                            let left = polar(angle - side, minor_tip * 0.42);
                            let right = polar(angle + side, minor_tip * 0.42);
                            context.draw_path(&[center, left, tip], true, dim_light, true, 1);
                            context.draw_path(&[center, tip, right], true, dim_dark, true, 1);
                            context.draw_path(&[center, left, tip, right], true, outline, false, 1);
                        }
                    }
                    // Principal points as two-tone kites: long cardinals over shorter
                    // intercardinals, with neutral tone-on-tone halves like a printed compass card.
                    let shoulder = (outer * INNER_RATIO).max(2.0);
                    for pass in 0..2 {
                        for index in 0..rays {
                            let long = index % 2 == 0 || rays == 1;
                            if (pass == 0) == long {
                                continue;
                            }
                            let angle = north + index as f64 * step;
                            let tip_r = if long { outer } else { outer * 0.62 };
                            let tip = polar(angle, tip_r);
                            let left = polar(angle - step * 0.5, shoulder);
                            let right = polar(angle + step * 0.5, shoulder);
                            let (left_fill, right_fill) = if long {
                                (star_dark, star_light)
                            } else {
                                (dim_dark, dim_light)
                            };
                            context.draw_path(&[center, left, tip], true, left_fill, true, 1);
                            context.draw_path(&[center, tip, right], true, right_fill, true, 1);
                            context.draw_path(&[center, left, tip, right], true, outline, false, 1);
                        }
                    }
                    // Hub with a light centre pin.
                    context.fill_circle(center, hub + 1, bezel_fill);
                    context.draw_circle(center, hub + 1, rim);
                    context.fill_circle(center, hub.max(2), ink.blend(&face, 0.35));
                    context.fill_circle(center, (hub / 2).max(1), bezel_fill);
                    if outer >= 28.0 {
                        let font = rust_widgets::widget::metrics::role_font(self.style(), 11.0);
                        for (label, degrees) in
                            [("N", 0.0f64), ("E", 90.0), ("S", 180.0), ("W", 270.0)]
                        {
                            let pos = polar(north + degrees.to_radians(), label_r);
                            context.draw_text_line_ellipsis(
                                Rect::new(pos.x - 10, pos.y - 7, 20, 14),
                                label,
                                &font,
                                ink,
                                HorizontalAlignment::Center,
                            );
                        }
                    }
                }
                RoseStyle::Fan => {
                    let left_angle = north - std::f64::consts::FRAC_PI_2;
                    let right_angle = north + std::f64::consts::FRAC_PI_2;
                    let bezel_r = usable * 0.84;
                    context.draw_line(
                        polar(left_angle, bezel_r),
                        polar(right_angle, bezel_r),
                        rim.with_alpha(130),
                    );
                    let mut arc = Vec::with_capacity(25);
                    for step in 0..=24 {
                        let t = step as f64 / 24.0;
                        let angle = left_angle + t * std::f64::consts::PI;
                        arc.push(polar(angle, bezel_r));
                    }
                    context.draw_path(&arc, false, rim.with_alpha(130), false, 1);
                    let points = self.rose_points();
                    if points.len() >= 3 {
                        let segments = points.len() - 1;
                        for index in 0..segments {
                            let fill = if index % 2 == 0 { star_dark } else { star_light };
                            context.draw_path(
                                &[center, points[index], points[index + 1]],
                                true,
                                fill,
                                true,
                                1,
                            );
                        }
                        context.draw_path(&points, true, outline, false, 1);
                    }
                    context.fill_circle(center, hub + 1, bezel_fill);
                    context.draw_circle(center, hub + 1, rim);
                    context.fill_circle(center, hub.max(2), ink.blend(&face, 0.35));
                    context.fill_circle(center, (hub / 2).max(1), bezel_fill);
                    if outer >= 28.0 {
                        let font = rust_widgets::widget::metrics::role_font(self.style(), 11.0);
                        // The fan keeps the full cardinal frame so it reads as a compass card at a
                        // glance, with the half-rose fan rotating inside it.
                        for (label, degrees) in
                            [("N", 0.0f64), ("E", 90.0), ("S", 180.0), ("W", 270.0)]
                        {
                            let pos = polar(north + degrees.to_radians(), label_r);
                            context.draw_text_line_ellipsis(
                                Rect::new(pos.x - 10, pos.y - 7, 20, 14),
                                label,
                                &font,
                                ink,
                                HorizontalAlignment::Center,
                            );
                        }
                    }
                }
            }
        } else {
            context.fill_circle(center, hub + 1, bezel_fill);
            context.draw_circle(center, hub + 1, rim);
        }
        super::slider_protocol::paint_hover_halo(context, &self.base, rect, accent, 4);
        self.base.draw_focus_ring(context, rect, 4u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_and_fan_rose_geometry_matches_the_requested_span() {
        let mut rose = CompassRose::new(Rect::new(0, 0, 120, 120));
        rose.set_rays(8);
        rose.set_size_ratio(1.0);
        let center = rose.center();
        let radius = rose.rose_radius();

        let circle = rose.rose_points();
        assert_eq!(circle.len(), 16);
        for point in &circle {
            let dx = point.x as f64 - center.x as f64;
            let dy = point.y as f64 - center.y as f64;
            let distance = (dx * dx + dy * dy).sqrt();
            assert!(distance <= radius + 1.0);
        }

        rose.set_rose_style(RoseStyle::Fan);
        let fan = rose.rose_points();
        assert_eq!(fan.len(), 17);
        // The fan lies in the northern half for a north-pointing heading: every vertex is at or
        // above the centre line.
        for point in &fan {
            assert!(point.y <= center.y, "fan vertex {point:?} escaped the northern half");
        }
    }

    #[test]
    fn heading_normalises_and_pointer_mapping_matches_cardinal_directions() {
        let mut rose = CompassRose::new(Rect::new(0, 0, 100, 100));
        rose.set_heading(370.0);
        assert!((rose.heading() - 10.0).abs() < 1e-9);
        rose.set_heading(-90.0);
        assert!((rose.heading() - 270.0).abs() < 1e-9);
        rose.set_heading(0.0);
        assert!((rose.heading_at_point(Point::new(50, 5)) - 0.0).abs() < 1e-6);
        assert!((rose.heading_at_point(Point::new(95, 50)) - 90.0).abs() < 1e-6);
        assert!((rose.heading_at_point(Point::new(50, 95)) - 180.0).abs() < 1e-6);
        assert!((rose.heading_at_point(Point::new(5, 50)) - 270.0).abs() < 1e-6);
    }

    #[test]
    fn drag_keyboard_and_wheel_change_the_heading() {
        use rust_widgets::event::FocusReason;

        let mut rose = CompassRose::new(Rect::new(0, 0, 100, 100));
        rose.set_step(10.0);
        rose.handle_event(&Event::mouse_press(95, 50, 1));
        assert!(rose.is_dragging());
        assert!((rose.heading() - 90.0).abs() < 1e-6);
        rose.handle_event(&Event::mouse_move(50, 95));
        assert!((rose.heading() - 180.0).abs() < 1e-6);
        rose.handle_event(&Event::mouse_release(50, 95, 1, 0));
        assert!(!rose.is_dragging());

        rose.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        rose.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert!((rose.heading() - 190.0).abs() < 1e-6);
        rose.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert!((rose.heading() - 180.0).abs() < 1e-6);
        rose.handle_event(&Event::KeyPress { key: key_codes::HOME, modifiers: 0 });
        assert_eq!(rose.heading(), 0.0);
        rose.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert!(rose.heading() > 300.0, "wheeling down turns back past north");
    }

    #[test]
    fn capability_properties_round_trip() {
        let mut rose = CompassRose::new(Rect::new(0, 0, 100, 100));
        rose.set("heading", CapabilityValue::Float(45.0)).unwrap();
        rose.set("style", CapabilityValue::String("fan".into())).unwrap();
        rose.set("rays", CapabilityValue::Float(4.0)).unwrap();
        rose.set("size_ratio", CapabilityValue::Float(0.5)).unwrap();
        assert_eq!(rose.get("heading"), Ok(CapabilityValue::Float(45.0)));
        assert_eq!(rose.get("style"), Ok(CapabilityValue::String("fan".into())));
        assert_eq!(rose.get("rays"), Ok(CapabilityValue::UInt(4)));
        assert_eq!(rose.get("size_ratio"), Ok(CapabilityValue::Float(0.5)));
        assert!(rose.set("style", CapabilityValue::String("square".into())).is_err());
        for name in rose.property_names() {
            assert!(rose.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    #[test]
    fn both_rose_styles_draw_without_panicking() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        for style in [RoseStyle::Circle, RoseStyle::Fan] {
            for side in [0u32, 8, 120] {
                let mut rose = CompassRose::new(Rect::new(0, 0, side, side));
                rose.set_rose_style(style);
                rose.set_heading(30.0);
                let svg = rust_widgets::widget::svg::render_to_svg(&mut rose);
                assert!(svg.starts_with("<svg"));
            }
        }
    }

    #[test]
    fn heading_changes_report_the_value_to_accessibility() {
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
        let id = runtime::register(Box::new(CompassRose::new(Rect::new(0, 0, 96, 96))))
            .expect("test thread has a widget registry");
        runtime::with_widget_mut(id, |widget| {
            let rose = widget_as_mut::<CompassRose>(widget).expect("registered rose");
            rose.set_heading(90.0);
            rose.set_heading(90.0);
        })
        .expect("widget is mounted");
        assert_eq!(values.lock().expect("values lock").as_slice(), &[id]);
        assert!(runtime::unregister(id));
        assert!(a11y_submit::uninstall_bridge());
    }

    /// Both styles paint a real card: bezel and tick geometry, two-tone points, hub and labels,
    /// and the circle card follows its heading.
    #[test]
    fn compass_rose_paints_card_layers_and_rotates_with_the_heading() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut rose = CompassRose::new(Rect::new(0, 0, 200, 200));
        rose.set_size_ratio(1.0);
        let north = rust_widgets::widget::svg::render_to_svg(&mut rose);
        assert!(north.contains("<path"), "rose points must be painted as vector paths");
        assert!(north.len() > 3000, "a compass card is more than a star polygon");

        rose.set_heading(90.0);
        let east = rust_widgets::widget::svg::render_to_svg(&mut rose);
        assert_ne!(north, east, "the card and cardinal letters follow the heading");

        rose.set_rose_style(RoseStyle::Fan);
        let fan = rust_widgets::widget::svg::render_to_svg(&mut rose);
        assert!(fan.contains("<path"), "the fan style paints its wedges and bezel");
        assert!(fan.len() > 1500);
    }
}
