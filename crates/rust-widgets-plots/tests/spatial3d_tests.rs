// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Public-surface smoke tests for the `spatial3d` family.

#![cfg(feature = "spatial3d")]

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::gpu::GpuBackendTier;
use rust_widgets_plots::base::{Interval, Point3};
use rust_widgets_plots::spatial3d::chart3d::Chart3D;
use rust_widgets_plots::spatial3d::{
    backend_ladder_tiers, partition, AutoScaler3D, Axis3D, Axis3DKind, Chart3DRenderError,
    ColorMap3DAdapter, CoordSystem3D, Function3D, GridMapping3D, LinearScale3D, LogScale3D, MeshIO,
    ParametricSurface3D, Surface3D, Theme3D, Viewport3D,
};

#[test]
fn public_spatial3d_surface_end_to_end_geometry_pipeline() {
    let theme = Theme3D::dark();
    assert!(theme.color_map.preset_value().is_some());

    let function =
        Function3D::new(Interval::new(-1.0, 1.0), Interval::new(-1.0, 1.0), 4, 3).unwrap();
    let surface: Surface3D =
        function.sample(|x, y| x * x + y * y).unwrap().with_color_map(ColorMap3DAdapter::default());
    let mesh = surface.to_mesh().unwrap();
    assert_eq!(mesh.vertex_count(), 12);
    assert_eq!(mesh.triangle_count(), 12);

    let encoded = MeshIO::encode(&mesh);
    assert_eq!(MeshIO::decode(&encoded).unwrap(), mesh);

    let mut chart = Chart3D::new().with_viewport(Rect::new(0, 0, 80, 60));
    chart.add_mesh("surface", mesh);
    let frame = chart.render_frame(Size::new(80, 60)).unwrap();
    assert_eq!(frame.frame_index, 1);
    assert!(!frame.rasterized);
    assert_eq!(frame.triangles.len(), 12);
    match chart.rasterize_frame(Size::new(80, 60)) {
        Ok(bitmap) => assert_eq!(bitmap.dimensions(), (80, 60)),
        Err(Chart3DRenderError::RasterizerUnavailable { .. })
        | Err(Chart3DRenderError::GpuRenderFailed { .. }) => {}
        Err(other) => panic!("unexpected rasterize error: {other:?}"),
    }

    let param =
        ParametricSurface3D::new(Interval::new(0.0, 1.0), Interval::new(0.0, 1.0), 2, 2).unwrap();
    let torus = param.sample(|u, v| Point3::new(u, v, u - v)).unwrap();
    assert_eq!(torus.triangle_count(), 2);
}

#[test]
fn public_spatial3d_surface_scales_axes_viewport_and_theme() {
    let linear = LinearScale3D::new(0.0, 10.0).unwrap();
    assert_eq!(linear.map(5.0), Some(0.5));
    assert!(LogScale3D::new(0.0, 10.0).unwrap_err().to_string().contains("positive"));

    let scaler = AutoScaler3D::new();
    let points = [Point3::new(0.0, 0.0, 1.0), Point3::new(2.0, 4.0, 9.0)];
    let mapping: GridMapping3D =
        scaler.auto_scale(&points, Point3::zero(), Point3::new(1.0, 1.0, 1.0)).unwrap();
    let mapped = mapping.map(points[0]).unwrap();
    assert!(mapped.x > 0.0 && mapped.x < 1.0);

    let x = Axis3D::new(Axis3DKind::X, "X", Interval::new(0.0, 10.0)).unwrap();
    let y = Axis3D::new(Axis3DKind::Y, "Y", Interval::new(0.0, 10.0)).unwrap();
    let z = Axis3D::new(Axis3DKind::Z, "Z", Interval::new(0.0, 10.0)).unwrap();
    let system = CoordSystem3D::new(x, y, z, Point3::zero(), Point3::new(1.0, 1.0, 1.0)).unwrap();
    assert_eq!(system.axis_line_world(Axis3DKind::X).0, Point3::zero());

    let rects = partition(Size::new(20, 10), 2, 2).unwrap();
    assert_eq!(rects.len(), 4);
    let viewport = Viewport3D::new(rects[0], chart_camera());
    assert_eq!(viewport.rect, Rect::new(0, 0, 10, 5));
    assert_eq!(viewport.background, Color::BLACK);

    let tiers = backend_ladder_tiers();
    assert_eq!(tiers[0], GpuBackendTier::Primary);
    let presets = Theme3D::presets();
    assert_eq!(presets.len(), 4);
    assert_ne!(presets[0], Theme3D::default());
}

#[test]
fn navigation_controller_orbits_pans_and_zooms_the_chart3d_widget() {
    use rust_widgets::event::{Event, EventHandler};
    use rust_widgets_plots::spatial3d::chart3d_widget::Chart3D;
    use rust_widgets_plots::spatial3d::navigation::Navigation3D;

    let mut widget = Chart3D::new(Rect::new(0, 0, 200, 160));
    widget.set_camera_controller(Navigation3D::new());
    let initial = widget.model().camera();
    assert!(widget.camera_controller().is_some());

    widget.handle_event(&Event::MousePress {
        pos: rust_widgets::core::Point::new(50, 50),
        button: 1,
        modifiers: 0,
    });
    widget.handle_event(&Event::MouseMove { pos: rust_widgets::core::Point::new(70, 50) });
    widget.handle_event(&Event::MouseRelease {
        pos: rust_widgets::core::Point::new(70, 50),
        button: 1,
        modifiers: 0,
    });
    let orbited = widget.model().camera();
    assert_ne!(orbited.eye, initial.eye, "left drag orbits the camera");

    widget.handle_event(&Event::MousePress {
        pos: rust_widgets::core::Point::new(50, 50),
        button: 3,
        modifiers: 0,
    });
    widget.handle_event(&Event::MouseMove { pos: rust_widgets::core::Point::new(60, 55) });
    widget.handle_event(&Event::MouseRelease {
        pos: rust_widgets::core::Point::new(60, 55),
        button: 3,
        modifiers: 0,
    });
    let panned = widget.model().camera();
    assert_ne!(panned.target, orbited.target, "right drag pans the target");

    let distance_before = widget
        .camera_controller()
        .map(|controller| controller.distance())
        .expect("controller remains attached");
    widget
        .handle_event(&Event::Wheel { delta: rust_widgets::core::Point::new(0, 1), modifiers: 0 });
    let distance_after = widget
        .camera_controller()
        .map(|controller| controller.distance())
        .expect("controller remains attached");
    assert!(distance_after < distance_before, "positive wheel delta zooms in");
}

fn chart_camera() -> rust_widgets_plots::spatial3d::Camera {
    rust_widgets_plots::spatial3d::Camera::new(
        rust_widgets_plots::spatial3d::Vec3::new(0.0, 0.0, 4.0),
        rust_widgets_plots::spatial3d::Vec3::ZERO,
        rust_widgets_plots::spatial3d::Vec3::Y,
    )
}
