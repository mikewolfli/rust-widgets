// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! GPU rasterization bridge for [`Chart3D`] through the parent crate's
//! `wgpu_backend::WgpuRenderer` mesh pass.
//!
//! The parent renderer owns the depth-tested `3d` pipeline and the readback
//! path; this module only converts the plots crate's mirrored geometry into the
//! parent `render::mesh3d` types, composites the transparent mesh frame over
//! the chart background, and overlays the projected scatter points and line
//! segments in 2D. Labels remain in the projected [`Chart3DFrame`] for the
//! caller's text renderer.

use std::sync::Mutex;

use rust_widgets::core::Color;
use rust_widgets::render::math3d::Mat4 as CoreMat4;
use rust_widgets::render::mesh3d::{
    Camera as CoreCamera, Mesh3D as CoreMesh3D, Vec3 as CoreVec3, Vertex3D as CoreVertex3D,
};
use rust_widgets::wgpu_backend::WgpuRenderer;

use super::chart3d::{Chart3D, Chart3DFrame, Chart3DRenderError};
use super::geom::Vec3;
use super::io::BitmapWriter;

static GPU_RENDERER: Mutex<Option<WgpuRenderer>> = Mutex::new(None);

fn to_core_vec3(value: Vec3) -> CoreVec3 {
    CoreVec3::new(value.x, value.y, value.z)
}

fn to_core_camera(chart: &Chart3D) -> CoreCamera {
    let camera = chart.camera();
    CoreCamera {
        eye: to_core_vec3(camera.eye),
        target: to_core_vec3(camera.target),
        up: to_core_vec3(camera.up),
        fov_y: camera.fov_y,
        near: camera.near,
        far: camera.far,
    }
}

fn build_core_mesh(chart: &Chart3D) -> Result<CoreMesh3D, String> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let chart_model = chart.model();
    for item in chart.items() {
        if !item.visible {
            continue;
        }
        let model = item.model.then(&chart_model);
        let base = u32::try_from(vertices.len())
            .map_err(|_| "the 3D scene exceeds the u32 vertex limit".to_string())?;
        for vertex in item.mesh.vertices() {
            let point = vertex.position;
            let world = model.transform_point(point.x, point.y, point.z);
            let w =
                if world[3].is_finite() && world[3].abs() > f32::EPSILON { world[3] } else { 1.0 };
            let position = CoreVec3::new(world[0] / w, world[1] / w, world[2] / w);
            let color = item.color_override.unwrap_or(vertex.color);
            vertices.push(CoreVertex3D::new(position, color));
        }
        for &index in item.mesh.indices() {
            indices.push(base + index);
        }
    }
    CoreMesh3D::new(vertices, indices).map_err(|error| error.to_string())
}

fn blend_over(source: [u8; 4], background: Color) -> [u8; 4] {
    let src_a = source[3] as u32;
    if src_a == 0 {
        return [background.r, background.g, background.b, background.a];
    }
    let dst_a = background.a as u32;
    let inv_src = 255 - src_a;
    let out_a = src_a + (dst_a * inv_src) / 255;
    if out_a == 0 {
        return [0, 0, 0, 0];
    }
    let channel = |src: u8, dst: u8| -> u8 {
        let value = (src as u32 * src_a * 255 + dst as u32 * dst_a * inv_src) / (out_a * 255);
        value.min(255) as u8
    };
    [
        channel(source[0], background.r),
        channel(source[1], background.g),
        channel(source[2], background.b),
        out_a.min(255) as u8,
    ]
}

fn composite_background(rendered: &[u8], background: Color) -> Vec<u8> {
    let mut out = Vec::with_capacity(rendered.len());
    for pixel in rendered.as_chunks::<4>().0 {
        let blended = blend_over([pixel[0], pixel[1], pixel[2], pixel[3]], background);
        out.extend_from_slice(&blended);
    }
    out
}

fn draw_filled_circle(bitmap: &mut BitmapWriter, cx: f32, cy: f32, radius: i32, color: Color) {
    if !cx.is_finite() || !cy.is_finite() || radius < 0 {
        return;
    }
    let cx = cx.round() as i32;
    let cy = cy.round() as i32;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let x = cx + dx;
            let y = cy + dy;
            if x >= 0 && y >= 0 {
                let _ = bitmap.set_pixel(x as u32, y as u32, color);
            }
        }
    }
}

fn draw_line_segment(
    bitmap: &mut BitmapWriter,
    start: (f32, f32),
    end: (f32, f32),
    color: Color,
    width: i32,
) {
    if !start.0.is_finite() || !start.1.is_finite() || !end.0.is_finite() || !end.1.is_finite() {
        return;
    }
    let (x0, y0) = (start.0.round() as i32, start.1.round() as i32);
    let (x1, y1) = (end.0.round() as i32, end.1.round() as i32);
    let dx = (x1 - x0).abs();
    let dy = (y1 - y0).abs();
    let steps = dx.max(dy).max(1);
    let width = width.max(1);
    let half = width / 2;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let x = x0 + ((x1 - x0) as f32 * t).round() as i32;
        let y = y0 + ((y1 - y0) as f32 * t).round() as i32;
        for oy in -half..=half {
            for ox in -half..=half {
                let px = x + ox;
                let py = y + oy;
                if px >= 0 && py >= 0 {
                    let _ = bitmap.set_pixel(px as u32, py as u32, color);
                }
            }
        }
    }
}

fn render_gpu_mesh(chart: &Chart3D, frame: &Chart3DFrame) -> Result<Vec<u8>, Chart3DRenderError> {
    let core_mesh = build_core_mesh(chart)
        .map_err(|message| Chart3DRenderError::GpuRenderFailed { message })?;
    let core_camera = to_core_camera(chart);
    let width = frame.target.width;
    let height = frame.target.height;
    let viewport = frame.viewport;
    let mut slot = GPU_RENDERER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_none() {
        match WgpuRenderer::new() {
            Ok(renderer) => *slot = Some(renderer),
            Err(message) => {
                log::debug!("[plots] wgpu renderer unavailable for Chart3D: {message}");
                return Err(Chart3DRenderError::RasterizerUnavailable { tier: chart.gpu_tier() });
            }
        }
    }
    let renderer = slot.as_ref().expect("renderer initialized above");
    let result = renderer.render_mesh_3d_gpu(
        width,
        height,
        &core_mesh,
        &CoreMat4::IDENTITY,
        &core_camera,
        viewport,
    );
    match result {
        Ok(pixels) => Ok(pixels),
        Err(message) => {
            *slot = None;
            Err(Chart3DRenderError::GpuRenderFailed { message })
        }
    }
}

/// Rasterizes `frame` (built from `chart` without advancing the frame loop).
pub(super) fn rasterize(
    chart: &Chart3D,
    frame: &Chart3DFrame,
) -> Result<BitmapWriter, Chart3DRenderError> {
    let rendered = render_gpu_mesh(chart, frame)?;
    let expected = frame.target.width as usize * frame.target.height as usize * 4;
    if rendered.len() != expected {
        return Err(Chart3DRenderError::GpuRenderFailed {
            message: format!(
                "the GPU mesh pass returned {} bytes for a {}x{} target (expected {expected})",
                rendered.len(),
                frame.target.width,
                frame.target.height
            ),
        });
    }
    let composited = composite_background(&rendered, frame.background);
    let mut bitmap = BitmapWriter::from_rgba8(frame.target.width, frame.target.height, composited)
        .map_err(|error| Chart3DRenderError::GpuRenderFailed { message: error.to_string() })?;

    for point in &frame.scatter_points {
        draw_filled_circle(&mut bitmap, point.x, point.y, 2, point.color);
    }
    for segment in &frame.line_segments {
        let width = segment.width.round().clamp(1.0, 16.0) as i32;
        draw_line_segment(
            &mut bitmap,
            (segment.start[0], segment.start[1]),
            (segment.end[0], segment.end[1]),
            segment.color,
            width,
        );
    }
    Ok(bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_composition_handles_transparent_and_opaque_pixels() {
        let background = Color::rgba(10, 20, 30, 255);
        assert_eq!(blend_over([0, 0, 0, 0], background), [10, 20, 30, 255]);
        assert_eq!(blend_over([255, 0, 0, 255], background), [255, 0, 0, 255]);
        let half = blend_over([255, 0, 0, 128], background);
        assert!(half[0] > 128 && half[3] == 255);
        assert_eq!(composite_background(&[0, 0, 0, 0], background), vec![10, 20, 30, 255]);
    }

    #[test]
    fn overlays_draw_inside_the_bitmap_and_clip_outside() {
        let mut bitmap = BitmapWriter::new(20, 20, Color::BLACK).unwrap();
        draw_filled_circle(&mut bitmap, 5.0, 5.0, 2, Color::RED);
        assert_eq!(bitmap.pixel(5, 5), Some(Color::RED));
        assert_eq!(bitmap.pixel(0, 0), Some(Color::BLACK));
        draw_filled_circle(&mut bitmap, f32::NAN, 1.0, 2, Color::RED);
        draw_filled_circle(&mut bitmap, -20.0, -20.0, 2, Color::RED);
        draw_line_segment(&mut bitmap, (0.0, 0.0), (19.0, 19.0), Color::GREEN, 2);
        assert_eq!(bitmap.pixel(10, 10), Some(Color::GREEN));
        draw_line_segment(&mut bitmap, (0.0, 0.0), (f32::INFINITY, 1.0), Color::BLUE, 1);
        assert_eq!(bitmap.pixel(0, 0), Some(Color::GREEN));
    }
}
