// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Public-surface smoke tests for the `spatial3d` family.

#![cfg(feature = "spatial3d")]

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::gpu::GpuBackendTier;
use rust_widgets_plots::base::{ColorMapPreset, Interval, LinearColorMap, Point3};
use rust_widgets_plots::spatial3d::chart3d::Chart3D;
use rust_widgets_plots::spatial3d::{
    backend_ladder_tiers, partition, project_point, AutoScaler3D, Axis3D, Axis3DKind, BitmapError,
    BitmapWriter, Camera, Chart3DRenderError, ColorMap3DAdapter, CoordSystem3D, CoordSystem3DError,
    Data3DCodec, Data3DCodecError, Function3D, GridMapping3D, LinearScale3D, LogScale3D, Mat4,
    Mesh3D, MeshIO, MeshIOError, ParametricSurface3D, Picker3D, Surface3D, Theme3D, Vec3, Vertex3D,
    Viewport3D, DATA3D_MAGIC, DATA3D_VERSION,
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
#[cfg(device_profile)]
fn navigation_controller_orbits_pans_and_zooms_the_chart3d_widget() {
    use rust_widgets::event::{Event, EventHandler};
    use rust_widgets_plots::spatial3d::chart3d_widget::Chart3D;
    use rust_widgets_plots::spatial3d::navigation::Navigation3D;

    let mut widget = Chart3D::new(Rect::new(0, 0, 200, 160));
    widget.set_camera_controller(Navigation3D::new());
    let initial = widget.model().camera();
    assert!(widget.camera_controller().is_some());

    widget.handle_event(&Event::MousePress {
        pos: rust_widgets::core::Point::new(120, 120),
        button: 1,
        modifiers: 0,
    });
    widget.handle_event(&Event::MouseMove { pos: rust_widgets::core::Point::new(140, 120) });
    widget.handle_event(&Event::MouseRelease {
        pos: rust_widgets::core::Point::new(140, 120),
        button: 1,
        modifiers: 0,
    });
    let orbited = widget.model().camera();
    assert_ne!(orbited.eye, initial.eye, "left drag orbits the camera");

    widget.handle_event(&Event::MousePress {
        pos: rust_widgets::core::Point::new(120, 120),
        button: 3,
        modifiers: 0,
    });
    widget.handle_event(&Event::MouseMove { pos: rust_widgets::core::Point::new(130, 125) });
    widget.handle_event(&Event::MouseRelease {
        pos: rust_widgets::core::Point::new(130, 125),
        button: 3,
        modifiers: 0,
    });
    let middle_orbited = widget.model().camera();
    assert_ne!(middle_orbited.eye, orbited.eye, "middle drag orbits the camera");

    widget.handle_event(&Event::MousePress {
        pos: rust_widgets::core::Point::new(120, 120),
        button: 2,
        modifiers: 0,
    });
    widget.handle_event(&Event::MouseMove { pos: rust_widgets::core::Point::new(130, 125) });
    widget.handle_event(&Event::MouseRelease {
        pos: rust_widgets::core::Point::new(130, 125),
        button: 2,
        modifiers: 0,
    });
    let panned = widget.model().camera();
    assert_ne!(panned.target, middle_orbited.target, "right drag pans the target");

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

fn quad_mesh(z: f32, color: Color) -> Mesh3D {
    let vertices = vec![
        Vertex3D::new(Vec3::new(-1.0, -1.0, z), color),
        Vertex3D::new(Vec3::new(1.0, -1.0, z), color),
        Vertex3D::new(Vec3::new(1.0, 1.0, z), color),
        Vertex3D::new(Vec3::new(-1.0, 1.0, z), color),
    ];
    Mesh3D::new(vertices, vec![0, 1, 2, 0, 2, 3]).expect("valid quad")
}

#[test]
fn spatial3d_picker_hits_the_nearest_visible_triangle_and_misses_honestly() {
    let mut chart = Chart3D::new()
        .with_camera(Camera::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y))
        .with_viewport(Rect::new(0, 0, 100, 100));
    chart.add_mesh("far", quad_mesh(0.0, Color::BLUE));
    chart.add_mesh("near", quad_mesh(1.0, Color::RED));
    let target = Size::new(100, 100);

    let hit = Picker3D::pick(&chart, (50.0, 50.0), target).expect("centre hits the scene");
    assert_eq!(hit.item, "near", "the nearer quad wins the overlap");
    assert!(hit.triangle_index < 2);
    assert!(hit.depth.is_finite());

    assert_eq!(Picker3D::pick(&chart, (-1.0, 50.0), target), None);
    assert_eq!(Picker3D::pick(&chart, (150.0, 50.0), target), None);
    assert_eq!(Picker3D::pick(&chart, (f32::NAN, 50.0), target), None);
    assert_eq!(Picker3D::pick(&chart, (50.0, 50.0), Size::new(0, 100)), None);

    let empty = Chart3D::new().with_viewport(Rect::new(0, 0, 100, 100));
    assert_eq!(Picker3D::pick(&empty, (50.0, 50.0), target), None);

    for item in chart.items_mut() {
        item.visible = false;
    }
    assert_eq!(Picker3D::pick(&chart, (50.0, 50.0), target), None);
}

#[test]
fn spatial3d_mesh_io_round_trips_and_bitmap_writer_validates_input() {
    let mesh = Mesh3D::new(
        vec![
            Vertex3D::new(Vec3::new(0.0, 0.0, 1.0), Color::RED),
            Vertex3D::new(Vec3::new(1.0, 0.0, 1.0), Color::GREEN),
            Vertex3D::new(Vec3::new(0.0, 1.0, 1.0), Color::BLUE),
        ],
        vec![0, 1, 2],
    )
    .expect("valid triangle");
    let encoded = MeshIO::encode(&mesh);
    let decoded = MeshIO::decode(&encoded).expect("round trip");
    assert_eq!(decoded, mesh);
    assert_eq!(decoded.vertex_count(), 3);
    assert_eq!(decoded.triangle_count(), 1);

    assert_eq!(MeshIO::decode("BAD\n"), Err(MeshIOError::InvalidHeader("BAD".to_string())));
    assert_eq!(MeshIO::decode(""), Err(MeshIOError::MissingSection("header")));
    let malformed = encoded.replace("VERTICES ", "VERTICES x");
    assert!(matches!(MeshIO::decode(&malformed), Err(MeshIOError::MalformedLine { .. })));

    let mut bitmap = BitmapWriter::new(2, 2, Color::rgba(0, 0, 0, 255)).expect("bitmap");
    assert_eq!(bitmap.dimensions(), (2, 2));
    assert!(bitmap.set_pixel(1, 1, Color::rgba(10, 20, 30, 200)));
    assert_eq!(bitmap.pixel(1, 1), Some(Color::rgba(10, 20, 30, 200)));
    assert_eq!(bitmap.to_rgba_bytes().len(), 16);
    assert_eq!(bitmap.pixel(2, 1), None);
    assert_eq!(
        BitmapWriter::new(0, 4, Color::BLACK),
        Err(BitmapError::ZeroDimension { width: 0, height: 4 })
    );
    assert_eq!(
        BitmapWriter::from_rgba8(2, 2, vec![0; 3]),
        Err(BitmapError::InvalidPixelLength { expected: 16, found: 3 })
    );
}

#[test]
fn spatial3d_data3d_codec_round_trips_values_themes_and_color_maps() {
    let vector = Vec3::new(1.5, -2.25, 3.75);
    let encoded = Data3DCodec::encode_vec3(vector);
    assert_eq!(&encoded[0..4], &DATA3D_MAGIC);
    assert_eq!(&encoded[4..6], &DATA3D_VERSION.to_le_bytes());
    assert_eq!(Data3DCodec::decode_vec3(&encoded), Ok(vector));

    let color = Color::rgba(11, 22, 33, 44);
    let encoded_color = Data3DCodec::encode_color(color);
    assert_eq!(Data3DCodec::decode_color(&encoded_color), Ok(color));
    assert!(matches!(Data3DCodec::decode_color(&encoded), Err(Data3DCodecError::WrongType { .. })));

    let mut bad_magic = encoded.clone();
    bad_magic[0] = b'X';
    assert_eq!(Data3DCodec::decode_vec3(&bad_magic), Err(Data3DCodecError::InvalidMagic));
    let mut bad_version = encoded.clone();
    bad_version[4] = 99;
    assert_eq!(
        Data3DCodec::decode_vec3(&bad_version),
        Err(Data3DCodecError::UnsupportedVersion(99))
    );
    assert_eq!(
        Data3DCodec::decode_vec3(&encoded[..encoded.len() - 1]),
        Err(Data3DCodecError::Truncated)
    );
    let mut trailing = encoded.clone();
    trailing.push(0);
    assert_eq!(Data3DCodec::decode_vec3(&trailing), Err(Data3DCodecError::TrailingBytes));

    let themes = [
        Theme3D::default(),
        Theme3D::light(),
        Theme3D::dark(),
        Theme3D::scientific(),
        Theme3D::high_contrast(),
    ];
    for theme in themes {
        let bytes = Data3DCodec::encode_theme(&theme).expect("encodable theme");
        assert_eq!(Data3DCodec::decode_theme(&bytes), Ok(theme));
    }

    let base = Theme3D::dark();
    let variants = [
        ColorMap3DAdapter::preset(ColorMapPreset::Plasma),
        ColorMap3DAdapter::linear(LinearColorMap::new(vec![
            (0.0, [0, 0, 0, 255]),
            (0.5, [128, 64, 32, 255]),
            (1.0, [255, 255, 255, 255]),
        ])),
        ColorMap3DAdapter::rgb(Color::RED, Color::BLUE),
        ColorMap3DAdapter::hsv(0.75, 0.6, true),
    ];
    for adapter in variants {
        let mut theme = base.clone();
        theme.color_map = adapter;
        let bytes = Data3DCodec::encode_theme(&theme).expect("encodable map");
        assert_eq!(Data3DCodec::decode_theme(&bytes), Ok(theme));
    }

    let unknown = Theme3D { name: "custom-name", ..Default::default() };
    assert_eq!(
        Data3DCodec::encode_theme(&unknown),
        Err(Data3DCodecError::UnknownThemeName("custom-name".to_string()))
    );
}

#[test]
fn spatial3d_coordinates_and_camera_project_ticks_and_reject_bad_bounds() {
    let x = Axis3D::new(Axis3DKind::X, "X", Interval::new(0.0, 10.0)).expect("x axis");
    let y = Axis3D::new(Axis3DKind::Y, "Y", Interval::new(2.0, 8.0)).expect("y axis");
    let z = Axis3D::new(Axis3DKind::Z, "Z", Interval::new(-4.0, 4.0)).expect("z axis");
    let system = CoordSystem3D::new(
        x.clone(),
        y.clone(),
        z.clone(),
        Point3::zero(),
        Point3::new(10.0, 8.0, 4.0),
    )
    .expect("valid coordinate system");
    assert_eq!(system.origin(), Point3::zero());
    assert_eq!(
        system.axis_line_world(Axis3DKind::X),
        (Point3::zero(), Point3::new(10.0, 0.0, 0.0))
    );
    assert_eq!(system.tick_world_point(Axis3DKind::X, 5.0), Some(Point3::new(5.0, 0.0, 0.0)));
    assert_eq!(system.tick_world_point(Axis3DKind::X, 20.0), None);

    let mismatched = Axis3D::new(Axis3DKind::X, "not y", Interval::new(0.0, 1.0)).expect("axis");
    assert_eq!(
        CoordSystem3D::new(
            x.clone(),
            mismatched,
            z.clone(),
            Point3::zero(),
            Point3::new(1.0, 1.0, 1.0)
        ),
        Err(CoordSystem3DError::AxisKindMismatch { expected: Axis3DKind::Y, found: Axis3DKind::X })
    );
    let x = Axis3D::new(Axis3DKind::X, "X", Interval::new(0.0, 1.0)).expect("x");
    let y = Axis3D::new(Axis3DKind::Y, "Y", Interval::new(0.0, 1.0)).expect("y");
    let z = Axis3D::new(Axis3DKind::Z, "Z", Interval::new(0.0, 1.0)).expect("z");
    assert_eq!(
        CoordSystem3D::new(x, y, z, Point3::zero(), Point3::new(1.0, 0.0, 1.0)),
        Err(CoordSystem3DError::InvalidBounds { axis: Axis3DKind::Y })
    );

    let camera = chart_camera();
    let viewport = Rect::new(0, 0, 100, 100);
    let target = Size::new(100, 100);
    let projected = project_point(Vec3::ZERO, &Mat4::IDENTITY, &camera, viewport, target)
        .expect("origin projects in front of the camera");
    assert!((projected[0] - 50.0).abs() < 1e-3);
    assert!((projected[1] - 50.0).abs() < 1e-3);
    assert!(projected[2] > 0.0 && projected[2] < 1.0);

    let tick = system
        .project_tick(Axis3DKind::X, 5.0, &Mat4::IDENTITY, &camera, viewport, target)
        .expect("in-range tick");
    assert_eq!(tick.axis, Axis3DKind::X);
    assert_eq!(tick.value, 5.0);
    assert!(tick.screen.is_some());
    assert!(system
        .project_tick(Axis3DKind::X, 20.0, &Mat4::IDENTITY, &camera, viewport, target)
        .is_none());
}
