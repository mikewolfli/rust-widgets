// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D mouse/keyboard navigation state machine.
//!
//! The state machine tracks orbit rotation (`yaw`/`pitch`), zoom distance and
//! panning offset, maps key names to actions and normalizes yaw into
//! `(-pi, pi]`. It is pure state: no GPU or window dependency.

use core::f32::consts::PI;

use super::geom::{Camera, Vec3};

/// A discrete navigation action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavigationAction {
    /// Rotate yaw in the negative direction.
    RotateLeft,
    /// Rotate yaw in the positive direction.
    RotateRight,
    /// Raise pitch.
    RotateUp,
    /// Lower pitch.
    RotateDown,
    /// Move the camera closer.
    ZoomIn,
    /// Move the camera further away.
    ZoomOut,
    /// Pan along negative x.
    PanLeft,
    /// Pan along positive x.
    PanRight,
    /// Pan along positive y.
    PanUp,
    /// Pan along negative y.
    PanDown,
    /// Restore the initial state.
    Reset,
}

/// Why an angle normalization helper exists: wraps `yaw` into `(-pi, pi]`.
pub fn normalize_angle(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let two_pi = 2.0 * PI;
    let mut wrapped = angle % two_pi;
    if wrapped <= -PI {
        wrapped += two_pi;
    } else if wrapped > PI {
        wrapped -= two_pi;
    }
    wrapped
}

/// Mutable 3D navigation state.
#[derive(Debug, Clone, PartialEq)]
pub struct Navigation3D {
    yaw: f32,
    pitch: f32,
    distance: f32,
    offset: Vec3,
    rotation_speed: f32,
    pitch_speed: f32,
    zoom_speed: f32,
    pan_speed: f32,
    min_distance: f32,
    max_distance: f32,
    bindings: Vec<(String, NavigationAction)>,
}

impl Default for Navigation3D {
    fn default() -> Self {
        Self::new()
    }
}

impl Navigation3D {
    /// Creates a navigator with default speeds, limits and key bindings.
    pub fn new() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            distance: 6.0,
            offset: Vec3::ZERO,
            rotation_speed: 0.1,
            pitch_speed: 0.1,
            zoom_speed: 0.1,
            pan_speed: 0.25,
            min_distance: 0.1,
            max_distance: 1000.0,
            bindings: vec![
                ("ArrowLeft".to_string(), NavigationAction::RotateLeft),
                ("ArrowRight".to_string(), NavigationAction::RotateRight),
                ("ArrowUp".to_string(), NavigationAction::RotateUp),
                ("ArrowDown".to_string(), NavigationAction::RotateDown),
                ("+".to_string(), NavigationAction::ZoomIn),
                ("-".to_string(), NavigationAction::ZoomOut),
                ("A".to_string(), NavigationAction::PanLeft),
                ("D".to_string(), NavigationAction::PanRight),
                ("W".to_string(), NavigationAction::PanUp),
                ("S".to_string(), NavigationAction::PanDown),
                ("R".to_string(), NavigationAction::Reset),
            ],
        }
    }

    /// Builder helper setting the rotation speed in radians per step.
    pub fn with_rotation_speed(mut self, speed: f32) -> Self {
        self.rotation_speed = finite_positive(speed, 0.1);
        self
    }

    /// The rotation speed in radians per step.
    pub fn rotation_speed(&self) -> f32 {
        self.rotation_speed
    }

    /// Builder helper setting the zoom speed.
    pub fn with_zoom_speed(mut self, speed: f32) -> Self {
        self.zoom_speed = if speed.is_finite() { speed.clamp(0.0, 0.9) } else { 0.1 };
        self
    }

    /// The zoom speed.
    pub fn zoom_speed(&self) -> f32 {
        self.zoom_speed
    }

    /// Builder helper setting the pan step in world units.
    pub fn with_pan_speed(mut self, speed: f32) -> Self {
        self.pan_speed = finite_positive(speed, 0.25);
        self
    }

    /// The pan step in world units.
    pub fn pan_speed(&self) -> f32 {
        self.pan_speed
    }

    /// Builder helper setting the zoom distance limits.
    pub fn with_distance_limits(mut self, min: f32, max: f32) -> Self {
        let min = finite_positive(min, 0.1);
        let max = finite_positive(max, 1000.0).max(min);
        self.min_distance = min;
        self.max_distance = max;
        self.distance = self.distance.clamp(min, max);
        self
    }

    /// Sets the initial orbit distance.
    pub fn with_distance(mut self, distance: f32) -> Self {
        if distance.is_finite() {
            self.distance = distance.clamp(self.min_distance, self.max_distance);
        }
        self
    }

    /// Creates a navigator synchronized to an existing orbit camera without moving it.
    ///
    /// The camera's eye/target pair is decomposed into yaw, pitch and distance, with a zero
    /// panning offset, so applying the controller immediately reproduces the same view.
    pub fn from_camera(camera: &Camera) -> Self {
        let mut nav = Self::new();
        let delta = camera.eye.sub(camera.target);
        let distance = delta.length();
        if distance.is_finite() && distance > f32::EPSILON {
            nav.distance = distance.clamp(nav.min_distance, nav.max_distance);
            nav.yaw = normalize_angle(delta.x.atan2(delta.z));
            let limit = PI * 0.5 - 1e-4;
            nav.pitch = (delta.y / distance).clamp(-1.0, 1.0).asin().clamp(-limit, limit);
        }
        nav
    }

    /// The yaw angle in radians, normalized into `(-pi, pi]`.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// The pitch angle in radians.
    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    /// The zoom distance.
    pub fn distance(&self) -> f32 {
        self.distance
    }

    /// The panning offset.
    pub fn offset(&self) -> Vec3 {
        self.offset
    }

    /// Binds `key` to `action`, replacing an existing binding for the same key.
    pub fn bind_key(&mut self, key: impl Into<String>, action: NavigationAction) {
        let key = key.into();
        if let Some(entry) = self.bindings.iter_mut().find(|(bound, _)| *bound == key) {
            entry.1 = action;
        } else {
            self.bindings.push((key, action));
        }
    }

    /// Removes the binding of `key`, returning its action.
    pub fn unbind_key(&mut self, key: &str) -> Option<NavigationAction> {
        let index = self.bindings.iter().position(|(bound, _)| bound == key)?;
        Some(self.bindings.remove(index).1)
    }

    /// The action bound to `key`.
    pub fn binding_for(&self, key: &str) -> Option<NavigationAction> {
        self.bindings.iter().find(|(bound, _)| bound == key).map(|(_, action)| *action)
    }

    /// Every key binding in registration order.
    pub fn bindings(&self) -> &[(String, NavigationAction)] {
        &self.bindings
    }

    /// Applies a key press when `key` has a binding.
    pub fn apply_key(&mut self, key: &str) -> Option<NavigationAction> {
        let action = self.binding_for(key)?;
        self.apply_action(action);
        Some(action)
    }

    /// Applies one action to the navigation state.
    pub fn apply_action(&mut self, action: NavigationAction) {
        match action {
            NavigationAction::RotateLeft => self.rotate_by(-self.rotation_speed, 0.0),
            NavigationAction::RotateRight => self.rotate_by(self.rotation_speed, 0.0),
            NavigationAction::RotateUp => self.rotate_by(0.0, self.pitch_speed),
            NavigationAction::RotateDown => self.rotate_by(0.0, -self.pitch_speed),
            NavigationAction::ZoomIn => self.zoom_by(1.0 - self.zoom_speed),
            NavigationAction::ZoomOut => self.zoom_by(1.0 + self.zoom_speed),
            NavigationAction::PanLeft => self.pan_by(Vec3::new(-self.pan_speed, 0.0, 0.0)),
            NavigationAction::PanRight => self.pan_by(Vec3::new(self.pan_speed, 0.0, 0.0)),
            NavigationAction::PanUp => self.pan_by(Vec3::new(0.0, self.pan_speed, 0.0)),
            NavigationAction::PanDown => self.pan_by(Vec3::new(0.0, -self.pan_speed, 0.0)),
            NavigationAction::Reset => self.reset(),
        }
    }

    /// Rotates by `(delta_yaw, delta_pitch)` in radians (mouse-drag style).
    pub fn rotate_by(&mut self, delta_yaw: f32, delta_pitch: f32) {
        if delta_yaw.is_finite() {
            self.yaw = normalize_angle(self.yaw + delta_yaw);
        }
        if delta_pitch.is_finite() {
            let limit = PI * 0.5 - 1e-4;
            self.pitch = (self.pitch + delta_pitch).clamp(-limit, limit);
        }
    }

    /// Multiplies the zoom distance by `factor` (clamped to the distance limits).
    pub fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.distance = (self.distance * factor).clamp(self.min_distance, self.max_distance);
        }
    }

    /// Adds `delta` to the panning offset.
    pub fn pan_by(&mut self, delta: Vec3) {
        if delta.is_finite() {
            self.offset = self.offset.add(delta);
        }
    }

    /// Restores the initial rotation, distance and offset.
    pub fn reset(&mut self) {
        self.yaw = 0.0;
        self.pitch = 0.0;
        self.distance = 6.0_f32.clamp(self.min_distance, self.max_distance);
        self.offset = Vec3::ZERO;
    }
}

fn finite_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_binding_table_maps_keys_to_actions() {
        let mut nav = Navigation3D::new();
        assert_eq!(nav.binding_for("ArrowLeft"), Some(NavigationAction::RotateLeft));
        assert_eq!(nav.binding_for("ArrowRight"), Some(NavigationAction::RotateRight));
        assert_eq!(nav.binding_for("+"), Some(NavigationAction::ZoomIn));
        assert_eq!(nav.binding_for("missing"), None);
        assert!(!nav.bindings().is_empty());
        assert_eq!(nav.apply_key("ArrowRight"), Some(NavigationAction::RotateRight));
        assert_eq!(nav.apply_key("missing"), None);

        nav.bind_key("ArrowRight", NavigationAction::ZoomIn);
        assert_eq!(nav.binding_for("ArrowRight"), Some(NavigationAction::ZoomIn));
        let before = nav.bindings().len();
        nav.bind_key("F", NavigationAction::PanUp);
        assert_eq!(nav.bindings().len(), before + 1);
        assert_eq!(nav.unbind_key("F"), Some(NavigationAction::PanUp));
        assert_eq!(nav.unbind_key("F"), None);
    }

    #[test]
    fn angle_wrap_normalizes_yaw_into_minus_pi_pi() {
        assert!((normalize_angle(PI + 0.1) - (-PI + 0.1)).abs() < 1e-6);
        assert!((normalize_angle(-PI - 0.1) - (PI - 0.1)).abs() < 1e-6);
        assert_eq!(normalize_angle(f32::NAN), 0.0);
        assert!((normalize_angle(3.0 * PI) - PI).abs() < 1e-5);

        let mut nav = Navigation3D::new().with_rotation_speed(1.0);
        for _ in 0..10 {
            nav.apply_action(NavigationAction::RotateLeft);
        }
        assert!(nav.yaw() > -PI && nav.yaw() <= PI, "yaw wrapped: {}", nav.yaw());
        nav.rotate_by(20.0, 0.0);
        assert!(nav.yaw() > -PI && nav.yaw() <= PI);
        nav.rotate_by(0.0, 10.0);
        assert!(nav.pitch() < PI * 0.5);
    }

    #[test]
    fn from_camera_reproduces_the_camera_eye() {
        let camera = Camera::new(Vec3::new(4.0, 3.0, 6.0), Vec3::ZERO, Vec3::Z);
        let nav = Navigation3D::from_camera(&camera);
        let distance = camera.eye.sub(camera.target).length();
        assert!((nav.distance() - distance).abs() < 1e-4);
        let horizontal = nav.pitch().cos() * nav.distance();
        let eye = Vec3::new(
            camera.target.x + nav.yaw().sin() * horizontal,
            camera.target.y + nav.pitch().sin() * nav.distance(),
            camera.target.z + nav.yaw().cos() * horizontal,
        );
        assert!((eye.x - camera.eye.x).abs() < 1e-4);
        assert!((eye.y - camera.eye.y).abs() < 1e-4);
        assert!((eye.z - camera.eye.z).abs() < 1e-4);
    }

    #[test]
    fn speed_accumulates_zoom_and_pan_clamp() {
        let mut nav = Navigation3D::new().with_rotation_speed(0.2).with_pan_speed(0.5);
        nav.apply_action(NavigationAction::RotateRight);
        nav.apply_action(NavigationAction::RotateRight);
        assert!((nav.yaw() - 0.4).abs() < 1e-6, "rotation accumulates: {}", nav.yaw());
        nav.apply_action(NavigationAction::PanRight);
        nav.apply_action(NavigationAction::PanRight);
        assert_eq!(nav.offset().x, 1.0);
        nav.apply_action(NavigationAction::PanUp);
        assert_eq!(nav.offset().y, 0.5);

        let mut zoom = Navigation3D::new().with_distance_limits(1.0, 10.0).with_zoom_speed(0.5);
        let start = zoom.distance();
        zoom.apply_action(NavigationAction::ZoomIn);
        assert!(zoom.distance() < start);
        for _ in 0..50 {
            zoom.apply_action(NavigationAction::ZoomIn);
        }
        assert_eq!(zoom.distance(), 1.0, "clamped at minimum distance");
        for _ in 0..100 {
            zoom.apply_action(NavigationAction::ZoomOut);
        }
        assert_eq!(zoom.distance(), 10.0, "clamped at maximum distance");

        zoom.pan_by(Vec3::new(f32::NAN, 1.0, 0.0));
        assert_eq!(zoom.offset(), Vec3::ZERO);
        zoom.apply_action(NavigationAction::RotateLeft);
        zoom.apply_action(NavigationAction::Reset);
        assert_eq!(zoom.yaw(), 0.0);
        assert_eq!(zoom.offset(), Vec3::ZERO);
        assert_eq!(zoom.distance(), 6.0_f32.clamp(1.0, 10.0));
    }
}
