// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar smoke test: layout, picking and an SVG snapshot of the polar family.
//!
//! Snapshot refresh uses the shared `UPDATE_SNAPSHOTS=1` environment variable — the
//! same plural spelling as `tests/items_snapshot.rs` (W9-22).

#![cfg(feature = "polar")]

use std::f64::consts::PI;
use std::path::PathBuf;

use rust_widgets::core::Rect;
use rust_widgets_plots::base::{Interval, MatrixRaster, PolarPoint};
use rust_widgets_plots::engine::svg::SvgChartContext;
use rust_widgets_plots::polar::chart::PolarChart;
use rust_widgets_plots::polar::{
    PolarCurve, PolarGrid, PolarMarker, PolarMarkerShape, PolarSpectrogram,
};

fn degrees(value: f64) -> f64 {
    value.to_radians()
}

fn build_chart() -> PolarChart {
    let mut chart = PolarChart::from_rect("Polar Smoke", Rect::new(0, 0, 320, 320))
        .with_margin(16.0)
        .with_radial_scale(Interval::new(0.0, 10.0))
        .with_angular_scale(Interval::new(-PI, PI))
        .with_tick_counts(4, 8);
    chart.add_item(Box::new(PolarGrid::new().with_ticks(4, 8)));
    let raster = MatrixRaster::new(
        3,
        8,
        vec![
            0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 4.0,
            5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0,
        ],
        Interval::new(-PI, PI),
        Interval::new(0.0, 10.0),
    )
    .expect("valid spectrogram raster");
    chart.add_item(Box::new(
        PolarSpectrogram::new("spectrogram", raster).with_value_range(Interval::new(0.0, 12.0)),
    ));
    chart.add_item(Box::new(
        PolarCurve::new(
            "wrapped",
            vec![
                PolarPoint::new(6.0, degrees(150.0)),
                PolarPoint::new(7.0, degrees(175.0)),
                PolarPoint::new(7.0, degrees(-170.0)),
                PolarPoint::new(6.0, degrees(-150.0)),
            ],
        )
        .with_color(rust_widgets::core::Color::rgb(214, 39, 40)),
    ));
    chart.add_item(Box::new(
        PolarMarker::new("marker", PolarPoint::new(8.0, PI * 0.5))
            .with_shape(PolarMarkerShape::Triangle)
            .with_size(6.0),
    ));
    chart
}

#[test]
fn polar_chart_picks_nearest_curve_point() {
    let mut chart = build_chart();
    // Remove the spectrogram so the curve points are unambiguously nearest.
    chart.clear_items();
    chart.add_item(Box::new(PolarCurve::new(
        "wrap",
        vec![PolarPoint::new(5.0, 0.0), PolarPoint::new(5.0, PI)],
    )));
    // Canvas: square side 288 centered at (160, 160), radius 144. Radius 5/10 -> 72 px east.
    let hit = chart.pick_nearest((232.0, 160.0), 4.0).expect("hit");
    assert_eq!(hit.item, "wrap");
    assert_eq!(hit.index, 0);
    assert!((hit.point.radius - 5.0).abs() < 1e-6);
    assert!(hit.point.angle.abs() < 1e-6);
    assert_eq!(hit.pixel, (232.0, 160.0));
    assert!(hit.distance <= 1.0);
    assert!(chart.pick_nearest((160.0, 160.0), 1.0).is_none());
}

#[test]
fn polar_smoke_matches_svg_snapshot() {
    let chart = build_chart();
    let mut ctx = SvgChartContext::new(320, 320);
    chart.draw(&mut ctx);
    let svg = ctx.to_svg_string();
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("<polygon"));
    assert!(svg.contains("<path"));
    assert!(svg.contains("<text"));
    assert!(svg.ends_with("</svg>\n"));

    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/plots/polar_smoke.svg");
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create snapshot directory");
        }
        std::fs::write(&path, &svg).expect("write snapshot");
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("cannot read snapshot {}: {error}; run with UPDATE_SNAPSHOTS=1", path.display())
    });
    assert_eq!(svg, expected, "polar smoke SVG differs from snapshot {}", path.display());
}
