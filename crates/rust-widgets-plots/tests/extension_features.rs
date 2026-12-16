// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Feature tests and SVG snapshots for the M19 extension batch.

#![cfg(feature = "charts")]

use std::path::PathBuf;

use rust_widgets::core::{Color, Rect};
use rust_widgets_plots::base::{ColorMapPreset, Interval};
use rust_widgets_plots::engine::item::PlotItem;
use rust_widgets_plots::engine::mapper::PointMapper;
use rust_widgets_plots::engine::svg::SvgChartContext;
use rust_widgets_plots::items::*;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 200;

fn mapper_for(x: Interval, y: Interval) -> PointMapper {
    PointMapper::new(Rect::new(0, 0, WIDTH, HEIGHT), x, y)
}

fn render(item: &dyn PlotItem, map: &PointMapper) -> String {
    let mut svg = SvgChartContext::new(WIDTH, HEIGHT);
    item.draw(map, &mut svg);
    svg.to_svg_string()
}

fn assert_snapshot(name: &str, svg: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots/plots")
        .join(format!("{name}.svg"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create snapshot directory");
        }
        std::fs::write(&path, svg).expect("write snapshot");
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read snapshot {}: {error}", path.display()));
    assert_eq!(svg, expected, "snapshot {name} differs");
}

#[test]
fn snapshot_bullet() {
    let item = BulletChartItem::new("Revenue vs target", 72.0, 0.0, 100.0)
        .with_ranges(vec![
            BulletRange::new(40.0, Color::rgba(214, 39, 40, 190)),
            BulletRange::new(70.0, Color::rgba(255, 193, 7, 190)),
            BulletRange::new(100.0, Color::rgba(44, 160, 44, 190)),
        ])
        .with_target(85.0)
        .with_color(Color::rgb(31, 119, 180))
        .with_target_color(Color::rgb(30, 30, 30))
        .with_band_fraction(0.5);
    let svg = render(&item, &mapper_for(Interval::new(0.0, 100.0), Interval::new(0.0, 100.0)));
    assert_snapshot("bullet", &svg);
}

#[test]
fn snapshot_waterfall() {
    let item = WaterfallItem::from_values(
        "Quarterly profit bridge",
        vec![18.0, 9.5, -6.0, 12.5, -4.5, 15.0, -8.0, 6.5],
    )
    .with_baseline(5.0)
    .with_colors(Color::rgb(44, 160, 44), Color::rgb(214, 39, 40));
    let svg = render(&item, &mapper_for(Interval::new(-0.6, 7.6), Interval::new(-5.0, 55.0)));
    assert_snapshot("waterfall", &svg);
}

#[test]
fn snapshot_color_bar() {
    let item = ColorBarItem::from_preset(
        "Temperature",
        ColorMapPreset::Viridis,
        Interval::new(-20.0, 60.0),
    )
    .with_tick_count(4)
    .with_thickness(14.0);
    let svg = render(&item, &mapper_for(Interval::new(0.0, 10.0), Interval::new(0.0, 10.0)));
    assert_snapshot("color_bar", &svg);
}

#[test]
fn snapshot_hexbin() {
    let mut points = Vec::new();
    for i in 0..180usize {
        let t = i as f64 * 0.17;
        let x = 5.0 + 3.1 * t.cos() + 0.4 * (t * 2.3).sin();
        let y = 5.0 + 2.7 * t.sin() + 0.3 * (t * 1.7).cos();
        points.push((x, y));
    }
    for i in 0..60usize {
        let t = i as f64 * 0.31;
        points.push((2.2 + 0.7 * t.cos(), 8.0 + 0.5 * t.sin()));
    }
    let item = HexbinItem::new("Sample density", points)
        .with_columns(18)
        .with_border_color(Some(Color::rgba(255, 255, 255, 120)));
    let svg = render(&item, &mapper_for(Interval::new(0.0, 10.0), Interval::new(0.0, 10.0)));
    assert_snapshot("hexbin", &svg);
}

#[test]
fn snapshot_violin() {
    let samples = vec![
        ViolinSample::new(
            2.0,
            vec![
                34.0, 41.0, 45.0, 48.0, 50.0, 51.0, 53.0, 55.0, 58.0, 62.0, 68.0, 74.0, 81.0, 90.0,
                96.0,
            ],
        ),
        ViolinSample::new(
            5.0,
            vec![
                22.0, 27.0, 31.0, 35.0, 38.0, 40.0, 42.0, 44.0, 46.0, 48.0, 51.0, 55.0, 60.0, 66.0,
                72.0, 78.0,
            ],
        ),
        ViolinSample::new(
            8.0,
            vec![
                50.0, 55.0, 58.0, 60.0, 62.0, 64.0, 65.0, 66.0, 68.0, 70.0, 72.0, 75.0, 78.0, 82.0,
                88.0,
            ],
        ),
    ];
    let item = ViolinItem::new("Distribution", samples)
        .with_half_width(0.42)
        .with_color(Color::rgb(80, 110, 200));
    let svg = render(&item, &mapper_for(Interval::new(0.0, 10.0), Interval::new(0.0, 110.0)));
    assert_snapshot("violin", &svg);
}

#[test]
fn snapshot_stacked_area() {
    let x: [f64; 7] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let a = StackedSeries::new("Compute", x.iter().map(|x| (*x, 6.0 + 1.5 * (*x).sin())).collect())
        .with_color(Color::rgb(31, 119, 180));
    let b = StackedSeries::new("Storage", x.iter().map(|x| (*x, 4.0 + 1.0 * (*x).cos())).collect())
        .with_color(Color::rgb(255, 127, 14));
    let c = StackedSeries::new(
        "Network",
        x.iter().map(|x| (*x, 2.5 + 0.6 * (*x * 0.8).sin())).collect(),
    )
    .with_color(Color::rgb(44, 160, 44));
    let item = StackedAreaItem::from_series("Traffic by layer", vec![a, b, c])
        .with_baseline(0.0)
        .with_fill_alpha(160)
        .with_line_width(1.5);
    let svg = render(&item, &mapper_for(Interval::new(0.0, 6.0), Interval::new(0.0, 24.0)));
    assert_snapshot("stacked_area", &svg);
}

#[cfg(feature = "polar")]
#[test]
fn snapshot_polar_bar() {
    use rust_widgets_plots::polar::chart::PolarChart;
    use rust_widgets_plots::polar::{PolarBar, PolarBarItem};

    let mut chart = PolarChart::from_rect("Wind rose", Rect::new(0, 0, WIDTH, HEIGHT))
        .with_radial_scale(Interval::new(0.0, 10.0))
        .with_tick_counts(4, 8);
    let radii = [6.2, 4.8, 3.6, 5.5, 7.8, 8.4, 7.1, 5.9, 4.4, 3.9, 5.2, 6.7];
    let mut item = PolarBarItem::new("Directions").with_inner_ratio(0.18);
    let palette = [
        Color::rgb(31, 119, 180),
        Color::rgb(255, 127, 14),
        Color::rgb(44, 160, 44),
        Color::rgb(214, 39, 40),
    ];
    let step = core::f64::consts::TAU / 12.0;
    for (index, radius) in radii.into_iter().enumerate() {
        let bar = PolarBar::new(index as f64 * step, radius, step * 0.86)
            .with_color(palette[index % palette.len()]);
        item.set_bars({
            let mut bars = item.bars().to_vec();
            bars.push(bar);
            bars
        });
    }
    let _ = chart.add_item(Box::new(item));
    assert_snapshot("polar_bar", &chart.render_svg());
}

#[cfg(all(feature = "meter", device_profile))]
#[test]
fn snapshot_range_gauge() {
    use rust_widgets::widget::svg::render_to_svg;
    use rust_widgets_plots::meter::{GaugeNeedleStyle, RangeGauge};

    let mut gauge = RangeGauge::new(Rect::new(10, 10, 200, 180));
    gauge.set_value(72.0);
    gauge.set_range(30.0, 80.0).expect("range");
    gauge.set_target(Some(85.0)).expect("target");
    gauge.set_needle_style(GaugeNeedleStyle::Line);
    gauge.set_label("CPU load".into());
    gauge.set_unit("%".into());
    let svg = render_to_svg(&mut gauge);
    assert_snapshot("range_gauge", &svg);
}

#[cfg(all(feature = "spatial3d", device_profile))]
#[test]
fn snapshot_spatial3d_image() {
    use rust_widgets::widget::svg::render_to_svg;
    use rust_widgets_plots::base::Point3;
    use rust_widgets_plots::spatial3d::{Chart3D, Image3D, ImageItem3D, Label3D, Line3D, Vec3};

    let mut widget = Chart3D::new(Rect::new(0, 0, WIDTH, HEIGHT));
    let palette = [
        Color::rgb(214, 39, 40),
        Color::rgb(255, 127, 14),
        Color::rgb(255, 193, 7),
        Color::rgb(44, 160, 44),
        Color::rgb(23, 190, 207),
        Color::rgb(31, 119, 180),
        Color::rgb(148, 103, 189),
        Color::rgb(227, 119, 194),
    ];
    let mut pixels = Vec::new();
    for row in 0..4 {
        for column in 0..4 {
            pixels.push(palette[(row * 4 + column) % palette.len()]);
        }
    }
    let image = Image3D::new(4, 4, pixels).expect("image");
    let item = ImageItem3D::new(
        "color-grid",
        image,
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.15, 0.0, 0.0),
        Vec3::new(0.0, 1.15, 0.0),
    )
    .with_resolution(4, 4);
    widget.model_mut().add_image(&item).expect("image item");
    let line = Line3D::new(vec![
        Point3::new(-1.35, -1.35, 0.0),
        Point3::new(1.35, -1.35, 0.0),
        Point3::new(1.35, 1.35, 0.0),
        Point3::new(-1.35, 1.35, 0.0),
    ])
    .with_closed(true)
    .with_color(Color::rgb(60, 60, 60))
    .with_width(1.5);
    widget.model_mut().add_line("border", line);
    widget.model_mut().add_label(
        "caption",
        Label3D::new("3D image sample", Point3::new(0.0, 1.5, 0.0))
            .with_color(Color::rgb(20, 20, 20)),
    );
    let svg = render_to_svg(&mut widget);
    assert_snapshot("spatial3d_image", &svg);
}
