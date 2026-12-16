// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Screen-space 3D ray picking over projected chart geometry.

use rust_widgets::core::Size;

use super::chart3d::Chart3D;
use super::geom::{project_mesh, ProjectedTriangle};

/// The nearest triangle hit by a 3D pick.
#[derive(Debug, Clone, PartialEq)]
pub struct PickHit3D {
    /// Name of the item owning the hit triangle.
    pub item: String,
    /// Triangle index inside the item's mesh.
    pub triangle_index: usize,
    /// Normalised depth of the hit triangle (smaller is nearer).
    pub depth: f32,
}

/// Ray-picking helper: screen coordinate to nearest projected triangle.
pub struct Picker3D;

impl Picker3D {
    /// Finds the nearest visible triangle containing `pixel`.
    ///
    /// The pixel must lie inside both the render target and the chart viewport;
    /// out-of-range pixels, empty scenes and degenerate targets return `None`.
    /// Overlapping triangles resolve to the smallest depth (nearest surface).
    pub fn pick(chart: &Chart3D, pixel: (f32, f32), target: Size) -> Option<PickHit3D> {
        if target.width == 0 || target.height == 0 {
            return None;
        }
        let viewport = chart.viewport();
        if viewport.width == 0 || viewport.height == 0 {
            return None;
        }
        if !pixel.0.is_finite() || !pixel.1.is_finite() {
            return None;
        }
        if pixel.0 < 0.0
            || pixel.1 < 0.0
            || pixel.0 > target.width as f32
            || pixel.1 > target.height as f32
        {
            return None;
        }
        let left = viewport.x as f32;
        let top = viewport.y as f32;
        let right = left + viewport.width as f32;
        let bottom = top + viewport.height as f32;
        if pixel.0 < left || pixel.0 > right || pixel.1 < top || pixel.1 > bottom {
            return None;
        }
        let camera = chart.camera();
        let chart_model = chart.model();
        let mut best: Option<PickHit3D> = None;
        for item in chart.items() {
            if !item.visible {
                continue;
            }
            let model = item.model.then(&chart_model);
            let triangles = project_mesh(&item.mesh, &model, &camera, viewport, target);
            for (triangle_index, triangle) in triangles.iter().enumerate() {
                if !triangle_contains(triangle, pixel) {
                    continue;
                }
                let depth = triangle.depth();
                if !depth.is_finite() {
                    continue;
                }
                if best.as_ref().is_none_or(|current| depth < current.depth) {
                    best = Some(PickHit3D { item: item.name.clone(), triangle_index, depth });
                }
            }
        }
        best
    }
}

fn triangle_contains(triangle: &ProjectedTriangle, pixel: (f32, f32)) -> bool {
    let a = (triangle.vertices[0].x, triangle.vertices[0].y);
    let b = (triangle.vertices[1].x, triangle.vertices[1].y);
    let c = (triangle.vertices[2].x, triangle.vertices[2].y);
    let area = edge(a, b, c);
    if !area.is_finite() || area.abs() <= 1e-6 {
        return false;
    }
    let w0 = edge(pixel, b, c) / area;
    let w1 = edge(a, pixel, c) / area;
    let w2 = edge(a, b, pixel) / area;
    let eps = 1e-5;
    w0 >= -eps && w1 >= -eps && w2 >= -eps
}

fn edge(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial3d::{Camera, Mat4, Mesh3D, Vec3};
    use rust_widgets::core::{Color, Rect};

    fn quad_mesh(z: f32, color: Color) -> Mesh3D {
        let vertices = vec![
            crate::spatial3d::Vertex3D::new(Vec3::new(-1.0, -1.0, z), color),
            crate::spatial3d::Vertex3D::new(Vec3::new(1.0, -1.0, z), color),
            crate::spatial3d::Vertex3D::new(Vec3::new(1.0, 1.0, z), color),
            crate::spatial3d::Vertex3D::new(Vec3::new(-1.0, 1.0, z), color),
        ];
        Mesh3D::new(vertices, vec![0, 1, 2, 0, 2, 3]).expect("valid quad")
    }

    fn chart_with_two_quads() -> Chart3D {
        let mut chart = Chart3D::new()
            .with_camera(Camera::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y))
            .with_viewport(Rect::new(0, 0, 100, 100));
        chart.add_mesh("far", quad_mesh(0.0, Color::BLUE));
        chart.add_mesh("near", quad_mesh(1.0, Color::RED));
        chart
    }

    #[test]
    fn nearest_overlapping_triangle_wins() {
        let chart = chart_with_two_quads();
        let hit = Picker3D::pick(&chart, (50.0, 50.0), Size::new(100, 100)).expect("center hit");
        assert_eq!(hit.item, "near", "the closer quad wins the overlap");
        assert!(hit.triangle_index < 2);
        assert!(hit.depth.is_finite());
    }

    #[test]
    fn out_of_range_empty_and_offset_viewport_are_honest() {
        let chart = chart_with_two_quads();
        let target = Size::new(100, 100);
        assert_eq!(Picker3D::pick(&chart, (-1.0, 50.0), target), None);
        assert_eq!(Picker3D::pick(&chart, (150.0, 50.0), target), None);
        assert_eq!(Picker3D::pick(&chart, (f32::NAN, 50.0), target), None);

        let empty = Chart3D::new().with_viewport(Rect::new(0, 0, 100, 100));
        assert_eq!(Picker3D::pick(&empty, (50.0, 50.0), target), None);
        assert_eq!(Picker3D::pick(&chart, (50.0, 50.0), Size::new(0, 100)), None);

        let offset = chart.clone().with_viewport(Rect::new(200, 200, 100, 100));
        assert_eq!(Picker3D::pick(&offset, (50.0, 50.0), target), None);
        assert_eq!(Picker3D::pick(&offset, (50.0, 50.0), Size::new(400, 400)), None);

        let mut hidden = chart;
        for item in hidden.items_mut() {
            item.visible = false;
        }
        assert_eq!(Picker3D::pick(&hidden, (50.0, 50.0), target), None);
    }

    #[test]
    fn pixel_hit_on_rotated_mesh_stays_in_bounds() {
        let mut chart = chart_with_two_quads();
        chart.set_model(Mat4::rotation(crate::spatial3d::Mat4Axis::Y, 0.4));
        let target = Size::new(100, 100);
        assert_eq!(
            Picker3D::pick(&chart, (50.0, 50.0), target).map(|hit| !hit.item.is_empty()),
            Some(true)
        );
        let _ = Picker3D::pick(&chart, (0.0, 0.0), target);
    }
}
