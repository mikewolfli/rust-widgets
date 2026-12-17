// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 3D examples: a sampled ripple surface and a scene enriched with 3D markers.

use std::f64::consts::TAU;

use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::Widget;
use rust_widgets_plots::base::{ColorMapPreset, Interval, Point3};
use rust_widgets_plots::spatial3d::chart3d::Chart3D as Chart3DModel;
use rust_widgets_plots::spatial3d::{
    Arrow3D, Box3D, Camera, Chart3D, ColorMap3DAdapter, Cone3D, CrossHair3D, Dot3D, Enrichment3D,
    Function3D, Label3D, Line3D, Scatter3D, ScatterPoint3D, Vec3,
};

use super::common::CHART_INK;

fn add_bounding_box(model: &mut Chart3DModel, half_x: f64, half_y: f64, low_z: f64, high_z: f64) {
    let corners = [
        Point3::new(-half_x, -half_y, low_z),
        Point3::new(half_x, -half_y, low_z),
        Point3::new(half_x, half_y, low_z),
        Point3::new(-half_x, half_y, low_z),
        Point3::new(-half_x, -half_y, high_z),
        Point3::new(half_x, -half_y, high_z),
        Point3::new(half_x, half_y, high_z),
        Point3::new(-half_x, half_y, high_z),
    ];
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (index, (from, to)) in edges.into_iter().enumerate() {
        let line =
            Line3D::new(vec![corners[from], corners[to]]).with_color(CHART_INK).with_width(1.2);
        model.add_line(format!("bounds_{index}"), line);
    }
}

fn add_axis_labels(model: &mut Chart3DModel, half_x: f64, half_y: f64, low_z: f64, high_z: f64) {
    model.add_label(
        "axis_x",
        Label3D::new("X", Point3::new(half_x + 0.6, 0.0, low_z))
            .with_color(CHART_INK)
            .with_font_size(15.0),
    );
    model.add_label(
        "axis_y",
        Label3D::new("Y", Point3::new(0.0, -half_y - 0.6, low_z))
            .with_color(CHART_INK)
            .with_font_size(15.0),
    );
    model.add_label(
        "axis_z",
        Label3D::new("Z", Point3::new(-half_x - 0.4, -half_y - 0.4, high_z + 0.2))
            .with_color(CHART_INK)
            .with_font_size(15.0),
    );
}

fn ripple_radius(x: f64, y: f64) -> f64 {
    let r = (x * x + y * y).sqrt();
    0.55 * (r * 2.6).cos() * (-(r * r) / 8.0).exp()
}

/// Classic "Simple Plot 3D" style ripple surface with a bounding box and axis labels.
pub fn build_surface_3d(rect: Rect) -> Box<dyn Widget> {
    let mut chart = Chart3D::new(rect);
    chart.set_title("Surface 3D - Ripple");
    {
        let model = chart.model_mut();
        model.set_background(Color::WHITE);
        model.set_camera(Camera::new(
            Vec3::new(4.2, -5.2, 3.6),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ));
        let domain = Interval::new(-2.4, 2.4);
        if let Ok(function) = Function3D::new(domain, domain, 37, 37) {
            let function =
                function.with_color_map(ColorMap3DAdapter::preset(ColorMapPreset::Viridis));
            if let Ok(surface) = function.sample(ripple_radius) {
                if let Ok(mesh) = surface.to_mesh() {
                    model.add_mesh("ripple", mesh);
                }
            }
        }
        add_bounding_box(model, 2.4, 2.4, -0.75, 0.75);
        add_axis_labels(model, 2.4, 2.4, -0.75, 0.75);
    }
    Box::new(chart)
}

/// 3D scene combining cones, boxes, arrows, dots, crosshairs, a helix line and a scatter ring.
pub fn build_enrichments_3d(rect: Rect) -> Box<dyn Widget> {
    let mut chart = Chart3D::new(rect);
    chart.set_title("3D Enrichments");
    {
        let model = chart.model_mut();
        model.set_background(Color::WHITE);
        model.set_camera(Camera::new(
            Vec3::new(3.6, -4.4, 3.1),
            Vec3::new(0.0, 0.0, 0.35),
            Vec3::new(0.0, 0.0, 1.0),
        ));

        let domain = Interval::new(-1.7, 1.7);
        if let Ok(function) = Function3D::new(domain, domain, 15, 15) {
            let function =
                function.with_color_map(ColorMap3DAdapter::preset(ColorMapPreset::Turbo));
            if let Ok(surface) = function.sample(|x, y| 0.05 + 0.05 * (x * x - y * y)) {
                if let Ok(mesh) = surface.to_mesh() {
                    model.add_mesh("surface", mesh);
                }
            }
        }

        let cone = Cone3D::new(Point3::new(-1.35, -0.7, 0.08), 0.25, 0.75)
            .with_color(Color::rgb(240, 160, 60));
        if let Ok(mesh) = cone.to_mesh() {
            model.add_mesh("cone", mesh);
        }
        let cube = Box3D::new(Point3::new(0.0, -1.15, 0.38), Point3::new(0.5, 0.5, 0.6))
            .with_color(Color::rgb(80, 150, 220));
        if let Ok(mesh) = cube.to_mesh() {
            model.add_mesh("box", mesh);
        }
        let arrow = Arrow3D::new(Point3::new(0.75, 0.75, 0.08), Point3::new(0.75, 0.75, 1.05))
            .with_color(Color::rgb(250, 210, 60));
        if let Ok(mesh) = arrow.to_mesh() {
            model.add_mesh("arrow", mesh);
        }
        let dot =
            Dot3D::new(Point3::new(-0.65, 0.95, 0.3), 0.2).with_color(Color::rgb(220, 70, 70));
        if let Ok(mesh) = dot.to_mesh() {
            model.add_mesh("dot", mesh);
        }
        let cross = CrossHair3D::new(Point3::new(0.0, 0.0, 0.85), 0.85)
            .with_color(Color::rgb(120, 120, 120));
        if let Ok(mesh) = cross.to_mesh() {
            model.add_mesh("crosshair", mesh);
        }

        let helix: Vec<Point3> = (0..=120)
            .map(|index| {
                let t = index as f64 / 120.0;
                let angle = t * TAU * 2.0;
                Point3::new(1.1 * angle.cos(), 1.1 * angle.sin(), 0.12 + 0.95 * t)
            })
            .collect();
        model.add_line(
            "helix",
            Line3D::new(helix).with_color(Color::rgb(150, 60, 190)).with_width(2.0),
        );

        let ring: Vec<ScatterPoint3D> = (0..96)
            .map(|index| {
                let angle = index as f64 / 96.0 * TAU;
                let radius = 1.25 + 0.12 * (angle * 6.0).sin();
                ScatterPoint3D::new(
                    Vec3::new(
                        (radius * angle.cos()) as f32,
                        (radius * angle.sin()) as f32,
                        (0.55 + 0.35 * (angle * 4.0).sin()) as f32,
                    ),
                    Color::rgb(90, 170, 130),
                )
            })
            .collect();
        model.add_scatter("ring", Scatter3D::from_points(ring).with_point_size(5.0));

        model.add_label(
            "label_cone",
            Label3D::new("Cone", Point3::new(-1.35, -0.7, 1.05))
                .with_color(CHART_INK)
                .with_font_size(11.0),
        );
        model.add_label(
            "label_box",
            Label3D::new("Box", Point3::new(0.0, -1.55, 0.8))
                .with_color(CHART_INK)
                .with_font_size(11.0),
        );
        model.add_label(
            "label_arrow",
            Label3D::new("Arrow", Point3::new(0.75, 0.75, 1.3))
                .with_color(CHART_INK)
                .with_font_size(11.0),
        );
        model.add_label(
            "label_dot",
            Label3D::new("Dot", Point3::new(-1.25, 1.15, 0.7))
                .with_color(CHART_INK)
                .with_font_size(11.0),
        );
        model.add_label(
            "label_cross",
            Label3D::new("CrossHair", Point3::new(0.15, -0.15, 1.5))
                .with_color(CHART_INK)
                .with_font_size(11.0),
        );
    }
    Box::new(chart)
}
