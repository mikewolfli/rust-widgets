// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Widget-layer `Chart3D` container around the spatial3d chart model.

use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use crate::spatial3d::chart3d::Chart3D as Chart3DModel;

/// 3D chart control projecting registered meshes and drawing wireframe output.
pub struct Chart3D {
    base: BaseWidget,
    model: Chart3DModel,
}

impl Chart3D {
    /// Creates a 3D chart occupying `geometry`.
    pub fn new(geometry: Rect) -> Self {
        let model = Chart3DModel::new().with_viewport(geometry).with_background(Color::WHITE);
        Self { base: BaseWidget::new(WidgetKind::Chart3D, geometry, "Chart3D"), model }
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

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

impl WidgetProperties for Chart3D {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "item_count" => Ok(CapabilityValue::UInt(self.model.item_count() as u64)),
            "frame_count" => Ok(CapabilityValue::UInt(self.model.frame_count())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        base_property_set(self, name, value)
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["item_count", "frame_count"]
    }
}

impl EventHandler for Chart3D {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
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
        if let Ok(frame) = self.model.render_frame(target) {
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
            for label in &frame.labels {
                let font = Font::new("Arial", label.font_size, false, false);
                let origin = Point::from_f32(label.top_left.0, label.top_left.1);
                context.draw_text(
                    origin,
                    &label.text,
                    &font,
                    label.color,
                    HorizontalAlignment::Left,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial3d::{Mesh3D, Vec3, Vertex3D};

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
}
