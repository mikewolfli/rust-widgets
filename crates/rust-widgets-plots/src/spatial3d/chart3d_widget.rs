// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `Chart3D` container around the spatial3d chart model.

use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::{key_codes, mouse_button, Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::shortcut::Modifiers;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::companions::{ChartTooltip, TooltipLine};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::spatial3d::chart3d::Chart3D as Chart3DModel;
use crate::spatial3d::geom::{Camera, Vec3};
use crate::spatial3d::navigation::{Navigation3D, NavigationAction};
use crate::spatial3d::picker::Picker3D;

/// Which pointer drag the active gesture performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Rotate,
    Pan,
}

const TOOLBAR_MARGIN: i32 = 8;
const TOOLBAR_GAP: i32 = 3;
const TOOLBAR_BUTTON_SIZE: i32 = 24;

/// One operation exposed by the 3D chart's built-in toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chart3DToolbarAction {
    Reset,
    ZoomOut,
    ZoomIn,
    RotateLeft,
    RotateRight,
    RotateUp,
    RotateDown,
    PanLeft,
    PanRight,
    PanUp,
    PanDown,
}

impl Chart3DToolbarAction {
    const ALL: [Self; 11] = [
        Self::Reset,
        Self::ZoomOut,
        Self::ZoomIn,
        Self::RotateLeft,
        Self::RotateRight,
        Self::RotateUp,
        Self::RotateDown,
        Self::PanLeft,
        Self::PanRight,
        Self::PanUp,
        Self::PanDown,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Reset => "H",
            Self::ZoomOut => "-",
            Self::ZoomIn => "+",
            Self::RotateLeft => "L",
            Self::RotateRight => "R",
            Self::RotateUp => "U",
            Self::RotateDown => "D",
            Self::PanLeft => "PL",
            Self::PanRight => "PR",
            Self::PanUp => "PU",
            Self::PanDown => "PD",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Reset => "Reset view",
            Self::ZoomOut => "Zoom out",
            Self::ZoomIn => "Zoom in",
            Self::RotateLeft => "Rotate left",
            Self::RotateRight => "Rotate right",
            Self::RotateUp => "Rotate up",
            Self::RotateDown => "Rotate down",
            Self::PanLeft => "Pan left",
            Self::PanRight => "Pan right",
            Self::PanUp => "Pan up",
            Self::PanDown => "Pan down",
        }
    }

    fn navigation_action(self) -> NavigationAction {
        match self {
            Self::Reset => NavigationAction::Reset,
            Self::ZoomOut => NavigationAction::ZoomOut,
            Self::ZoomIn => NavigationAction::ZoomIn,
            Self::RotateLeft => NavigationAction::RotateLeft,
            Self::RotateRight => NavigationAction::RotateRight,
            Self::RotateUp => NavigationAction::RotateUp,
            Self::RotateDown => NavigationAction::RotateDown,
            Self::PanLeft => NavigationAction::PanLeft,
            Self::PanRight => NavigationAction::PanRight,
            Self::PanUp => NavigationAction::PanUp,
            Self::PanDown => NavigationAction::PanDown,
        }
    }
}

/// 3D chart control projecting registered meshes and drawing wireframe output.
pub struct Chart3D {
    base: BaseWidget,
    model: Chart3DModel,
    title: String,
    camera_controller: Option<Navigation3D>,
    /// Target the controller's panning offset is applied relative to.
    controller_target: Vec3,
    /// Camera captured when the default controller is first created, restored by Reset.
    home_camera: Option<Camera>,
    drag: Option<(DragMode, Point)>,
    last_pick: Option<Option<usize>>,
    last_frame_emitted: u64,
    /// Whether the built-in navigation toolbar is painted.
    toolbar_visible: bool,
    /// The toolbar button the pointer is hovering, for highlight and the hint label.
    toolbar_hovered: Option<Chart3DToolbarAction>,
    /// Font family, weight and size used for projected 3D labels.
    label_font: Font,
    /// Optional hover tooltip companion attached by the host.
    tooltip: Option<ChartTooltip>,
    /// Reused line buffer handed to the attached tooltip on a hover pick.
    tooltip_lines: Vec<TooltipLine>,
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
            controller_target: Vec3::ZERO,
            home_camera: None,
            drag: None,
            last_pick: None,
            last_frame_emitted: 0,
            toolbar_visible: true,
            toolbar_hovered: None,
            label_font,
            tooltip: None,
            tooltip_lines: Vec::new(),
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
        self.controller_target = self.model.camera().target;
        self.home_camera = None;
        self.camera_controller = Some(controller);
        self.apply_controller_camera();
        self.base.request_redraw();
    }

    /// Removes the camera controller, leaving the camera where it is.
    pub fn clear_camera_controller(&mut self) {
        self.camera_controller = None;
        self.controller_target = Vec3::ZERO;
        self.home_camera = None;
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

    /// Whether the built-in navigation toolbar is visible.
    pub fn toolbar_visible(&self) -> bool {
        self.toolbar_visible
    }

    /// Shows or hides the built-in navigation toolbar.
    pub fn set_toolbar_visible(&mut self, visible: bool) {
        if self.toolbar_visible == visible {
            return;
        }
        self.toolbar_visible = visible;
        if !visible {
            self.toolbar_hovered = None;
        }
        self.base.request_redraw();
    }

    /// Creates a navigation controller synchronized to the current camera when none is mounted.
    fn ensure_controller(&mut self) {
        if self.camera_controller.is_some() {
            return;
        }
        let camera = self.model.camera();
        self.camera_controller = Some(Navigation3D::from_camera(&camera));
        self.controller_target = camera.target;
        self.home_camera = Some(camera);
    }

    /// Applies one navigation action, creating the default controller if needed.
    pub fn apply_navigation_action(&mut self, action: NavigationAction) {
        self.ensure_controller();
        if action == NavigationAction::Reset {
            if let Some(home) = self.home_camera {
                self.model.set_camera(home);
                self.camera_controller = Some(Navigation3D::from_camera(&home));
                self.controller_target = home.target;
                self.base.request_redraw();
                return;
            }
        }
        if let Some(controller) = self.camera_controller.as_mut() {
            controller.apply_action(action);
        }
        self.apply_controller_camera();
        self.base.request_redraw();
    }

    /// Restores the view to the camera the chart started with.
    pub fn reset_view(&mut self) {
        self.apply_navigation_action(NavigationAction::Reset);
    }

    /// Toolbar button rectangles paired with their action.
    fn toolbar_buttons(&self) -> Vec<(Rect, Chart3DToolbarAction)> {
        if !self.toolbar_visible {
            return Vec::new();
        }
        let geom = self.base.geometry();
        if geom.width == 0 || geom.height == 0 {
            return Vec::new();
        }
        let margin = TOOLBAR_MARGIN;
        let gap = TOOLBAR_GAP;
        let size = TOOLBAR_BUTTON_SIZE;
        let left = geom.x + margin;
        let right = geom.x + geom.width as i32 - margin;
        let top = geom.y + margin;
        let bottom = geom.y + geom.height as i32 - margin;
        if right - left < size || bottom - top < size {
            return Vec::new();
        }
        let mut buttons = Vec::with_capacity(Chart3DToolbarAction::ALL.len());
        let mut x = left;
        let mut y = top;
        for action in Chart3DToolbarAction::ALL {
            if x + size > right && x > left {
                x = left;
                y += size + gap;
            }
            if y + size > bottom {
                break;
            }
            buttons.push((Rect::new(x, y, size as u32, size as u32), action));
            x += size + gap;
        }
        buttons
    }

    /// The toolbar action under `pos`, if any.
    fn toolbar_action_at(&self, pos: Point) -> Option<Chart3DToolbarAction> {
        if !self.toolbar_visible {
            return None;
        }
        let geom = self.base.geometry();
        if geom.width == 0 || geom.height == 0 {
            return None;
        }
        let margin = TOOLBAR_MARGIN;
        let gap = TOOLBAR_GAP;
        let size = TOOLBAR_BUTTON_SIZE;
        let left = geom.x + margin;
        let right = geom.x + geom.width as i32 - margin;
        let top = geom.y + margin;
        let bottom = geom.y + geom.height as i32 - margin;
        if right - left < size || bottom - top < size {
            return None;
        }
        let mut x = left;
        let mut y = top;
        for action in Chart3DToolbarAction::ALL {
            if x + size > right && x > left {
                x = left;
                y += size + gap;
            }
            if y + size > bottom {
                break;
            }
            if Rect::new(x, y, size as u32, size as u32).contains_point(pos) {
                return Some(action);
            }
            x += size + gap;
        }
        None
    }

    /// Paints the toolbar panel, its buttons, and the hovered action's hint.
    fn draw_toolbar(&self, context: &mut RenderContext) {
        let buttons = self.toolbar_buttons();
        if buttons.is_empty() {
            return;
        }
        let geom = self.base.geometry();
        let background = self.model.background();
        let ink = background.contrast_color();
        let panel_fill = background.blend(&ink, 0.10);
        let border = ink.with_alpha(70);
        let hover_fill = background.blend(&ink, 0.22);
        let min_x = buttons.iter().map(|(rect, _)| rect.x).min().unwrap_or(geom.x);
        let min_y = buttons.iter().map(|(rect, _)| rect.y).min().unwrap_or(geom.y);
        let max_x = buttons.iter().map(|(rect, _)| rect.right()).max().unwrap_or(min_x);
        let max_y = buttons.iter().map(|(rect, _)| rect.bottom()).max().unwrap_or(min_y);
        let panel =
            Rect::new(min_x - 4, min_y - 4, (max_x - min_x + 8) as u32, (max_y - min_y + 8) as u32);
        context.fill_rounded_rect(panel, 5, panel_fill);
        context.draw_rounded_rect_stroke(panel, 5, border, 1);
        let font = self.label_font.with_size(10.0);
        for (rect, action) in &buttons {
            if self.toolbar_hovered == Some(*action) {
                context.fill_rounded_rect(*rect, 3, hover_fill);
            }
            context.draw_text_line_ellipsis(
                *rect,
                action.label(),
                &font,
                ink,
                HorizontalAlignment::Center,
            );
        }
        if let Some(action) = self.toolbar_hovered {
            let hint_font = self.label_font.with_size(11.0);
            let text = action.description();
            let text_width = context.measure_text(text, &hint_font).width as i32;
            let hint_height = 22i32;
            let hint_y = (geom.y + geom.height as i32 - hint_height - 8)
                .max(panel.y + panel.height as i32 + 4);
            let hint =
                Rect::new(geom.x + 8, hint_y, (text_width + 14).max(48) as u32, hint_height as u32);
            if hint.y + hint_height <= geom.y + geom.height as i32 {
                context.fill_rounded_rect(hint, 4, panel_fill);
                context.draw_rounded_rect_stroke(hint, 4, border, 1);
                context.draw_text_line_ellipsis(
                    hint,
                    text,
                    &hint_font,
                    ink,
                    HorizontalAlignment::Center,
                );
            }
        }
    }

    /// Applies a toolbar button action.
    fn activate_toolbar_action(&mut self, action: Chart3DToolbarAction) {
        self.apply_navigation_action(action.navigation_action());
    }

    /// Attaches a standard tooltip that paints the hovered item's name.
    pub fn attach_tooltip(&mut self, tooltip: ChartTooltip) {
        self.tooltip = Some(tooltip);
        self.base.request_redraw();
    }

    /// Recomputes the orbit camera from the navigation state.
    fn apply_controller_camera(&mut self) {
        let Some(controller) = self.camera_controller.as_ref() else {
            return;
        };
        let current = self.model.camera();
        let target = self.controller_target.add(controller.offset());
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
        if self.tooltip.is_some() {
            match hit.and_then(|index| self.model.items().get(index)) {
                Some(item) => {
                    self.tooltip_lines.clear();
                    self.tooltip_lines.push(TooltipLine::new(item.name.clone()));
                    if let Some(tooltip) = self.tooltip.as_mut() {
                        tooltip.show_lines(pos, &self.tooltip_lines);
                    }
                }
                None => {
                    self.tooltip_lines.clear();
                    if let Some(tooltip) = self.tooltip.as_mut() {
                        tooltip.hide();
                    }
                }
            }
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
            "toolbar_visible" => Ok(CapabilityValue::Bool(self.toolbar_visible)),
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
            "toolbar_visible" => {
                let CapabilityValue::Bool(visible) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_toolbar_visible(visible);
                Ok(())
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
            "toolbar_visible",
            BASE_PROPERTY_NAMES
        ]
    }

    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_camera_controller" => {
                self.clear_camera_controller();
                Ok(())
            }
            "reset_camera" => {
                self.reset_view();
                Ok(())
            }
            "zoom_in" => {
                self.apply_navigation_action(NavigationAction::ZoomIn);
                Ok(())
            }
            "zoom_out" => {
                self.apply_navigation_action(NavigationAction::ZoomOut);
                Ok(())
            }
            "rotate_left" => {
                self.apply_navigation_action(NavigationAction::RotateLeft);
                Ok(())
            }
            "rotate_right" => {
                self.apply_navigation_action(NavigationAction::RotateRight);
                Ok(())
            }
            "rotate_up" => {
                self.apply_navigation_action(NavigationAction::RotateUp);
                Ok(())
            }
            "rotate_down" => {
                self.apply_navigation_action(NavigationAction::RotateDown);
                Ok(())
            }
            "pan_left" => {
                self.apply_navigation_action(NavigationAction::PanLeft);
                Ok(())
            }
            "pan_right" => {
                self.apply_navigation_action(NavigationAction::PanRight);
                Ok(())
            }
            "pan_up" => {
                self.apply_navigation_action(NavigationAction::PanUp);
                Ok(())
            }
            "pan_down" => {
                self.apply_navigation_action(NavigationAction::PanDown);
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
            Event::MousePress { pos, button, modifiers } => {
                if let Some(action) = self.toolbar_action_at(*pos) {
                    if *button == mouse_button::PRIMARY {
                        self.activate_toolbar_action(action);
                    }
                    self.toolbar_hovered = Some(action);
                    self.drag = None;
                    self.base.request_redraw();
                    return;
                }
                let mods = Modifiers::from_event_bits(*modifiers);
                match *button {
                    mouse_button::MIDDLE => {
                        self.ensure_controller();
                        self.drag = Some((DragMode::Rotate, *pos));
                    }
                    mouse_button::PRIMARY if mods.contains(Modifiers::SHIFT) => {
                        self.ensure_controller();
                        self.drag = Some((DragMode::Pan, *pos));
                    }
                    mouse_button::PRIMARY => {
                        self.ensure_controller();
                        self.drag = Some((DragMode::Rotate, *pos));
                    }
                    mouse_button::SECONDARY => {
                        self.ensure_controller();
                        self.drag = Some((DragMode::Pan, *pos));
                    }
                    _ => self.update_pick(*pos),
                }
            }
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                let hovered = self.toolbar_action_at(*pos);
                if hovered != self.toolbar_hovered {
                    self.toolbar_hovered = hovered;
                    self.base.request_redraw();
                }
                if let Some((mode, last)) = self.drag {
                    let dx = (pos.x - last.x) as f32;
                    let dy = (pos.y - last.y) as f32;
                    if let Some(controller) = self.camera_controller.as_mut() {
                        match mode {
                            DragMode::Rotate => controller.rotate_by(dx * 0.01, -dy * 0.01),
                            DragMode::Pan => {
                                let pan = controller.pan_speed();
                                controller.pan_by(Vec3::new(-dx * pan, dy * pan, 0.0));
                            }
                        }
                        camera_changed = true;
                    }
                    self.drag = Some((mode, *pos));
                } else if hovered.is_none() {
                    self.update_pick(*pos);
                }
            }
            Event::MouseRelease { .. } | Event::PointerRelease { .. } => {
                self.drag = None;
            }
            Event::MouseLeave { .. } => {
                self.drag = None;
                self.toolbar_hovered = None;
                if self.last_pick != Some(None) {
                    self.last_pick = Some(None);
                    self.point_picked.emit(None);
                }
                if let Some(tooltip) = self.tooltip.as_mut() {
                    tooltip.hide();
                }
            }
            Event::Wheel { delta, .. } => {
                if delta.y > 0 {
                    self.apply_navigation_action(NavigationAction::ZoomIn);
                } else if delta.y < 0 {
                    self.apply_navigation_action(NavigationAction::ZoomOut);
                }
            }
            Event::MouseDoubleClick { .. } => {
                self.reset_view();
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                let action = match *key {
                    key_codes::LEFT => Some(NavigationAction::RotateLeft),
                    key_codes::RIGHT => Some(NavigationAction::RotateRight),
                    key_codes::UP => Some(NavigationAction::RotateUp),
                    key_codes::DOWN => Some(NavigationAction::RotateDown),
                    _ => None,
                };
                if let Some(action) = action {
                    self.apply_navigation_action(action);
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
        if let Some(tooltip) = self.tooltip.as_mut() {
            tooltip.base_mut().set_geometry(rect);
        }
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
        self.draw_toolbar(context);
        if let Some(tooltip) = self.tooltip.as_mut() {
            tooltip.draw(context);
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

    fn camera_distance(camera: Camera) -> f32 {
        camera.eye.sub(camera.target).length()
    }

    #[test]
    fn middle_and_ctrl_primary_drag_rotate_without_explicit_controller() {
        let mut widget = Chart3D::new(Rect::new(0, 0, 400, 300));
        let initial = widget.model().camera();

        widget.handle_event(&Event::MousePress {
            pos: Point::new(200, 150),
            button: mouse_button::MIDDLE,
            modifiers: 0,
        });
        widget.handle_event(&Event::MouseMove { pos: Point::new(230, 150) });
        widget.handle_event(&Event::MouseRelease {
            pos: Point::new(230, 150),
            button: mouse_button::MIDDLE,
            modifiers: 0,
        });
        let after_middle = widget.model().camera();
        assert_ne!(after_middle.eye, initial.eye, "middle drag rotates the camera");
        assert_eq!(
            widget.get("controller_attached").unwrap(),
            CapabilityValue::Bool(true),
            "interaction creates the default controller"
        );

        let before_ctrl = widget.model().camera();
        let ctrl = u32::from(Modifiers::CTRL.bits());
        widget.handle_event(&Event::MousePress {
            pos: Point::new(200, 150),
            button: mouse_button::PRIMARY,
            modifiers: ctrl,
        });
        widget.handle_event(&Event::MouseMove { pos: Point::new(200, 180) });
        widget.handle_event(&Event::MouseRelease {
            pos: Point::new(200, 180),
            button: mouse_button::PRIMARY,
            modifiers: ctrl,
        });
        assert_ne!(widget.model().camera().eye, before_ctrl.eye, "Ctrl+left drag rotates");
    }

    #[test]
    fn wheel_zooms_in_and_out_without_explicit_controller() {
        let mut widget = Chart3D::new(Rect::new(0, 0, 400, 300));
        let before = camera_distance(widget.model().camera());
        widget.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        let zoomed_in = camera_distance(widget.model().camera());
        assert!(zoomed_in < before, "wheel up moves the eye closer");
        widget.handle_event(&Event::Wheel { delta: Point::new(0, -1), modifiers: 0 });
        let zoomed_out = camera_distance(widget.model().camera());
        assert!(zoomed_out > zoomed_in, "wheel down moves the eye further away");
    }

    #[test]
    fn toolbar_buttons_drive_navigation_and_reset() {
        let mut widget = Chart3D::new(Rect::new(0, 0, 400, 300));
        let home = Camera::new(Vec3::new(3.0, 2.0, 5.0), Vec3::ZERO, Vec3::Z);
        widget.model_mut().set_camera(home);
        let buttons = widget.toolbar_buttons();
        assert_eq!(buttons.len(), Chart3DToolbarAction::ALL.len());

        let button_center = |action: Chart3DToolbarAction| {
            let rect = buttons
                .iter()
                .find(|(_, candidate)| *candidate == action)
                .expect("toolbar contains the action")
                .0;
            Point::new(rect.x + rect.width as i32 / 2, rect.y + rect.height as i32 / 2)
        };
        let before = camera_distance(widget.model().camera());
        let zoom_in = button_center(Chart3DToolbarAction::ZoomIn);
        widget.handle_event(&Event::MousePress {
            pos: zoom_in,
            button: mouse_button::PRIMARY,
            modifiers: 0,
        });
        widget.handle_event(&Event::MouseRelease {
            pos: zoom_in,
            button: mouse_button::PRIMARY,
            modifiers: 0,
        });
        assert!(camera_distance(widget.model().camera()) < before, "toolbar zooms in");

        let reset = button_center(Chart3DToolbarAction::Reset);
        widget.handle_event(&Event::MousePress {
            pos: reset,
            button: mouse_button::PRIMARY,
            modifiers: 0,
        });
        widget.handle_event(&Event::MouseRelease {
            pos: reset,
            button: mouse_button::PRIMARY,
            modifiers: 0,
        });
        assert_eq!(widget.model().camera(), home, "toolbar reset restores the home camera");

        widget.set_toolbar_visible(false);
        assert!(!widget.toolbar_visible());
        assert!(widget.toolbar_buttons().is_empty());
        let before_click = widget.model().camera();
        widget.handle_event(&Event::MousePress {
            pos: zoom_in,
            button: mouse_button::PRIMARY,
            modifiers: 0,
        });
        assert_eq!(widget.model().camera(), before_click, "hidden toolbar has no hit area");
    }
}
