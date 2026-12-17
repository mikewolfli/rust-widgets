// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `Chart3D` container around the spatial3d chart model.

use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::{key_codes, Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::spatial3d::chart3d::Chart3D as Chart3DModel;
use crate::spatial3d::geom::Vec3;
use crate::spatial3d::navigation::{Navigation3D, NavigationAction};
use crate::spatial3d::picker::Picker3D;

/// 3D chart control projecting registered meshes and drawing wireframe output.
pub struct Chart3D {
    base: BaseWidget,
    model: Chart3DModel,
    title: String,
    camera_controller: Option<Navigation3D>,
    drag: Option<(u8, Point)>,
    last_pick: Option<Option<usize>>,
    last_frame_emitted: u64,
    /// Font family, weight and size used for projected 3D labels.
    label_font: Font,
    /// Emitted with the new frame index after each rendered frame.
    pub frame_changed: Signal1<u64>,
    /// Emitted with the picked item index, or `None` when nothing is under the pointer.
    pub point_picked: Signal1<Option<usize>>,
}

impl Chart3D {
    /// Creates a 3D chart occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let model = Chart3DModel::new().with_viewport(geometry).with_background(Color::WHITE);
        let base = BaseWidget::new(WidgetKind::Chart3D, geometry, "Chart3D");
        let label_font = rust_widgets::widget::metrics::role_font(base.style(), 12.0);
        Self {
            base,
            model,
            title: String::new(),
            camera_controller: None,
            drag: None,
            last_pick: None,
            last_frame_emitted: 0,
            label_font,
            frame_changed: Signal1::new(),
            point_picked: Signal1::new(),
        }
    }

    /// The font used for projected 3D labels.
    pub fn label_font(&self) -> &Font {
        &self.label_font
    }

    /// Replaces the label font, clamping a non-finite or too-small size.
    ///
    /// A non-finite size falls back to `12.0` (the [`crate::spatial3d::Label3D`]
    /// default) and a finite size is raised to at least `4.0`, matching the
    /// crate's other font-size setters.
    pub fn set_label_font(&mut self, font: Font) {
        let size = if font.size().is_finite() { font.size().max(4.0) } else { 12.0 };
        self.label_font = font.with_size(size);
        self.base.request_redraw();
    }

    /// Mounts `controller` as the camera navigation state machine.
    pub fn set_camera_controller(&mut self, controller: Navigation3D) {
        self.camera_controller = Some(controller);
        self.apply_controller_camera();
        self.base.request_redraw();
    }

    /// Removes the camera controller, leaving the camera where it is.
    pub fn clear_camera_controller(&mut self) {
        self.camera_controller = None;
        self.drag = None;
    }

    /// The camera navigation controller, when one is mounted.
    pub fn camera_controller(&self) -> Option<&Navigation3D> {
        self.camera_controller.as_ref()
    }

    /// The camera navigation controller mutably, when one is mounted.
    pub fn camera_controller_mut(&mut self) -> Option<&mut Navigation3D> {
        self.camera_controller.as_mut()
    }

    /// Recomputes the orbit camera from the navigation state.
    fn apply_controller_camera(&mut self) {
        let Some(controller) = self.camera_controller.as_ref() else {
            return;
        };
        let current = self.model.camera();
        let target = current.target.add(controller.offset());
        let distance = controller.distance().max(0.0);
        let pitch = controller.pitch();
        let yaw = controller.yaw();
        let horizontal = pitch.cos() * distance;
        let eye = Vec3::new(
            target.x + yaw.sin() * horizontal,
            target.y + pitch.sin() * distance,
            target.z + yaw.cos() * horizontal,
        );
        let mut camera = current;
        camera.eye = eye;
        camera.target = target;
        self.model.set_camera(camera);
    }

    /// Updates the hover pick and emits `point_picked` when it changes.
    fn update_pick(&mut self, pos: Point) {
        let rect = self.base.geometry();
        let target = Size::new(rect.width, rect.height);
        let local = ((pos.x - rect.x) as f32, (pos.y - rect.y) as f32);
        let hit = Picker3D::pick(&self.model, local, target)
            .and_then(|hit| self.model.items().iter().position(|item| item.name == hit.item));
        if self.last_pick != Some(hit) {
            self.last_pick = Some(hit);
            self.point_picked.emit(hit);
        }
    }

    /// The chart title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sets the chart title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.base.request_redraw();
    }

    /// Access to the 3D chart model.
    pub fn model(&self) -> &Chart3DModel {
        &self.model
    }

    /// Mutable access to the 3D chart model.
    pub fn model_mut(&mut self) -> &mut Chart3DModel {
        &mut self.model
    }
}

impl Widget for Chart3D {
    fn capability_name(&self) -> Option<&'static str> {
        Some("chart3d")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(320, 240)
    }

    fn accessible_name(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.clone();
        }
        let tooltip = self.tooltip().trim();
        if !tooltip.is_empty() {
            return tooltip.to_string();
        }
        format!("{:?}", self.kind())
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "frame_changed" => {
                Some(EventSignalRef::mapped("frame_changed", &self.frame_changed, |frame| {
                    CapabilityValue::UInt(*frame)
                }))
            }
            "point_picked" => Some(EventSignalRef::mapped(
                "point_picked",
                &self.point_picked,
                |value| match value {
                    Some(index) => CapabilityValue::UInt(*index as u64),
                    None => CapabilityValue::Null,
                },
            )),
            _ => None,
        }
    }
}

impl WidgetProperties for Chart3D {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title.clone())),
            "item_count" => Ok(CapabilityValue::UInt(self.model.item_count() as u64)),
            "frame_count" => Ok(CapabilityValue::UInt(self.model.frame_count())),
            "controller_attached" => Ok(CapabilityValue::Bool(self.camera_controller.is_some())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "title" => {
                let CapabilityValue::String(title) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_title(title);
                Ok(())
            }
            "item_count" | "frame_count" | "controller_attached" => {
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "title",
            "item_count",
            "frame_count",
            "controller_attached",
            BASE_PROPERTY_NAMES
        ]
    }

    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_camera_controller" => {
                self.clear_camera_controller();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for Chart3D {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        let mut camera_changed = false;
        match event {
            Event::MousePress { pos, button: 1, .. } => {
                self.drag = Some((1, *pos));
            }
            Event::MousePress { pos, button: 3, .. } => {
                self.drag = Some((2, *pos));
            }
            Event::MousePress { pos, .. } => {
                self.update_pick(*pos);
            }
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                if let Some((mode, last)) = self.drag {
                    let dx = (pos.x - last.x) as f32;
                    let dy = (pos.y - last.y) as f32;
                    if let Some(controller) = self.camera_controller.as_mut() {
                        if mode == 1 {
                            controller.rotate_by(dx * 0.01, -dy * 0.01);
                        } else {
                            let pan = controller.pan_speed();
                            controller.pan_by(Vec3::new(-dx * pan, dy * pan, 0.0));
                        }
                        camera_changed = true;
                    }
                    self.drag = Some((mode, *pos));
                }
                self.update_pick(*pos);
            }
            Event::MouseRelease { .. } | Event::PointerRelease { .. } => {
                self.drag = None;
            }
            Event::MouseLeave { .. } => {
                self.drag = None;
                if self.last_pick != Some(None) {
                    self.last_pick = Some(None);
                    self.point_picked.emit(None);
                }
            }
            Event::Wheel { delta, .. } => {
                if let Some(controller) = self.camera_controller.as_mut() {
                    let action = if delta.y > 0 {
                        NavigationAction::ZoomIn
                    } else {
                        NavigationAction::ZoomOut
                    };
                    controller.apply_action(action);
                    camera_changed = true;
                }
            }
            Event::MouseDoubleClick { .. } => {
                if let Some(controller) = self.camera_controller.as_mut() {
                    controller.apply_action(NavigationAction::Reset);
                    camera_changed = true;
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                let action = match *key {
                    key_codes::LEFT => Some(NavigationAction::RotateLeft),
                    key_codes::RIGHT => Some(NavigationAction::RotateRight),
                    key_codes::UP => Some(NavigationAction::RotateUp),
                    key_codes::DOWN => Some(NavigationAction::RotateDown),
                    _ => None,
                };
                if let (Some(action), Some(controller)) = (action, self.camera_controller.as_mut())
                {
                    controller.apply_action(action);
                    camera_changed = true;
                }
            }
            _ => {}
        }
        if camera_changed {
            self.apply_controller_camera();
            self.base.request_redraw();
        }
    }
}

impl Draw for Chart3D {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        self.model.set_viewport(rect);
        let background = self.model.background();
        context.fill_rect(rect, background);
        let target = Size::new(rect.width, rect.height);
        // Prefer the GPU raster path once a parent adapter has been selected, and
        // fall back to the projected wireframe honestly when no adapter exists or
        // the mesh pass fails. The projected frame (and its cached geometry) is
        // shared by both paths, so a raster frame still draws its labels here.
        let rasterized = if self.model.gpu_tier().is_some() {
            match self.model.rasterize_frame(target) {
                Ok(bitmap) => {
                    context.draw_image(rect.x, rect.y, rect.width, rect.height, bitmap.pixels());
                    true
                }
                Err(error) => {
                    log::debug!(
                        "[plots] Chart3D raster path unavailable, drawing wireframe: {error}"
                    );
                    false
                }
            }
        } else {
            false
        };
        let Ok(frame) = self.model.render_frame(target) else {
            return;
        };
        if frame.frame_index != self.last_frame_emitted {
            self.last_frame_emitted = frame.frame_index;
            self.frame_changed.emit(frame.frame_index);
        }
        if !rasterized {
            for triangle in &frame.triangles {
                let vertices = triangle.vertices;
                let p0 = Point::from_f32(vertices[0].x, vertices[0].y);
                let p1 = Point::from_f32(vertices[1].x, vertices[1].y);
                let p2 = Point::from_f32(vertices[2].x, vertices[2].y);
                context.draw_line(p0, p1, triangle.color);
                context.draw_line(p1, p2, triangle.color);
                context.draw_line(p2, p0, triangle.color);
            }
            for point in &frame.scatter_points {
                let center = Point::from_f32(point.x, point.y);
                context.fill_circle(center, 2, point.color);
            }
            for segment in &frame.line_segments {
                let start = Point::from_f32(segment.start[0], segment.start[1]);
                let end = Point::from_f32(segment.end[0], segment.end[1]);
                let width = segment.width.round().max(1.0) as u32;
                context.draw_line_stroke(start, end, segment.color, width);
            }
        }
        for label in &frame.labels {
            let origin = Point::from_f32(label.top_left.0, label.top_left.1);
            context.draw_text(
                origin,
                &label.text,
                &self.label_font,
                label.color,
                HorizontalAlignment::Left,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial3d::{Mesh3D, Vec3, Vertex3D};

    #[test]
    fn label_font_defaults_to_theme_and_clamps_its_size() {
        let mut widget = Chart3D::new(Rect::new(0, 0, 200, 160));
        assert!(widget.label_font().size() >= 4.0);
        widget.set_label_font(Font::simple("Test Face", 1.0));
        assert_eq!(widget.label_font().family(), "Test Face");
        assert_eq!(widget.label_font().size(), 4.0);
        widget.set_label_font(Font::simple("Test Face", f32::NAN));
        assert_eq!(widget.label_font().size(), 12.0);
    }

    #[test]
    fn chart3d_widget_starts_empty_and_tracks_frames() {
        let mut widget = Chart3D::new(Rect::new(0, 0, 200, 160));
        assert_eq!(widget.kind(), WidgetKind::Chart3D);
        assert_eq!(widget.get("item_count").unwrap(), CapabilityValue::UInt(0));
        let mesh = Mesh3D::new(
            vec![
                Vertex3D::new(Vec3::new(0.0, 0.0, 0.0), Color::WHITE),
                Vertex3D::new(Vec3::new(1.0, 0.0, 0.0), Color::WHITE),
                Vertex3D::new(Vec3::new(0.0, 1.0, 0.0), Color::WHITE),
            ],
            vec![0, 1, 2],
        )
        .expect("valid triangle mesh");
        widget.model_mut().add_mesh("triangle", mesh);
        assert_eq!(widget.get("item_count").unwrap(), CapabilityValue::UInt(1));
    }

    #[test]
    fn focused_arrow_keys_orbit_the_camera() {
        use rust_widgets::event::FocusReason;

        let mut widget = Chart3D::new(Rect::new(0, 0, 200, 160));
        widget.set_camera_controller(Navigation3D::new());
        let initial = widget.model().camera();
        widget.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_eq!(widget.model().camera(), initial, "keys need focus");

        widget.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        widget.handle_event(&Event::KeyPress { key: key_codes::RIGHT, modifiers: 0 });
        assert_ne!(widget.model().camera().eye, initial.eye, "right orbits the camera");
        let yaw_after_right = widget.camera_controller().expect("controller attached").yaw();
        widget.handle_event(&Event::KeyPress { key: key_codes::LEFT, modifiers: 0 });
        assert!(
            (widget.camera_controller().expect("controller attached").yaw() - yaw_after_right)
                .abs()
                > 1e-6,
            "left changes yaw back"
        );
        let before_up = widget.camera_controller().expect("controller attached").pitch();
        widget.handle_event(&Event::KeyPress { key: key_codes::UP, modifiers: 0 });
        assert!(widget.camera_controller().expect("controller attached").pitch() > before_up);
        let before_down = widget.camera_controller().expect("controller attached").pitch();
        widget.handle_event(&Event::KeyPress { key: key_codes::DOWN, modifiers: 0 });
        assert!(widget.camera_controller().expect("controller attached").pitch() < before_down);
    }
}
